//! One run: the scheduler, which owns the clock, the pipes, the
//! applications, and the peers' starts and ends.

use std::any::Any;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use verbatim_core_rewrite::commands::Resolved;

use verbatim_core_rewrite::probe::{self, Happened as Told};
use verbatim_core_rewrite::{
    ChildKind, Driver, Input, Integrity, LaunchTicket, Peer, SpeechProgress,
};
use verbatim_model::peer::batch::{Missing, Results, StepOutcome};
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};
use verbatim_model::peer::fixtures::Of;
use verbatim_model::peer::fixtures::Side;
use verbatim_model::peer::{
    FromListener, FromOutpost, ListenerResult, Outcome, OutpostResult, PeerGeneration, ProcessRun,
    RequestNumber, Tell, Time,
};
use verbatim_model::{KeySeq, Pid, ReaderSettings, UtteranceId, WindowHandle};

use crate::Process;
use crate::check::{Broken, Report, Reports, Rule, Wrong};
use crate::choices::{Choices, Chooser, Stream};
use crate::fake::{Does, Fake, Happened, Heard, Takes, Wrote};
use crate::jobs::{self, Awaits, Read, Then};
use crate::world::{App, Keyboard};

/// What a run is made of, beside its choices.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// How many things the user and the applications do.
    pub acts: u32,
    /// Whether processes freeze and end, and applications stall and exit.
    pub faults: bool,
    /// A deliberate mistake.
    pub wrong: Option<Wrong>,
    /// What a press of a key queues, in place of its command.
    pub press: Option<PressJob>,
}

/// Makes the job a key press queues, which reports what it finds broken.
pub type PressJob = fn(KeySeq, Reports) -> probe::Job;

/// How a run went.
#[derive(Debug)]
pub struct Ran {
    /// Its choices, which replay it.
    pub choices: Choices,
    /// The first rule it broke.
    pub broken: Option<Broken>,
    /// The faults it reached.
    pub reached: BTreeSet<Fault>,
    /// Each input Core took, and what it did.
    pub log: Vec<String>,
}

/// A fault a run can reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    /// A process ended before it was ready.
    EndedUnready,
    /// A process ended with a request to answer.
    EndedAsked,
    /// A process froze.
    Frozen,
    /// An application exited.
    Exited,
    /// An application took an exited one's process id.
    Reused,
    /// A request was refused for a hung window.
    Refused,
    /// A window was found hung while a request waited for it.
    Hung,
    /// A read took longer than Core awaits it.
    Late,
    /// A worker was abandoned to its call.
    Abandoned,
    /// A call Core had withdrawn was stopped, in the way of a newer one.
    Stopped,
    /// The user had left what a job waited for.
    Left,
    /// A read's object was gone.
    Gone,
    /// Core's timer and something else fell due together.
    Together,
    /// An event reached Core with an awaited answer on its way.
    Between,
    /// The hook dropped a held key whose job had yet to pass it.
    KeyDropped,
}

/// A pipe, first in and first out.
type Pipe<T> = VecDeque<(Time, T)>;

/// Puts `what` on `pipe`, to arrive at `at` or behind what is ahead of it.
pub(crate) fn put<T>(pipe: &mut Pipe<T>, at: Time, what: T) {
    let ahead = pipe.back().map_or(Time(0), |(ahead, _)| *ahead);
    pipe.push_back((at.max(ahead), what));
}

/// A peer's process with its pipes.
pub(crate) struct Running {
    pub(crate) stream: Stream,
    /// The window of the application it reads, 0 for none.
    pub(crate) window: u64,
    pub(crate) fake: Option<Fake>,
    /// Whether it does nothing any more.
    pub(crate) frozen: bool,
    pub(crate) to: Pipe<Heard>,
    pub(crate) from: Pipe<Input>,
    /// The protocol's state at Core's end of the pipes.
    pub(crate) side: Side,
}

impl Running {
    /// Whether its answer to `number` is on its way.
    fn answers(&self, number: RequestNumber) -> bool {
        let mut from = self.from.iter();
        from.any(|(_, it)| match it {
            Input::Listener(_, FromListener::Answer(answer)) => answer.number == number,
            Input::Outpost(_, FromOutpost::Answer(answer)) => answer.number == number,
            _ => false,
        })
    }
}

/// An event Core took.
pub(crate) struct Took {
    pub(crate) from: PeerGeneration,
    /// The follow it came under, `None` for the listener's.
    pub(crate) watch: Option<RequestNumber>,
    pub(crate) event: Told,
    /// Whether Core ended its watch before it was next idle.
    pub(crate) dropped: bool,
}

