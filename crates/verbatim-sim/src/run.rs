//! One run: the scheduler, which owns the clock, the pipes, the peers'
//! starts and ends, and everything Core's shell does.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use verbatim_core_rewrite::probe::{self, Stage, Woke};
use verbatim_core_rewrite::{Decision, Driver, Effect, Ends, Input, Peer, Press, ShellWork, Tag};
use verbatim_core_rewrite::{WorkDone, WorkFailed};
use verbatim_model::peer::{
    AbortedBy, Answer, Asked, Bound, EndReason, Item, Part, PeerGeneration, RequestNumber, Role,
    Time, ToPeer, Unanswered,
};
use verbatim_model::stroke::{HeldStroke, Stroke};
use verbatim_model::{KeySeq, UtteranceId};

use crate::Process;
use crate::check::{Broken, MOST_KEPT, Rule, Wrong};
use crate::choices::{Choices, Chooser, Stream};
use crate::fake::{Does, Fake, Happened, Heard, Job, Shown};
use crate::jobs::{self, APPS, Read, Then};

/// What a run is made of, beside its choices.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// How many things the user and the applications do.
    pub acts: u32,
    /// Whether peers hang and end, and applications hang and exit.
    pub faults: bool,
    /// Whether something arrives on both sides of each answer the front job
    /// awaits.
    pub interleaved: bool,
    /// A deliberate mistake.
    pub wrong: Option<Wrong>,
    /// What a press of a key queues, in place of its command.
    pub press: Option<PressJob>,
}

/// Makes the job a key press queues, which reports what it finds broken.
pub type PressJob = fn(KeySeq, Sender<Broken>) -> probe::Job;

/// How a run went.
#[derive(Debug)]
pub struct Ran {
    /// Its choices, which replay it.
    pub choices: Choices,
    /// The first rule it broke.
    pub broken: Option<Broken>,
    /// The faults it reached.
    pub reached: BTreeSet<Fault>,
    /// Each input Core took, with what it did.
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
    /// A read was done at its due time, or past it.
    Late,
    /// A read's call hung.
    Never,
    /// The foreground left the window of a call Core had withdrawn.
    Stopped,
    /// A read's object was gone.
    Gone,
    /// Core's timer and something else fell due together.
    Together,
    /// Something arrived on both sides of an awaited answer.
    Between,
}

/// A pipe, first in and first out.
type Pipe<T> = VecDeque<(Time, T)>;

/// Puts `what` on `pipe`, to arrive at `at` or behind what is ahead of it.
fn put<T>(pipe: &mut Pipe<T>, at: Time, what: T) {
    let ahead = pipe.back().map_or(Time(0), |(ahead, _)| *ahead);
    pipe.push_back((at.max(ahead), what));
}

/// A peer's process with its pipes.
struct Running {
    stream: Stream,
    fake: Option<Fake>,
    /// Whether it does nothing any more.
    frozen: bool,
    to: Pipe<Heard>,
    from: Pipe<Input>,
}

/// What happens at a time of its own.
enum Later {
    /// A peer's job is done.
    Job(PeerGeneration, Job),
    /// Core's shell has an input for it.
    Core(Input),
}

/// What can happen next.
#[derive(Clone, Copy)]
enum Next {
    Act,
    Wake,
    Later(usize),
    To(PeerGeneration),
    From(PeerGeneration),
}

/// How long messages take.
const DELAYS: [u64; 6] = [0, 1, 10, 50, 150, 500];

/// How long may pass between acts.
const PAUSES: [u64; 8] = [0, 0, 1, 10, 50, 150, 500, 3_000];

/// How long Core and its peers have to settle once nothing more happens,
/// longer than a peer waits to be run again and a request is awaited.
const SETTLES: Duration = Duration::from_secs(90);

/// How many of Core's steps shrinking may take, some seconds' worth.
const SHRINKS_FOR: usize = 500_000;

const fn after(now: Time, milliseconds: u64) -> Time {
    Time(now.0 + milliseconds * 1_000)
}