/// What happens at a time of its own.
pub(crate) enum Later {
    /// A peer's call returns.
    Call(PeerGeneration, u64, Takes),
    /// Core's shell has an input for it.
    Core(Input),
    /// The application of this window does something.
    Happens(u64, Happened),
    /// A letter is pressed or released.
    Types(bool),
    /// The hook drops the keys it keeps.
    ResetKeys,
    /// An application starts.
    Launch,
    /// Core's shell has opened this program for this outpost, or found it
    /// gone.
    Opens(PeerGeneration, ProcessRun),
    /// Core's shell has launched this child.
    Launches(PeerGeneration, ChildKind),
}

/// What can happen next.
#[derive(Clone, Copy)]
pub(crate) enum Next {
    Act,
    Wake,
    Later(usize),
    To(PeerGeneration),
    From(PeerGeneration),
}

/// How many microseconds a message takes.
pub(crate) const PIPES: [u64; 8] = [100, 100, 200, 200, 500, 1_000, 5_000, 20_000];

/// How many an application, Windows, a process's start or the clipboard
/// takes.
pub(crate) const CALLS: [u64; 8] = [500, 1_000, 2_000, 5_000, 10_000, 30_000, 150_000, 500_000];

/// How many an utterance takes.
const VOICES: [u64; 4] = [200_000, 500_000, 1_000_000, 3_000_000];

/// How many pass between acts, 30 ms being a held key's repeat.
const PAUSES: [u64; 8] = [
    30_000, 30_000, 50_000, 50_000, 100_000, 200_000, 500_000, 3_000_000,
];

/// How long an application handles no message.
const STALLS: [u64; 4] = [1_000_000, 3_000_000, 8_000_000, 20_000_000];

/// A call that outlasts the time Core awaits a request for.
const SLOW: u64 = 12_000_000;

/// How long until the next application starts, after one exits.
const LAUNCHES: [u64; 3] = [1_000_000, 3_000_000, 10_000_000];

/// How a reader the simulator ends exits: an access violation's code.
const CRASHED: u32 = 0xC000_0005;

/// How long Core and its peers have to settle once nothing more happens,
/// longer than a peer waits to be run again and a request is awaited.
const SETTLES: u64 = 90_000_000;

/// How many things may happen at one time.
const MOST_AT_ONCE: u32 = 10_000;

/// How many of Core's steps shrinking may take, some seconds' worth.
const SHRINKS_FOR: usize = 1_000_000;

pub(crate) const fn after(now: Time, microseconds: u64) -> Time {
    Time(now.0.saturating_add(microseconds))
}

/// One of `apps`, with its place, `None` when none runs. Drawing below no
/// applications makes no choice.
fn any_app<'a>(
    chooser: &mut Chooser,
    apps: &'a mut [App],
    stream: Stream,
) -> Option<(usize, &'a mut App)> {
    let count = u32::try_from(apps.len()).unwrap_or(u32::MAX);
    let place = usize::try_from(chooser.draw(stream, count)).ok()?;
    Some((place, apps.get_mut(place)?))
}

pub(crate) struct Sim {
    pub(crate) core: Driver,
    pub(crate) now: Time,
    /// How much has happened at this time.
    at_once: u32,
    pub(crate) profile: Profile,
    pub(crate) chooser: Chooser,
    pub(crate) peers: BTreeMap<PeerGeneration, Running>,
    /// The children Core's shell is launching, which run no fake yet.
    starting: BTreeSet<PeerGeneration>,
    /// The children launched that have yet to send their first answer.
    unready: BTreeSet<PeerGeneration>,
    /// How each child the simulator ended exits once its pipe is closed.
    exits: BTreeMap<PeerGeneration, ChildEnd>,
    /// The speech root, which Core knows by no generation: a key of the
    /// simulator's own.
    pub(crate) speech: PeerGeneration,
    pub(crate) later: Vec<(Time, Later)>,
    /// The time Core last asked to be woken.
    pub(crate) wake_at: Option<Time>,
    /// How many acts are left, and when the next comes.
    acts: u32,
    act_at: Time,
    /// How many steps are left until something ends.
    end_in: u32,
    /// When everything must have settled, once the acts are over.
    pub(crate) settle_by: Option<Time>,
    pub(crate) apps: Vec<App>,
    /// How many applications have started.
    launched: u32,
    /// The process ids Core knows have ended.
    free: Vec<Pid>,
    pub(crate) keyboard: Keyboard,
    /// When each request to an application must have ended, and its window.
    pub(crate) dues: BTreeMap<RequestNumber, (Time, WindowHandle)>,
    ended: BTreeSet<(PeerGeneration, RequestNumber)>,
    /// How many endings each utterance has had.
    pub(crate) spoken: BTreeMap<UtteranceId, u32>,
    /// How many jobs that say something with a mark were queued: the number of
    /// the next one's mark.
    marks: u64,
    /// The utterances with a mark, in the order said, which is that of their
    /// marks' numbers.
    pub(crate) awaited: Vec<UtteranceId>,
    /// The numbers of the marks Core was told of.
    pub(crate) reached_marks: Vec<u64>,
    /// The events Core took.
    pub(crate) told: Vec<Took>,
    /// How many of them it had taken when it was last idle.
    pub(crate) idle_at: usize,
    /// The window each request is about.
    pub(crate) about: BTreeMap<RequestNumber, u64>,
    /// The window in front, as it is, and as the last check read it.
    pub(crate) front: Option<u64>,
    pub(crate) read: Option<u64>,
    /// What Core has as it takes a check's answer: the window that was in
    /// front, and the focus's.
    pub(crate) judged: Option<(Option<u64>, Option<u64>)>,
    /// The blocking work begun last.
    pub(crate) worked: Option<RequestNumber>,
    pub(crate) found: (Reports, Receiver<Report>),
    pub(crate) broken: Option<Broken>,
    pub(crate) reached: BTreeSet<Fault>,
    pub(crate) log: Vec<String>,
}

/// Runs `profile` from `seed`.
#[must_use]
pub fn seeded(seed: u64, profile: Profile) -> Ran {
    run(profile, &|| Chooser::seeded(seed))
}

/// Runs `profile` by `choices`.
#[must_use]
pub fn replayed(choices: &Choices, profile: Profile) -> Ran {
    run(profile, &|| Chooser::listed(choices))
}

/// The smallest choices found that break the rule `ran` did.
#[must_use]
pub fn shrunk(ran: &Ran, profile: Profile) -> Choices {
    let rule = ran.broken.as_ref().map(|broken| broken.rule);
    let steps = Cell::new(0);
    ran.choices.clone().shrunk(|choices| {
        if steps.get() > SHRINKS_FOR {
            return None;
        }
        let again = replayed(choices, profile);
        steps.set(steps.get().saturating_add(again.log.len()));
        Some(again.broken.map(|broken| broken.rule) == rule)
    })
}

/// Runs twice, since the same choices must give the same run.
fn run(profile: Profile, chooser: &dyn Fn() -> Chooser) -> Ran {
    let mut first = once(profile, chooser());
    let second = once(profile, chooser());
    let mut both = first.log.iter().zip(&second.log);
    if first.broken.is_none()
        && let Some((one, other)) = both.find(|(one, other)| one != other)
    {
        let how = format!("{one}\nthen\n{other}");
        first.broken = Some(Broken::new(Rule::Determinism, how));
    }
    first
}

fn once(profile: Profile, chooser: Chooser) -> Ran {
    let mut sim = Sim::new(profile, chooser);
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| sim.run())) {
        sim.broke(Rule::Panics, said(&*panic));
    }
    Ran {
        choices: sim.chooser.made(),
        broken: sim.broken,
        reached: sim.reached,
        log: sim.log,
    }
}

/// Whether a step names an id its reader had released.
fn names_released(results: &Results) -> bool {
    let released = |step: &StepOutcome| matches!(step, StepOutcome::NotThere(Missing::Id));
    results.steps.iter().any(released)
}

/// What `panic` said.
fn said(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("a panic that says nothing")
}

/// Core's own process, which runs no application of the world's: its
/// shell finds it gone as it opens it, so no outpost of Core's own runs and
/// no outpost is kept with no program.
const OWN: ProcessRun = ProcessRun {
    pid: Pid(u32::MAX),
    created: 1,
};

impl Sim {
    pub(crate) fn new(profile: Profile, chooser: Chooser) -> Self {
        let core = Driver::new(Time(0), &ReaderSettings::default(), OWN).disturbing();
        let speech = PeerGeneration(RequestNumber(NonZeroU64::MAX));
        let (found, reports) = channel();
        let mut sim = Self {
            core,
            now: Time(0),
            at_once: 0,
            profile,
            chooser,
            peers: BTreeMap::new(),
            starting: BTreeSet::new(),
            unready: BTreeSet::new(),
            exits: BTreeMap::new(),
            speech,
            later: Vec::new(),
            wake_at: None,
            acts: profile.acts,
            act_at: Time(0),
            end_in: 0,
            settle_by: None,
            apps: Vec::new(),
            launched: 0,
            free: Vec::new(),
            keyboard: Keyboard::default(),
            dues: BTreeMap::new(),
            ended: BTreeSet::new(),
            spoken: BTreeMap::new(),
            marks: 0,
            awaited: Vec::new(),
            reached_marks: Vec::new(),
            told: Vec::new(),
            idle_at: 0,
            about: BTreeMap::new(),
            front: None,
            read: None,
            judged: None,
            worked: None,
            found: (Reports(found), reports),
            broken: None,
            reached: BTreeSet::new(),
            log: Vec::new(),
        };
        sim.start(speech, Stream::Speech, 0);
        sim.next_end();
        sim
    }