struct Sim {
    core: Driver,
    now: Time,
    profile: Profile,
    chooser: Chooser,
    peers: BTreeMap<PeerGeneration, Running>,
    supervisor: PeerGeneration,
    later: Vec<(Time, Later)>,
    /// The time Core last asked to be woken.
    wake_at: Option<Time>,
    /// How many acts are left, and when the next comes.
    acts: u32,
    act_at: Time,
    /// How many steps are left until something ends.
    end_in: u32,
    /// When everything must have settled, once the acts are over.
    settle_by: Option<Time>,
    hung: BTreeSet<u64>,
    /// The jobs whose calls hang until all is quiet.
    hung_calls: Vec<Later>,
    keys: u64,
    /// The time each request was promised to end by.
    dues: BTreeMap<RequestNumber, Time>,
    ended: BTreeSet<(PeerGeneration, RequestNumber)>,
    /// How many endings each utterance has had.
    spoken: BTreeMap<UtteranceId, u32>,
    found: (Sender<Broken>, Receiver<Broken>),
    broken: Option<Broken>,
    reached: BTreeSet<Fault>,
    log: Vec<String>,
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
            return false;
        }
        let again = replayed(choices, profile);
        steps.set(steps.get() + again.log.len());
        again.broken.map(|broken| broken.rule) == rule
    })
}

/// Runs twice, since the same choices must give the same run.
fn run(profile: Profile, chooser: &dyn Fn() -> Chooser) -> Ran {
    let mut first = Sim::new(profile, chooser()).run();
    let second = Sim::new(profile, chooser()).run();
    let mut both = first.log.iter().zip(&second.log);
    if first.broken.is_none()
        && let Some((one, other)) = both.find(|(one, other)| one != other)
    {
        let how = format!("{one}\nthen\n{other}");
        first.broken = Some(Broken::new(Rule::Determinism, how));
    }
    first
}

impl Sim {
    fn new(profile: Profile, chooser: Chooser) -> Self {
        let core = Driver::new(Time(0)).disturbing();
        let own = |peer| core.serving(peer).expect("it runs as long as Core");
        let (supervisor, speech) = (own(Peer::Supervisor), own(Peer::Speech));
        let mut sim = Self {
            core,
            now: Time(0),
            profile,
            chooser,
            peers: BTreeMap::new(),
            supervisor,
            later: Vec::new(),
            wake_at: None,
            acts: profile.acts,
            act_at: Time(0),
            end_in: 0,
            settle_by: None,
            hung: BTreeSet::new(),
            hung_calls: Vec::new(),
            keys: 0,
            dues: BTreeMap::new(),
            ended: BTreeSet::new(),
            spoken: BTreeMap::new(),
            found: channel(),
            broken: None,
            reached: BTreeSet::new(),
            log: Vec::new(),
        };
        sim.start(supervisor, Stream::Supervisor);
        sim.start(speech, Stream::Speech);
        sim.next_end();
        sim
    }

    fn run(mut self) -> Ran {
        self.feed(Input::Time);
        self.queue(jobs::listener());
        for pid in APPS {
            self.queue(jobs::outpost(pid));
        }
        while self.broken.is_none() && !self.settled() {
            self.next();
        }
        Ran {
            choices: self.chooser.made(),
            broken: self.broken,
            reached: self.reached,
            log: self.log,
        }
    }

    fn broke(&mut self, rule: Rule, how: impl Into<String>) {
        self.broken.get_or_insert(Broken::new(rule, how));
    }

    // The schedule.

    /// Everything that can happen, with the time it can from.
    fn possible(&self) -> Vec<(Time, Next)> {
        let mut possible = Vec::new();
        if self.settle_by.is_none() {
            possible.push((self.act_at, Next::Act));
        }
        possible.extend(self.wake_at.map(|at| (at, Next::Wake)));
        let later = self.later.iter().enumerate();
        possible.extend(later.map(|(place, (at, _))| (*at, Next::Later(place))));
        for (generation, peer) in &self.peers {
            possible.extend(peer.to.front().map(|(at, _)| (*at, Next::To(*generation))));
            let from = peer.from.front();
            possible.extend(from.map(|(at, _)| (*at, Next::From(*generation))));
        }
        possible
    }