    /// Starts Core, the listener and two applications.
    pub(crate) fn begin(&mut self) {
        self.feed(Input::Time);
        self.launch();
        self.launch();
    }

    fn run(&mut self) {
        self.begin();
        while self.broken.is_none() && !self.settled() {
            self.next();
        }
    }

    pub(crate) fn broke(&mut self, rule: Rule, how: impl Into<String>) {
        self.broken.get_or_insert(Broken::new(rule, how));
    }

    // The schedule.

    /// Everything that can happen, with the time it can from.
    pub(crate) fn possible(&self) -> Vec<(Time, Next)> {
        let mut possible = Vec::new();
        if self.settle_by.is_none() {
            possible.push((self.act_at, Next::Act));
        }
        possible.extend(self.wake_at.map(|at| (at, Next::Wake)));
        let later = self.later.iter().enumerate();
        possible.extend(later.map(|(place, (at, later))| {
            // A call into a stalled application returns once it goes on.
            let busy = match later {
                Later::Call(_, _, Takes::Application(number)) => self.answers_at(*number, *at),
                _ => *at,
            };
            (busy, Next::Later(place))
        }));
        for (generation, peer) in &self.peers {
            possible.extend(peer.to.front().map(|(at, _)| (*at, Next::To(*generation))));
            let from = peer.from.front();
            possible.extend(from.map(|(at, _)| (*at, Next::From(*generation))));
        }
        possible
    }

    /// The application and the window that `number` is about.
    fn of(&self, number: RequestNumber) -> Option<(&App, u64)> {
        let window = *self.about.get(&number)?;
        Some((self.app(window)?, window))
    }

    /// When the call of `number`, which would return at `at`, does: its window
    /// may be stalled, or UI Automation busy with a call before it.
    fn answers_at(&self, number: RequestNumber, at: Time) -> Time {
        let own = |number, at: Time| {
            let busy = self.of(number);
            let busy = busy.and_then(|(app, window)| app.busy_until(window, at.max(self.now)));
            busy.unwrap_or(at)
        };
        let Some((app, _)) = self.of(number).filter(|(app, _)| app.uia) else {
            return own(number, at);
        };
        let before = self.later.iter().filter_map(|(at, later)| match later {
            Later::Call(_, _, Takes::Application(before)) if *before < number => {
                let (of, _) = self.of(*before)?;
                (of.pid == app.pid).then(|| own(*before, *at))
            }
            _ => None,
        });
        before.fold(own(number, at), Time::max)
    }

    /// Does the next thing, one of those due together.
    pub(crate) fn next(&mut self) {
        let possible = self.possible();
        let Some(at) = possible.iter().map(|(at, _)| *at).min() else {
            self.broke(Rule::Wakes, "nothing will ever happen again");
            return;
        };
        self.at_once = if at > self.now {
            0
        } else {
            self.at_once.saturating_add(1)
        };
        if self.at_once > MOST_AT_ONCE {
            self.broke(Rule::Panics, "messages go round for ever");
            return;
        }
        self.now = self.now.max(at);
        let due = possible.iter().filter(|(at, _)| *at <= self.now);
        let due: Vec<Next> = due.map(|(_, next)| *next).collect();
        match self.chooser.pick(Stream::Order, &due) {
            Next::Act => self.act(),
            Next::Wake => {
                if due.len() > 1 {
                    self.reached.insert(Fault::Together);
                }
                // The shell's wait is over, and it waits again only if told.
                self.wake_at = None;
                self.feed(Input::Time);
            }
            Next::Later(place) => match self.later.swap_remove(place).1 {
                Later::Call(of, call, takes) => self.returned(of, call, takes),
                Later::Core(input) => self.feed(input),
                Later::Happens(window, happened) => self.happens(window, happened),
                Later::Types(pressed) => {
                    if let Some(input) = self.keyboard.types(pressed) {
                        self.feed(input);
                    }
                }
                Later::ResetKeys => {
                    if self.keyboard.reset() {
                        self.reached.insert(Fault::KeyDropped);
                    }
                    self.feed(Input::KeysReset);
                }
                Later::Launch => self.launch(),
                Later::Opens(generation, run) => {
                    let opened = if self.runs_app(run.pid) {
                        Input::Opened(generation, run, Integrity::Unreadable)
                    } else {
                        Input::Unopened(generation)
                    };
                    self.feed(opened);
                }
                Later::Launches(generation, kind) => self.launched(generation, kind),
            },
            Next::To(generation) => {
                let peer = self.peers.get_mut(&generation);
                if let Some((_, heard)) = peer.and_then(|peer| peer.to.pop_front()) {
                    self.hear(generation, heard);
                }
            }
            Next::From(generation) => self.deliver(generation),
        }
        self.end_in = self.end_in.saturating_sub(1);
        if self.end_in == 0 {
            self.end_one();
            self.next_end();
        }
    }

    /// Hands Core the next message of a peer's.
    fn deliver(&mut self, generation: PeerGeneration) {
        let Some(peer) = self.peers.get_mut(&generation) else {
            return;
        };
        let Some((_, mut input)) = peer.from.pop_front() else {
            return;
        };
        match &mut input {
            Input::Listener(_, message) => {
                let of = Of::listener(message);
                let open = peer.side.send(message, of);
                match message {
                    FromListener::Event(tell) => self.took(generation, None, tell),
                    FromListener::ProcessExited(run) => self.free.push(run.pid),
                    FromListener::Answer(answer) => {
                        if let Outcome::Result(ListenerResult::Steps(results)) = &answer.outcome {
                            self.released(open, answer.number, results);
                        }
                    }
                    FromListener::Process(_) => {}
                }
            }
            Input::Outpost(_, message) => {
                let of = Of::outpost(message);
                let open = peer.side.send(message, of);
                match message {
                    FromOutpost::Event { follow, tell } if open => {
                        self.took(generation, Some(*follow), tell);
                    }
                    FromOutpost::Answer(answer) => {
                        if let Outcome::Result(OutpostResult::Steps(results)) = &answer.outcome {
                            self.released(open, answer.number, results);
                        }
                    }
                    FromOutpost::Event { .. } => {}
                }
            }
            Input::PipeEnded(_) => drop(self.peers.remove(&generation)),
            Input::SpeechProgress(SpeechProgress::Mark { utterance, .. }) => {
                let marked = (0..).zip(&self.awaited);
                let mut marked = marked.filter(|(_, each)| *each == utterance);
                self.reached_marks
                    .extend(marked.next().map(|(mark, _)| mark));
            }
            _ => {}
        }
        self.feed(input);
    }

    /// Core asks about a node before it cancels the requests that name the
    /// one it let go of, so no answer to a request it awaits finds one
    /// released.
    fn released(&mut self, open: bool, number: RequestNumber, results: &Results) {
        if open && names_released(results) {
            let how = format!("{number:?} answers a request Core awaits with {results:?}");
            self.broke(Rule::Protocol, how);
        }
    }

    /// Core takes an event, of the follow `watch` or the listener's.
    fn took(&mut self, from: PeerGeneration, watch: Option<RequestNumber>, tell: &Tell) {
        let to = match &tell.object {
            verbatim_model::peer::Told::Element { token, .. } => {
                Some(format!("{:?} of {from:?}", token.id()))
            }
            _ => None,
        };
        let kind = tell.kind;
        self.told.push(Took {
            from,
            watch,
            event: Told::new(kind, to),
            dropped: false,
        });
        let awaited = self.core.dump().awaited();
        let answers = |peer: &Running| awaited.is_some_and(|it| peer.answers(it));
        if self.peers.values().any(answers) {
            self.reached.insert(Fault::Between);
        }
    }

    // Peers.

    fn start(&mut self, generation: PeerGeneration, stream: Stream, window: u64) {
        let listener = stream == Stream::Listener;
        let running = Running {
            stream,
            window,
            fake: Some(Fake::new(generation, listener, window, self.profile.wrong)),
            frozen: false,
            to: Pipe::new(),
            from: Pipe::new(),
            side: Side::default(),
        };
        self.peers.insert(generation, running);
    }

    /// Has a peer take `heard`, and does what it does.
    pub(crate) fn hear(&mut self, generation: PeerGeneration, heard: Heard) {
        let Some(peer) = self.peers.get_mut(&generation) else {
            return;
        };
        if peer.frozen {
            return;
        }
        let stream = peer.stream;
        let Some(fake) = &mut peer.fake else { return };
        let does = fake.step(heard, self.now);
        if fake.dump().abandoned {
            self.reached.insert(Fault::Abandoned);
        }
        for does in does {
            match does {
                Does::Send(wrote) => self.send(generation, stream, wrote),
                Does::Begin(call, takes) => {
                    let at = self.returns_at(stream, takes);
                    self.later.push((at, Later::Call(generation, call, takes)));
                }

                Does::Stopped(withdrawn) => {
                    if withdrawn {
                        self.reached.insert(Fault::Stopped);
                    }
                }
                Does::Broke(Broken { rule, how }) => self.broke(rule, how),
                Does::Progress(progress) => {
                    if let SpeechProgress::Ended { utterance } = progress {
                        let spoken = self.spoken.entry(utterance).or_default();
                        *spoken = spoken.saturating_add(1);
                    }
                    let at = after(self.now, self.chooser.pick(stream, &PIPES));
                    if let Some(peer) = self.peers.get_mut(&generation) {
                        put(&mut peer.from, at, Input::SpeechProgress(progress));
                    }
                }
            }
        }
    }