    /// Does the next thing, one of those due together.
    fn next(&mut self) {
        let possible = self.possible();
        let Some(at) = possible.iter().map(|(at, _)| *at).min() else {
            self.broke(Rule::Wakes, "nothing will ever happen again");
            return;
        };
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
                Later::Job(generation, job) => {
                    let gone = self.profile.faults && matches!(job, Job::Batch(..));
                    let gone = gone && self.chooser.draw(Stream::Outposts, 8) == 7;
                    if gone {
                        self.reached.insert(Fault::Gone);
                    }
                    self.hear(generation, Heard::Did(job, gone));
                }
                Later::Core(input) => self.feed(input),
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

    /// Hands Core the next message of a peer's, with others on both sides of
    /// it when it answers the front job.
    fn deliver(&mut self, generation: PeerGeneration) {
        let peer = self.peers.get(&generation);
        let next = peer.and_then(|peer| peer.from.front());
        let awaited = self.core.dump().awaited();
        let answers = matches!(
            next,
            Some((_, Input::Answer(_, answer))) if Some(answer.number) == awaited
        );
        let between = self.profile.interleaved && answers;
        if between {
            self.reached.insert(Fault::Between);
            self.arrivals(Some(generation));
        }
        self.take(generation);
        if between {
            self.arrivals(None);
        }
    }

    /// Hands Core the next message of a peer's, and does what the user's and
    /// Windows's side of it brings.
    fn take(&mut self, generation: PeerGeneration) {
        let peer = self.peers.get_mut(&generation);
        let Some((_, input)) = peer.and_then(|peer| peer.from.pop_front()) else {
            return;
        };
        let mut next = None;
        match &input {
            Input::Answer(_, Answer { number, part }) => match part {
                Part::Item {
                    item: Item::Ready, ..
                } if self.core.serving(Peer::Listener) == Some(PeerGeneration(*number)) => {
                    next = Some((self.now, jobs::follow()));
                }
                Part::Item {
                    item: Item::ProcessExited { pid },
                    ..
                } => {
                    // Windows gives its number to a new application.
                    let at = after(self.now, self.delay(Stream::Ends));
                    next = Some((at, jobs::outpost(*pid)));
                    self.reached.insert(Fault::Reused);
                }
                _ => {}
            },
            Input::PipeEnded(_) => drop(self.peers.remove(&generation)),
            _ => {}
        }
        self.feed(input);
        if let Some((at, job)) = next {
            self.later.push((at, Later::Core(Input::Probe(job))));
        }
    }

    /// Delivers at once what is on its way on some of the pipes but `not`'s,
    /// whose next message is to come, and all of the listener's, with a focus
    /// among it.
    fn arrivals(&mut self, not: Option<PeerGeneration>) {
        self.happen(Happened::Focus);
        let listener = self.core.serving(Peer::Listener);
        let pipes: Vec<PeerGeneration> = self.peers.keys().copied().collect();
        for pipe in pipes.into_iter().filter(|pipe| Some(*pipe) != not) {
            let len = self.peers.get(&pipe).map_or(0, |peer| peer.from.len());
            let some = if Some(pipe) == listener {
                len
            } else {
                let below = u32::try_from(len).map_or(u32::MAX, |len| len + 1);
                self.chooser.draw(Stream::Order, below) as usize
            };
            for _ in 0..some {
                self.take(pipe);
            }
        }
    }

    fn delay(&mut self, stream: Stream) -> u64 {
        self.chooser.pick(stream, &DELAYS)
    }

    // Peers.

    fn start(&mut self, generation: PeerGeneration, stream: Stream) {
        let running = Running {
            stream,
            fake: Some(Fake::new(self.profile.wrong)),
            frozen: false,
            to: Pipe::new(),
            from: Pipe::new(),
        };
        self.peers.insert(generation, running);
    }

    /// Has a peer take `heard`, and does what it does.
    fn hear(&mut self, generation: PeerGeneration, heard: Heard) {
        let Some(peer) = self.peers.get_mut(&generation) else {
            return;
        };
        if peer.frozen {
            return;
        }
        let stream = peer.stream;
        let does = peer.fake.as_mut().map(|fake| fake.step(heard, self.now));
        for does in does.unwrap_or_default() {
            match does {
                Does::Send(answer) => self.send(generation, stream, answer),
                Does::Begin(job) => {
                    let at = self.done_at(stream, &job);
                    let job = Later::Job(generation, job);
                    match at {
                        Some(at) => self.later.push((at, job)),
                        None => self.hung_calls.push(job),
                    }
                }
                Does::Ready(served, role) => {
                    let stream = match role {
                        Role::Listener => Stream::Listener,
                        Role::Outpost(_) => Stream::Outposts,
                    };
                    self.start(PeerGeneration(served), stream);
                }
                Does::End(served) => self.end(PeerGeneration(served)),
                Does::Stopped => drop(self.reached.insert(Fault::Stopped)),
                Does::Broke(Broken { rule, how }) => self.broke(rule, how),
            }
        }
    }

    fn send(&mut self, generation: PeerGeneration, stream: Stream, answer: Answer) {
        match &answer.part {
            Part::Final(_) if !self.ended.insert((generation, answer.number)) => {
                let how = format!("{:?} was answered twice", answer.number);
                self.broke(Rule::OneEnding, how);
            }
            Part::Item {
                item: Item::Ended { utterance },
                ..
            } => *self.spoken.entry(*utterance).or_default() += 1,
            _ => {}
        }
        let at = after(self.now, self.delay(stream));
        if let Some(peer) = self.peers.get_mut(&generation) {
            put(&mut peer.from, at, Input::Answer(generation, answer));
        }
    }

    /// When a peer's job is done; `None` for a hung call.
    fn done_at(&mut self, stream: Stream, job: &Job) -> Option<Time> {
        let hangs = self.profile.faults && matches!(job, Job::Batch(..));
        let slow = if hangs {
            self.chooser.draw(stream, 24)
        } else {
            0
        };
        let due = match job {
            Job::Batch(number, _) => self.dues.get(number).copied(),
            _ => None,
        };
        match slow {
            21 | 22 => drop(self.reached.insert(Fault::Late)),
            23 => drop(self.reached.insert(Fault::Never)),
            _ => {}
        }
        match (slow, due) {
            (21, Some(due)) => Some(due),
            (22, Some(due)) => Some(after(due, 100)),
            (23, _) => None,
            _ => Some(after(self.now, self.delay(stream))),
        }
    }

    /// Chooses how many steps the next ending is away.
    fn next_end(&mut self) {
        self.end_in = if self.profile.faults {
            self.chooser.draw(Stream::Ends, 100)
        } else {
            0
        };
        // The plainest choice is that nothing ends again.
        if self.end_in == 0 {
            self.end_in = u32::MAX;
        }
    }

    /// Ends a process or an application, freezes a process, or hangs an
    /// application's window or lets it go on.
    fn end_one(&mut self) {
        let pid = self.chooser.pick(Stream::Ends, &APPS);
        let window = u64::from(pid.0);
        let peer = match self.chooser.draw(Stream::Ends, 6) {
            0 => Peer::Outpost(pid),
            1 => Peer::Listener,
            5 => {
                let serving = self.core.serving(Peer::Outpost(pid));
                if let Some(peer) = serving.and_then(|serving| self.peers.get_mut(&serving)) {
                    peer.frozen = true;
                    self.reached.insert(Fault::Frozen);
                }
                return;
            }
            2 => {
                self.reached.insert(Fault::Exited);
                self.happen(Happened::Exited(pid));
                return;
            }
            _ => {
                if !self.hung.remove(&window) {
                    self.hung.insert(window);
                }
                return;
            }
        };
        if let Some(generation) = self.core.serving(peer) {
            match self.peers.get(&generation).map(|peer| peer.fake.as_ref()) {
                None => drop(self.reached.insert(Fault::EndedUnready)),
                Some(Some(fake)) if !fake.dump().open.is_empty() => {
                    self.reached.insert(Fault::EndedAsked);
                }
                Some(_) => {}
            }
            self.end(generation);
        }
    }

    /// Ends a process the supervisor runs.
    fn end(&mut self, generation: PeerGeneration) {
        self.hear(self.supervisor, Heard::Ended(generation.0));
        let delay = match self.peers.get(&generation) {
            Some(peer) if peer.fake.is_some() => self.delay(Stream::Ends),
            _ => return,
        };
        if let Some(peer) = self.peers.get_mut(&generation) {
            peer.fake = None;
            let at = after(self.now, delay);
            put(&mut peer.from, at, Input::PipeEnded(generation));
        }
    }

    fn happen(&mut self, happened: Happened) {
        if let Some(listener) = self.core.serving(Peer::Listener) {
            self.hear(listener, Heard::Happened(happened));
        }
    }

    // Core's shell.

    fn queue(&mut self, job: probe::Job) {
        self.feed(Input::Probe(job));
    }

    /// Hands Core `input`, and then each request its shell refuses to send.
    fn feed(&mut self, input: Input) {
        let late = self.dues.iter().find(|(_, due)| **due < self.now);
        if let Some(how) = late.map(|late| format!("{late:?} is still awaited")) {
            self.broke(Rule::DueTimes, how);
        }
        let mut inputs = VecDeque::from([input]);
        while let Some(input) = inputs.pop_front() {
            let due = self.core.next_due();
            let early = due.is_none_or(|due| due > self.now);
            if matches!(input, Input::Time) && early && self.now > Time(0) {
                self.broke(Rule::Wakes, format!("woken with the next timer at {due:?}"));
            }
            let took = format!("{:?} {input:?}", self.now);
            let effects = self.core.step(input, self.now);
            self.log.push(format!("{took}: {effects:?}"));
            for effect in effects {
                inputs.extend(self.effect(effect));
            }
        }
        self.check();
    }

    /// Does `effect`, and returns what Core's shell says of it at once.
    fn effect(&mut self, effect: Effect) -> Option<Input> {
        match effect {
            Effect::Send(to, message, window) => {
                if let ToPeer::Ask(ask) = &message {
                    if window.is_some_and(|window| self.hung.contains(&window.0)) {
                        self.reached.insert(Fault::Refused);
                        return Some(Input::RefusedHung(ask.number));
                    }
                    if let (Bound::At(due), Asked::Batch(_), Some(_)) = (ask.due, &ask.ask, window)
                    {
                        self.dues.insert(ask.number, due);
                    }
                }
                self.write(to, Heard::Message(message));
            }
            Effect::ClosePipe(peer) => drop(self.peers.remove(&peer)),
            Effect::Say(utterance, ..) => {
                self.spoken.insert(utterance, 0);
                if let Some(speech) = self.core.serving(Peer::Speech) {
                    self.write(speech, Heard::Say(utterance));
                }
            }
            Effect::CheckHung(windows) => {
                let hung = windows.into_iter();
                let hung = hung.filter(|(_, window)| self.hung.contains(&window.0));
                let hung: Vec<_> = hung.map(|(number, _)| number).collect();
                if !hung.is_empty() {
                    let at = after(self.now, self.chooser.pick(Stream::Shell, &DELAYS));
                    self.later.push((at, Later::Core(Input::Hung(hung))));
                }
            }
            Effect::Work(..) if self.profile.wrong == Some(Wrong::LosesWork) => {}
            Effect::Work(number, work, not_after) => {
                let delay = self.delay(Stream::Shell);
                let done =
                    (work == ShellWork::ReadClipboard).then_some(WorkDone::Read(Err(WorkFailed)));
                let never = self.profile.faults && self.chooser.draw(Stream::Shell, 8) == 7;
                let (at, done) = if never {
                    (not_after, None)
                } else {
                    (after(self.now, delay), done)
                };
                self.later
                    .push((at, Later::Core(Input::Worked(number, done))));
            }
            Effect::WakeAt(_) if self.profile.wrong == Some(Wrong::NeverWakes) => {}
            Effect::WakeAt(Some(Time(at))) if self.profile.wrong == Some(Wrong::WakesEarly) => {
                self.wake_at = Some(Time(at - 1));
            }
            Effect::WakeAt(Some(at)) if self.profile.wrong == Some(Wrong::WakesLate) => {
                self.wake_at = Some(after(at, 1));
            }
            Effect::WakeAt(at) => self.wake_at = at,
            Effect::Log(Decision::Defect(defect)) => {
                let carried = matches!(defect, verbatim_core_rewrite::Defect::Carried(..));
                let rule = if carried {
                    Rule::Carried
                } else {
                    Rule::Defects
                };
                self.broke(rule, format!("{defect:?}"));
            }
            Effect::Log(decision @ (Decision::Malformed(..) | Decision::Untaken(_))) => {
                self.broke(Rule::Defects, format!("{decision:?}"));
            }
            Effect::Log(_) | Effect::SendKeys(_) | Effect::AbandonWork(_) => {}
        }
        None
    }

    /// Writes to a peer's pipe, which takes as long as the shell chooses.
    fn write(&mut self, to: PeerGeneration, heard: Heard) {
        let at = after(self.now, self.delay(Stream::Shell));
        if let Some(peer) = self.peers.get_mut(&to) {
            put(&mut peer.to, at, heard);
        }
    }

    /// Checks what holds after each step.
    fn check(&mut self) {
        if let Ok(Broken { rule, how }) = self.found.1.try_recv() {
            self.broke(rule, how);
        }
        let waits = |peer: &Running| {
            let waits = peer.fake.as_ref().is_some_and(Fake::waits);
            waits && peer.to.is_empty() && peer.from.is_empty()
        };
        let stuck = self.peers.iter().find(|(_, peer)| waits(peer));
        if let Some(how) = stuck.map(|(peer, _)| format!("{peer:?} waits for nothing on its way")) {
            self.broke(Rule::Windows, how);
        }
        let due = self.core.next_due();
        let mistimes = [Some(Wrong::WakesEarly), Some(Wrong::WakesLate)];
        if !mistimes.contains(&self.profile.wrong) && due != self.wake_at {
            let how = format!(
                "a timer is due at {due:?}, and Core wakes at {:?}",
                self.wake_at
            );
            self.broke(Rule::Wakes, how);
        }
        let requests = self.core.dump().requests().to_vec();
        self.dues.retain(|number, _| requests.contains(number));
    }

    // The user and the applications.

    fn act(&mut self) {
        let Some(left) = self.acts.checked_sub(1) else {
            self.settle();
            return;
        };
        self.acts = left;
        self.act_at = after(self.now, self.chooser.pick(Stream::Script, &PAUSES));
        let mut draw = |below| self.chooser.draw(Stream::Script, below);
        let kind = draw(16);
        if kind == 0 {
            return;
        }
        let pid = APPS[draw(2) as usize];
        let peer = if draw(4) == 3 {
            Peer::Listener
        } else {
            Peer::Outpost(pid)
        };
        let window = u64::from(pid.0);
        let read = Read {
            peer,
            window,
            stage: [Stage::Read, Stage::Caret, Stage::Hanging][draw(3) as usize],
            then: [Then::Keep, Then::LetGo, Then::Activate][draw(3) as usize],
        };
        let tag = [Tag::MouseMove, Tag::Focus, Tag::Command][draw(3) as usize];
        let ends = [Ends::Never, Ends::ForegroundLeft][draw(2) as usize];
        let job = match kind {
            0..=4 => jobs::reads(read, self.found.0.clone()),
            5 | 6 => jobs::calls(peer, window, ends, tag == Tag::Command),
            7 => jobs::pumps(),
            8 => jobs::supersedes(tag, 3),
            9 => jobs::waits(Duration::from_millis(150)),
            10 => jobs::copies(read.stage),
            11 => jobs::says_for_record(),
            15 => jobs::updates(read.stage),
            12 => {
                self.press(read);
                return;
            }
            13 => {
                self.happen(Happened::Foreground(window));
                return;
            }
            _ => {
                // Now and then an application floods.
                let events = if draw(16) == 15 { 100 } else { 1 };
                for _ in 0..events {
                    self.happen(Happened::Focus);
                }
                return;
            }
        };
        self.queue(job);
    }

    /// Presses a key the hook holds, and queues its command.
    fn press(&mut self, read: Read) {
        self.keys += 1;
        let key = KeySeq::new(self.keys);
        let stroke = Stroke {
            vk: 40,
            scan_code: 0,
            extended: false,
            sequence: 0,
        };
        let held = HeldStroke {
            stroke,
            modifiers: Vec::new(),
        };
        self.feed(Input::Pressed(Press::new(key, Some(held), self.now)));
        self.queue(match self.profile.press {
            Some(job) => job(key, self.found.0.clone()),
            None => jobs::passes(key, read),
        });
    }

    /// Nothing more happens: what hung goes on, and every later choice is
    /// the plainest.
    fn settle(&mut self) {
        self.chooser.settle();
        self.end_in = u32::MAX;
        self.hung.clear();
        let returned = self.hung_calls.drain(..).map(|job| (self.now, job));
        self.later.extend(returned);
        let by = u64::try_from(SETTLES.as_millis()).unwrap_or(u64::MAX);
        self.settle_by = Some(after(self.now, by));
    }

    /// Whether everything has settled, checking what holds then.
    fn settled(&mut self) -> bool {
        let Some(by) = self.settle_by else {
            return false;
        };
        match self.unsettled() {
            None => {
                self.check_settled();
                true
            }
            Some(Broken { rule, how }) if self.now > by => {
                self.broke(rule, how);
                true
            }
            Some(_) => false,
        }
    }

    fn fakes(&self) -> impl Iterator<Item = Shown> {
        let fakes = self.peers.values().filter_map(|peer| peer.fake.as_ref());
        fakes.map(Process::dump)
    }

    /// What has yet to come about, now that nothing more happens.
    fn unsettled(&self) -> Option<Broken> {
        let dump = self.core.dump();
        let idle = dump.front().is_none() && dump.waiting() == 0 && dump.paused().is_empty();
        let [one, other] = APPS.map(Peer::Outpost);
        let up = [Peer::Listener, one, other].into_iter().all(|peer| {
            let serving = self.core.serving(peer);
            serving.is_some_and(|serving| self.peers.contains_key(&serving))
                || !self.core.core().peers().wants(peer)
        });
        let thawed = self.peers.values().all(|peer| !peer.frozen);
        if !(idle && up && thawed) {
            let how = format!("idle {idle}, every peer up {up}, none frozen {thawed}: {dump:?}");
            return Some(Broken::new(Rule::Drains, how));
        }
        // Core says what it released with its next message.
        let leaks = |(kept, named): &(usize, usize)| kept > named || *named > MOST_KEPT;
        if let Some((kept, named)) = self.fakes().map(|fake| fake.kept).find(leaks) {
            let how = format!("{kept} ids are kept, {named} of them named");
            return Some(Broken::new(Rule::Leaks, how));
        }
        let pipes = |peer: &Running| peer.to.is_empty() && peer.from.is_empty();
        let quiet = self.later.is_empty() && self.peers.values().all(pipes);
        (!quiet).then(|| Broken::new(Rule::Drains, "messages never stop"))
    }

    /// Checks what holds once everything has settled.
    fn check_settled(&mut self) {
        let dump = self.core.dump();
        let awaited: BTreeSet<RequestNumber> = dump.requests().iter().copied().collect();
        let open: BTreeSet<RequestNumber> = self.fakes().flat_map(|fake| fake.open).collect();
        if awaited != open {
            let how = format!("Core awaits {awaited:?}, and its peers have {open:?}");
            self.broke(Rule::SameRequests, how);
        }
        let wrong = self.spoken.iter().find(|(_, endings)| **endings != 1);
        if let Some(how) = wrong.map(|(which, times)| format!("{which:?} ended {times} times")) {
            self.broke(Rule::Utterances, how);
        }
        let probe = &self.core.core().features.probe;
        let aborted = probe.woke().iter().find(|woke| match woke {
            Woke::Unanswered(Unanswered::Ended(EndReason::Aborted(by))) => {
                *by != AbortedBy::ForegroundLeft
            }
            _ => false,
        });
        if let Some(how) = aborted.map(|woke| format!("the record's request ended {woke:?}")) {
            self.broke(Rule::Aborts, how);
        }
        if dump.utterances() > 0 {
            self.broke(Rule::Utterances, "Core awaits an utterance that ended");
        }
    }
}