    fn send(&mut self, generation: PeerGeneration, stream: Stream, wrote: Wrote) {
        self.unready.remove(&generation);
        if let Of::Answer(number) = wrote.of()
            && !self.ended.insert((generation, number))
        {
            let how = format!("{number:?} was answered twice");
            self.broke(Rule::OneEnding, how);
        }
        let at = after(self.now, self.chooser.pick(stream, &PIPES));
        let input = match wrote {
            Wrote::Listener(message) => Input::Listener(generation, message),
            Wrote::Outpost(message) => Input::Outpost(generation, message),
        };
        if let Some(peer) = self.peers.get_mut(&generation) {
            put(&mut peer.from, at, input);
        }
    }

    /// When a call returns, its application willing.
    fn returns_at(&mut self, stream: Stream, takes: Takes) -> Time {
        let slow = matches!(takes, Takes::Application(_)) && self.profile.faults;
        let took = if takes == Takes::Voice {
            self.chooser.pick(stream, &VOICES)
        } else if slow && self.chooser.draw(stream, 64) == 63 {
            SLOW
        } else {
            self.chooser.pick(stream, &CALLS)
        };
        after(self.now, took)
    }

    /// A peer's call returns.
    fn returned(&mut self, of: PeerGeneration, call: u64, takes: Takes) {
        let Takes::Application(number) = takes else {
            self.hear(of, Heard::Did(call, 0, false));
            return;
        };
        let reads = self.peers.get(&of).map_or(0, |peer| peer.window);
        let window = self.about.get(&number).copied().unwrap_or(reads);
        let destroyed = self.profile.faults && self.chooser.draw(Stream::Outposts, 16) == 15;
        let gone = destroyed || self.app(window).is_none();
        if gone {
            self.reached.insert(Fault::Gone);
        }
        if !self.dues.contains_key(&number) {
            self.reached.insert(Fault::Late);
        }
        // What was asked may move the focus, as activating does.
        let moves = self.chooser.draw(Stream::Outposts, 4);
        if moves == 2 {
            self.happens(window, Happened::Focus);
        }
        self.hear(of, Heard::Did(call, window, gone));
        if moves == 3 {
            self.happens(window, Happened::Focus);
        }
    }

    /// Chooses how many steps the next ending is away.
    fn next_end(&mut self) {
        self.end_in = if self.profile.faults {
            self.chooser.draw(Stream::Ends, 300)
        } else {
            0
        };
        // The plainest choice is that nothing ends again.
        if self.end_in == 0 {
            self.end_in = u32::MAX;
        }
    }

    /// Ends a process, freezes one, or has an application exit or stall.
    fn end_one(&mut self) {
        let Some((place, app)) = any_app(&mut self.chooser, &mut self.apps, Stream::Ends) else {
            return;
        };
        let (pid, windows) = (app.pid, app.windows);
        let peer = match self.chooser.draw(Stream::Ends, 6) {
            0 => Peer::Outpost(jobs::run(pid)),
            1 => Peer::Listener,
            2 => {
                // Core learns of an exit from the listener alone, which
                // watches the desktop from before any outpost runs once it
                // is always listening (`docs/design/protocol.md`, change
                // 4); until then an exit no listener hears is not made.
                let listens = |peer: &Running| peer.fake.as_ref().is_some_and(Fake::listens);
                if !self.peers.values().any(listens) {
                    return;
                }
                self.reached.insert(Fault::Exited);
                let [first, _] = windows;
                self.happens(first, Happened::Exited(pid));
                self.apps.remove(place);
                let at = after(self.now, self.chooser.pick(Stream::Ends, &LAUNCHES));
                self.later.push((at, Later::Launch));
                return;
            }
            3 => {
                let serving = self.core.serving(Peer::Outpost(jobs::run(pid)));
                if let Some(peer) = serving.and_then(|serving| self.peers.get_mut(&serving)) {
                    peer.frozen = true;
                    self.reached.insert(Fault::Frozen);
                }
                return;
            }
            _ => {
                let lasts = self.chooser.pick(Stream::Ends, &STALLS);
                let window = self.chooser.pick(Stream::Ends, &windows);
                app.stalls = (window, self.now.0..self.now.0.saturating_add(lasts));
                return;
            }
        };
        if let Some(generation) = self.core.serving(peer) {
            let unready = self.starting.contains(&generation) || self.unready.contains(&generation);
            match self.peers.get(&generation).map(|peer| peer.fake.as_ref()) {
                _ if unready => {
                    self.reached.insert(Fault::EndedUnready);
                }
                Some(Some(fake)) if !fake.dump().open.is_empty() => {
                    self.reached.insert(Fault::EndedAsked);
                }
                _ => {}
            }
            self.end(generation, ChildEnd::Crashed(CRASHED));
        }
    }

    /// The children Core's shell runs: those it is launching, and those
    /// whose pipe it has not closed.
    pub(crate) fn runs(&self) -> BTreeSet<PeerGeneration> {
        let live = self.peers.keys().filter(|peer| **peer != self.speech);
        live.chain(&self.starting).copied().collect()
    }

    /// Ends a child, which exits for `end`: its pipe ends after what it
    /// wrote, and one still launching fails to start.
    fn end(&mut self, generation: PeerGeneration, end: ChildEnd) {
        let at = after(self.now, self.chooser.pick(Stream::Ends, &PIPES));
        if self.starting.remove(&generation) {
            self.later.push((
                at,
                Later::Core(Input::LaunchFailed(LaunchTicket::fixture(generation))),
            ));
            return;
        }
        if let Some(peer) = self.peers.get_mut(&generation)
            && peer.fake.take().is_some()
        {
            self.exits.insert(generation, end);
            put(&mut peer.from, at, Input::PipeEnded(generation));
        }
    }

    /// Core's shell opens `run`'s program for the outpost `generation`,
    /// which takes as long as a call.
    pub(crate) fn opens(&mut self, generation: PeerGeneration, run: ProcessRun) {
        let at = after(self.now, self.chooser.pick(Stream::Starts, &CALLS));
        self.later.push((at, Later::Opens(generation, run)));
    }

    /// Core's shell launches the child `generation`, which takes as long as
    /// a call.
    pub(crate) fn launches(&mut self, generation: PeerGeneration, kind: ChildKind) {
        self.starting.insert(generation);
        let at = after(self.now, self.chooser.pick(Stream::Starts, &CALLS));
        self.later.push((at, Later::Launches(generation, kind)));
    }

    /// The child `generation` runs, and its pipe opens.
    fn launched(&mut self, generation: PeerGeneration, kind: ChildKind) {
        if !self.starting.remove(&generation) {
            return;
        }
        let (stream, window) = match kind {
            ChildKind::Listener => (Stream::Listener, 0),
            ChildKind::Outpost => {
                let reads = self.apps.iter().find(|app| {
                    self.core.serving(Peer::Outpost(jobs::run(app.pid))) == Some(generation)
                });
                (Stream::Outposts, reads.map_or(0, |app| app.windows[0]))
            }
        };
        self.start(generation, stream, window);
        self.unready.insert(generation);
        self.feed(Input::Launched(
            LaunchTicket::fixture(generation).launched(),
            Pid(1),
        ));
    }

    /// Core's shell closes the child `generation`'s pipe, and the child
    /// exits after it, for the reason it ended or because its pipe closed.
    pub(crate) fn closes(&mut self, generation: PeerGeneration) {
        self.judge_end(generation);
        self.peers.remove(&generation);
        self.starting.remove(&generation);
        self.unready.remove(&generation);
        let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
        let end = self.exits.remove(&generation).unwrap_or(closed);
        let at = after(self.now, self.chooser.pick(Stream::Ends, &PIPES));
        self.later
            .push((at, Later::Core(Input::Exited(generation, end))));
    }

    /// Core's shell ends the child `generation`, which exits.
    pub(crate) fn ends(&mut self, generation: PeerGeneration) {
        let at = after(self.now, self.chooser.pick(Stream::Ends, &PIPES));
        let ended = Input::Exited(generation, ChildEnd::EndedByCore);
        self.later.push((at, Later::Core(ended)));
    }

    // The applications.

    pub(crate) fn app(&self, window: u64) -> Option<&App> {
        self.apps.iter().find(|app| app.windows.contains(&window))
    }

    fn runs_app(&self, pid: Pid) -> bool {
        self.apps.iter().any(|app| app.pid == pid)
    }

    /// Starts an application, which Windows may give an exited one's id.
    fn launch(&mut self) {
        self.launched = self.launched.saturating_add(1);
        let wants = |pid: &Pid| {
            self.core
                .core()
                .peers()
                .wants(Peer::Outpost(jobs::run(*pid)))
        };
        let free = self.free.iter().position(|pid| !wants(pid));
        let free = free.filter(|_free| self.chooser.draw(Stream::Ends, 4) == 3);
        let pid = if let Some(free) = free {
            self.reached.insert(Fault::Reused);
            self.free.remove(free)
        } else {
            Pid(self.launched.saturating_mul(10).saturating_add(30))
        };
        let window = u64::from(self.launched).saturating_mul(2);
        self.apps.push(App {
            pid,
            windows: [window.saturating_sub(1), window],
            stalls: (0, 0..0),
            uia: self.launched.is_multiple_of(2),
        });
        self.queue(jobs::outpost(pid));
    }

    /// The application of `window` does something, unless it is stalled.
    pub(crate) fn happens(&mut self, window: u64, happened: Happened) {
        let exits = matches!(happened, Happened::Exited(_));
        let Some(app) = self.app(window) else { return };
        if !exits && app.busy_until(window, self.now).is_some() {
            return;
        }
        let pid = app.pid;
        let reads = |peer: &Running| app.windows.contains(&peer.window);
        let readers = self
            .peers
            .iter()
            .filter(|(_, peer)| peer.stream == Stream::Listener || reads(peer));
        let readers: Vec<PeerGeneration> = readers.map(|(reader, _)| *reader).collect();
        for reader in readers {
            self.hear(reader, Heard::Happened(pid, window, happened));
        }
    }

    /// Whether Windows says that `window` is hung.
    pub(crate) fn hung(&self, window: WindowHandle) -> bool {
        let app = self.app(window.0);
        app.is_some_and(|app| app.hung_since(window.0, self.now).is_some())
    }

    // The user.

    pub(crate) fn queue(&mut self, job: probe::Job) {
        self.feed(Input::Probe(job));
    }

    fn act(&mut self) {
        let Some(left) = self.acts.checked_sub(1) else {
            self.settle();
            return;
        };
        self.acts = left;
        self.act_at = after(self.now, self.chooser.pick(Stream::Script, &PAUSES));
        let kind = self.chooser.draw(Stream::Script, 16);
        if kind == 0 {
            return;
        }
        let Some((_, app)) = any_app(&mut self.chooser, &mut self.apps, Stream::Script) else {
            return;
        };
        let (pid, windows) = (app.pid, app.windows);
        let chooser = &mut self.chooser;
        // The recorded choices of `fixed()` draw one here.
        let _ = chooser.draw(Stream::Script, 2);
        let window = chooser.pick(Stream::Script, &windows);
        let read = Read {
            peer: Peer::Outpost(jobs::run(pid)),
            window,
            then: chooser.pick(Stream::Script, &[Then::Keep, Then::LetGo, Then::Activate]),
        };
        let other = chooser.draw(Stream::Script, 2) == 1;
        let awaits = [Awaits::Answer, Awaits::Node, Awaits::Nothing];
        let awaits = chooser.pick(Stream::Script, &awaits);
        let mut draw = |below| self.chooser.draw(Stream::Script, below);
        let found = self.found.0.clone();
        let job = match kind {
            1..=3 => jobs::reads(read, found),
            4 | 5 => jobs::calls(read.peer, window, awaits),
            6 => jobs::pumps(read, other, found),
            7 => jobs::burst(3),
            8 => jobs::waits(Duration::from_millis(150)),
            9 => jobs::copies(found),
            10 => {
                let mark = self.marks;
                self.marks = mark.saturating_add(1);
                jobs::says_for_record(mark)
            }
            11 if other => jobs::compares(found),
            11 => jobs::updates(),
            12 | 13 => {
                self.press(read);
                return;
            }
            14 => {
                // Now and then no window is in front, as on the lock screen.
                self.front = (draw(8) < 7).then_some(window);
                self.happens(window, Happened::Foreground);
                return;
            }
            _ => {
                // Now and then an application floods.
                let events = if draw(16) == 15 { 100 } else { 1 };
                let happened = self
                    .chooser
                    .pick(Stream::Script, &[Happened::Focus, Happened::Changed]);
                let events =
                    (0..events).map(|event: u64| after(self.now, event.saturating_mul(100)));
                let events = events.map(|at| (at, Later::Happens(window, happened)));
                self.later.extend(events);
                return;
            }
        };
        self.queue(job);
    }

    /// Presses a key the hook holds, with its command. A letter may follow
    /// it.
    pub(crate) fn press(&mut self, read: Read) {
        let (key, press) = self.keyboard.press(self.now);
        self.pressed(key);
        let found = self.found.0.clone();
        let job = match self.profile.press {
            Some(job) => job(key, found),
            None => jobs::caret(key, read, found),
        };
        self.feed(Input::Pressed(press, Resolved::Runs(job.into())));
        if self.profile.faults && self.chooser.draw(Stream::Script, 8) == 7 {
            let at = after(self.now, 10_000);
            self.later.push((at, Later::ResetKeys));
        }
        if self.chooser.draw(Stream::Script, 2) == 1 {
            let types = [(20_000, true), (90_000, false)];
            let types = types.map(|(wait, down)| (after(self.now, wait), Later::Types(down)));
            self.later.extend(types);
        }
    }

    /// Nothing more happens: the applications go on, and every later choice
    /// is the plainest.
    fn settle(&mut self) {
        self.chooser.settle();
        self.end_in = u32::MAX;
        for app in &mut self.apps {
            app.stalls = (0, 0..0);
        }
        self.settle_by = Some(after(self.now, SETTLES));
    }
}
