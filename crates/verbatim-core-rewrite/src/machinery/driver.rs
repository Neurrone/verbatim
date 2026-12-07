//! The driver: Core's one step, which takes an input at once, on the
//! driver's own records, and then runs the queue's jobs until each waits
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules").

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::Discriminant;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Batch, Done, MOST_ABANDONED, Malformed, Results, StepOutcome};
use verbatim_model::peer::plan::Prepared;
use verbatim_model::peer::{
    AbortedBy, Answer, Ask, Asked, Bound, Cancel, CancelReason, Counted, EndReason, Handled,
    HeldView, IdRef, Item, Node, Outcome, Part, PeerGeneration, ProcessKey, RequestNumber, Role,
    Tell, Time, ToPeer, Unanswered, WINDOW,
};
use verbatim_model::property::PropertyId;
use verbatim_model::request::{FollowGroup, ProgramOf};
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::tell::Payload;
use verbatim_model::{HANDLING_DEADLINE, KeySeq, Pid, ReaderSettings, UtteranceId, WindowHandle};

use super::applications;
use super::commands::{self, Chord, Emulated, Refused, Resolved};
use super::cx::Cx;
use super::event::Event;
use super::events::{self as lists, Outcome as Ran, Start};
use super::failure::{Fault, GaveUp, NeverSent};
use super::focus::{self, FocusHandle};
use super::keys::{HeldKey, KeySpeech, KeyState, Press, RELEASE_AFTER};
use super::kinds::Kind;
use super::links::{
    self, Delivered, Each, Ending, Generation, Halt, Life, Link, MOST_HELD, Names, Out, Owner,
    Peer, Posed, State, Unsent,
};
use super::peers::{self, Became};
use super::queue::{Front, Running, WaitPoint, Waits};
use super::settings::{AppName, Stack};
use super::speech::{Marked, Speech};
use super::thing::{Reader, Thing};
use super::tickets::{Awaited, Notice, Ticket, Timed, TimerNumber, Timers, after};
use super::what::On;
use super::work::{ShellWork, WorkDone};
use crate::core::Core;
#[cfg(any(test, feature = "sim"))]
use crate::features::probe;
use crate::features::{FocusSlot, Job};

mod check;
pub(super) mod runner;

pub use self::check::InUse;

/// How long a peer may be silent before it is probed.
pub(crate) const SILENT_FOR: Duration = Duration::from_secs(3);

/// How long a probed peer may stay silent before it is judged dead.
pub(crate) const PROBED_FOR: Duration = Duration::from_secs(6);

/// How often the check is made, and how long a wait lasts before it is ended
/// or frees its reader.
pub(crate) const CHECK: Duration = Duration::from_millis(500);

/// What Core's shell hands the driver.
#[derive(Debug)]
pub enum Input {
    /// A peer's message.
    Answer(PeerGeneration, Answer),
    /// A peer's message that did not decode.
    Undecoded(PeerGeneration),
    /// A peer's pipe ended, after every message it wrote.
    PipeEnded(PeerGeneration),
    /// A key was pressed, and this is what it comes to, found as it arrived
    /// ([`commands::resolve`](crate::commands::resolve)). A command's job
    /// owns the key if the hook held it.
    Pressed(Press, Resolved),
    /// The hook deferred a key behind a held one.
    Deferred {
        /// The key.
        stroke: Stroke,
        /// Whether it was pressed, or else released.
        pressed: bool,
    },
    /// The hook dropped its line of keys.
    KeysReset,
    /// The shell did not send this request, since its window is hung.
    RefusedHung(RequestNumber),
    /// The answer of the last [`Effect::Check`], read as it is given: the
    /// requests whose windows are hung, and what is in use, `None` with no
    /// window in front.
    Checked(Vec<RequestNumber>, Option<InUse>),
    /// A job's blocking work ended; `None` when it had not started in time.
    Worked(RequestNumber, Option<WorkDone>),
    /// The time of the last [`Effect::WakeAt`] came.
    Time,
    /// A probe to queue.
    #[cfg(any(test, feature = "sim"))]
    Probe(probe::Job),
}

/// What the driver has Core's shell do, in order.
#[derive(Debug)]
pub enum Effect {
    /// Send a peer a message, unless this window of the request is hung.
    Send(PeerGeneration, ToPeer, Option<WindowHandle>),
    /// Close a peer's pipe.
    ClosePipe(PeerGeneration),
    /// Speak.
    Say(UtteranceId, KeySeq, Speech),
    /// Tell the speech process the profile stack, which changed here, in
    /// order with speech.
    Profiles(Stack),
    /// Cut all speech, as NVDA's `speech.cancelSpeech` does.
    Cut,
    /// Drop these focus utterances, each where the speech process still
    /// holds it, as NVDA's speech manager drops cancelled speech
    /// (`speech/manager.py` 565 to 580): their subject is no longer current.
    /// An id it no longer holds is ignored.
    Cull(Vec<UtteranceId>),
    /// Send the program these keys.
    SendKeys(Vec<SentTransition>),
    /// Send the program this chord: its modifiers not down pressed first
    /// and released after, its key's press and its release.
    Press(Chord),
    /// Find which of these requests' windows are hung, and what is in use.
    Check(Vec<(RequestNumber, WindowHandle)>),
    /// Do this blocking work, unless this time has passed.
    Work(RequestNumber, ShellWork, Time),
    /// Give up on the worker doing this blocking work.
    AbandonWork(RequestNumber),
    /// Wake the driver once, at this time, and at no other.
    WakeAt(Option<Time>),
    /// Log a decision.
    Log(Decision),
}

/// A decision of the driver's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// A peer's message was for a request Core no longer awaits.
    Late(RequestNumber),
    /// A peer's message broke the protocol.
    Malformed(PeerGeneration, Option<Malformed>),
    /// An item no feature takes.
    Untaken(RequestNumber),
    /// A newer event of this watch replaced a waiting one.
    Replaced(RequestNumber),
    /// This watch ended, or could not be opened, in this way.
    WatchEnded(RequestNumber, WatchEnd),
    /// This caret watch was ended, by this.
    Aborted(RequestNumber, AbortedBy),
    /// The user had left what this request or blocking work was about.
    Left(RequestNumber),
    /// This job gave up, having last waited here, for this reason.
    GaveUp(&'static str, Option<WaitPoint>, GaveUp),
    /// What was to be kept for a focus was dropped, since its focus is not
    /// the one committed.
    NotFocused(NotKept),
    /// A peer's generation ended.
    Ended(Peer, PeerGeneration),
    /// A served process ended, for this reason.
    ServeEnded(PeerGeneration),
    /// Core holds this many of a reader's objects, more than it should ever
    /// need: references to them may be forgotten. Logged once for each run of
    /// the reader.
    ManyHeld(PeerGeneration, usize),
    /// An entry of an event's list ran: the event's number in its job, the
    /// entry's name and what it came to.
    Entry {
        /// The event.
        event: u32,
        /// The entry.
        entry: &'static str,
        /// What it came to.
        outcome: Ran,
    },
    /// A handler ran an event: its number, the number of the event whose
    /// handler ran it, its kind, its control and where its list started.
    Runs {
        /// The event.
        event: u32,
        /// The event it is inside, `None` outside any.
        inside: Option<u32>,
        /// Its kind.
        kind: &'static str,
        /// Which kind of control it is about.
        on: Discriminant<On>,
        /// Where its list started.
        start: Start,
    },
    /// Core could not make the data of the event of this number.
    Unmade {
        /// The event.
        event: u32,
        /// Why.
        why: GaveUp,
    },
    /// A focus executed inside the event of this number was committed.
    Refocused(Option<u32>),
    /// A tell carried a value of this property that Core cannot use, of
    /// another type or a range value that is not a finite number; the event
    /// keeps what was known of the property.
    Unusable(PropertyId),
    /// A defect of Core's own.
    Defect(Defect),
}

/// What was to be kept for a focus no longer committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotKept {
    /// A late result, for this slot.
    Late(FocusSlot),
    /// A review position.
    Review,
}

/// How a watch ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchEnd {
    /// Its peer ended it as a follow: what it watched is gone.
    Followed,
    /// Its peer refused it.
    Refused,
    /// It had no result, for this reason.
    Unanswered(Unanswered),
}

/// A defect of Core's own, on which the simulator fails a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defect {
    /// A job waited on something other than its context; it was ended.
    StrayWait,
    /// The front entry had no job to go on with; it was ended.
    LostJob,
    /// A plan broke a rule of the protocol, so this request was never sent.
    Plan(RequestNumber),
    /// A job read this request's answers through another plan's handle.
    Misread(RequestNumber),
    /// A handler ran an event nested deeper than any but a loop could.
    TooDeep,
    /// A job was answered with this fault, and gave up.
    Fault(Fault),
    /// A job acted on what it had read here, which changed across its wait
    /// there.
    #[cfg(feature = "sim")]
    Carried(&'static std::panic::Location<'static>, Option<WaitPoint>),
    /// A job decided here after its wait there, which only its first turn
    /// may do.
    #[cfg(feature = "sim")]
    DecidedLate(&'static std::panic::Location<'static>, Option<WaitPoint>),
}

/// Core's driver.
pub struct Driver {
    cx: Cx,
    /// The running job, last, and those paused under it.
    jobs: Vec<Running>,
}

/// What the driver and its running job take turns to use.
pub(super) struct Shared {
    pub(super) core: Core,
    /// The programs a listener told of, which have not exited, with their
    /// names. The next listener tells which of them have since.
    programs: BTreeMap<Pid, Told>,
    notices: Receiver<Notice>,
    check: check::Next,
    wake_at: Option<Time>,
    effects: Vec<Effect>,
    /// Whether what jobs have read is changed as each pumps.
    #[cfg(feature = "sim")]
    disturbs: bool,
    /// How many calls jobs have made in this step.
    #[cfg(feature = "sim")]
    calls: u32,
}

/// A program a listener told of.
#[derive(Debug)]
struct Told {
    key: ProcessKey,
    /// Its name, which the focus commit copies into each line entry of its
    /// windows.
    name: AppName,
}

/// Which kind of request carries an item: what decides which items it may
/// carry.
#[derive(Clone, Copy)]
enum Carrier {
    /// A watch on an object.
    Watch,
    /// The listener's watch on the desktop.
    Desktop,
    /// A `Serve` of a process.
    Serve,
    /// The speech process's `Listen`.
    Listen,
    /// Any other, which carries no item.
    Other,
}

impl Carrier {
    const fn of(owner: &Owner) -> Self {
        match owner {
            Owner::Watch(_) => Self::Watch,
            Owner::Desktop(_) => Self::Desktop,
            Owner::Serve(_) => Self::Serve,
            Owner::Listen(_) => Self::Listen,
            Owner::Front(_) | Owner::Call(_) | Owner::Ping(_) | Owner::Filters(_) => Self::Other,
        }
    }
}

impl Shared {
    /// Tells the speech process the profile stack, in order with speech, if
    /// it differs from the one that run of it was last told: the one path
    /// by which the stack is told, run at the end of every call that acts
    /// and before each utterance, so that a change by any of its inputs is
    /// told before any later speech.
    pub(super) fn tell_stack(&mut self) {
        let Some(speech) = self.core.links.serving(Peer::Speech) else {
            return;
        };
        let stack = self.core.stack();
        let Some(links::Kind::Speech { stack: told }) = self.core.links.told(speech) else {
            return;
        };
        if told.as_ref() == Some(&stack) {
            return;
        }
        *told = Some(stack.clone());
        self.effects.push(Effect::Profiles(stack));
    }

    /// The name of the program a window is of. A window whose program was
    /// not read, or whose program no listener told, names none.
    // TODO(port): a line an outpost read names the programs the listener
    // told of, and the others as none, until the listener is asked for them.
    pub(super) fn app_name(&self, program: ProgramOf) -> AppName {
        let told = match program {
            ProgramOf::Owner(pid) => self.programs.get(&pid),
            ProgramOf::Unreadable | ProgramOf::NotRead => None,
        };
        told.map_or(AppName::NotTold, |told| told.name.clone())
    }
}

/// What a dump shows of the driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// Where the front entry waits.
    front: Option<WaitPoint>,
    /// The request it awaits.
    awaited: Option<RequestNumber>,
    /// Where the jobs paused under it wait, the first to resume first.
    paused: Vec<WaitPoint>,
    /// How many entries wait.
    waiting: usize,
    /// The requests out, whoever owns them, with each batch that is to open a
    /// follow.
    requests: Vec<RequestNumber>,
    /// How many utterances Core keeps a record of.
    utterances: usize,
    /// How many of them are focus utterances with a subject, none once
    /// every utterance has ended.
    subjects: usize,
    /// How many of each reader's objects Core holds.
    held: Vec<(PeerGeneration, usize)>,
}

impl Dump {
    /// Where the front entry waits.
    #[must_use]
    pub const fn front(&self) -> Option<WaitPoint> {
        self.front
    }

    /// The request the front entry awaits.
    #[must_use]
    pub const fn awaited(&self) -> Option<RequestNumber> {
        self.awaited
    }

    /// Where the jobs paused under it wait, the first to resume first.
    #[must_use]
    pub fn paused(&self) -> &[WaitPoint] {
        &self.paused
    }

    /// How many entries wait.
    #[must_use]
    pub const fn waiting(&self) -> usize {
        self.waiting
    }

    /// The requests out, whoever owns them, with each batch that is to open a
    /// follow.
    #[must_use]
    pub fn requests(&self) -> &[RequestNumber] {
        &self.requests
    }

    /// How many utterances Core keeps a record of.
    #[must_use]
    pub const fn utterances(&self) -> usize {
        self.utterances
    }

    /// How many of them are focus utterances with a subject.
    #[must_use]
    pub const fn subjects(&self) -> usize {
        self.subjects
    }

    /// How many of each reader's objects Core holds.
    #[must_use]
    pub fn held(&self) -> &[(PeerGeneration, usize)] {
        &self.held
    }
}

impl std::fmt::Debug for Driver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.dump().fmt(formatter)
    }
}

impl Driver {
    /// Core as it starts, with the supervisor and the speech process up.
    #[must_use]
    pub fn new(now: Time, settings: &ReaderSettings) -> Self {
        let (notice, notices) = channel();
        let mut shared = Shared {
            core: Core::new(now, Timers::new(notice), settings),
            programs: BTreeMap::new(),
            notices,
            check: check::Next::None,
            wake_at: None,
            effects: Vec::new(),
            #[cfg(feature = "sim")]
            disturbs: false,
            #[cfg(feature = "sim")]
            calls: 0,
        };
        for peer in [Peer::Supervisor, Peer::Speech] {
            let generation = PeerGeneration(shared.core.mint());
            let mut kind = links::Kind::of(peer);
            if let links::Kind::Speech { stack } = &mut kind {
                // The speech process starts with the stack Core starts with.
                *stack = Some(shared.core.stack());
            }
            let state = State::Up(shared.generation(generation));
            shared.core.links.open(generation, Link { kind, state });
        }
        if let Some(speech) = shared.core.links.serving(Peer::Speech) {
            shared.post_own(speech, Asked::Listen, Owner::Listen(speech), None);
        }
        shared.run_peer(Peer::Listener);
        Self {
            cx: Cx::new(Rc::new(RefCell::new(shared))),
            jobs: Vec::new(),
        }
    }

    /// The generation that serves `peer`, whose pipe carries its messages.
    #[must_use]
    pub fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        self.core().links.serving(peer)
    }

    /// Core's records, let go of before the next step.
    #[must_use]
    pub fn core(&self) -> Ref<'_, Core> {
        Ref::map(self.cx.shared.borrow(), |shared| &shared.core)
    }

    /// What a dump shows.
    #[must_use]
    pub fn dump(&self) -> Dump {
        let core = self.core();
        let front = core.queue.front();
        let requests = core.links.requests().into_iter();
        Dump {
            front: front.and_then(Front::point),
            awaited: front.and_then(|front| match front.run.waits {
                Waits::Answer { number, .. } | Waits::CaretWatch { number, .. } => Some(number),
                Waits::Nothing { .. } | Waits::Work { .. } => None,
            }),
            paused: core.queue.paused(),
            waiting: core.queue.len(),
            requests: requests.map(|(number, _)| number).collect(),
            utterances: core.utterances.awaited(),
            subjects: core.utterances.subjects(),
            held: core.links.held(),
        }
    }

    /// When the earliest timer is due.
    #[must_use]
    pub fn next_due(&self) -> Option<Time> {
        self.core().timers.next()
    }

    /// Has each pump also run a job that changes what the pumping one read.
    #[cfg(feature = "sim")]
    #[must_use]
    pub fn disturbing(self) -> Self {
        self.cx.shared.borrow_mut().disturbs = true;
        self
    }

    /// Loses the running job, as only a defect could.
    #[cfg(test)]
    pub(crate) fn lose_job(&mut self) {
        drop(self.jobs.pop());
    }

    /// Takes `input` at `now`, and runs what it lets run.
    pub fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        self.cx.shared.borrow_mut().begin(input, now);
        self.run();
        let mut shared = self.cx.shared.borrow_mut();
        shared.write();
        std::mem::take(&mut shared.effects)
    }
}

impl Shared {
    /// Takes `input` at `now`, and fires the timers due.
    fn begin(&mut self, input: Input, now: Time) {
        #[cfg(feature = "sim")]
        {
            self.calls = 0;
        }
        self.core.now = now;
        if matches!(input, Input::Time) {
            // The wake asked for has come, so the next one is asked anew.
            self.wake_at = None;
        }
        self.take(input);
        self.take_notices();
        while let Some((timer, timed)) = self.core.timers.fire(now) {
            self.fired(timer, timed);
            self.take_notices();
        }
    }

    pub(in crate::machinery) fn log(&mut self, decision: Decision) {
        self.effects.push(Effect::Log(decision));
    }

    // Inputs.

    fn take(&mut self, input: Input) {
        // Counted here alone, whatever becomes of it.
        if let Input::Answer(from, _) | Input::Undecoded(from) = &input {
            self.count(*from);
        }
        match input {
            Input::Answer(from, answer) => self.answered(from, answer),
            Input::Undecoded(from) => self.log(Decision::Malformed(from, None)),
            Input::PipeEnded(from) => self.end_generation(from, Unanswered::ReaderEnded),
            Input::Pressed(press, job) => self.pressed(press, job),
            Input::Deferred { stroke, pressed } => {
                let sent = self.core.keys.defer(stroke, pressed);
                self.send_keys(sent);
            }
            Input::KeysReset => self.core.keys.reset(),
            // It was never sent, so there is nothing to cancel.
            Input::RefusedHung(number) => {
                let why = Unanswered::NotResponding.into();
                self.settle(number, EndedBy::Shell, Err(why));
            }
            Input::Checked(hung, in_use) => self.checked(hung, in_use),
            Input::Worked(number, done) => self.worked(number, done),
            Input::Time => {}
            #[cfg(any(test, feature = "sim"))]
            Input::Probe(job) => self.queue(job.into()),
        }
    }

    fn pressed(&mut self, press: Press, resolved: Resolved) {
        self.core.queue.pressed(press.key);
        let reads = commands::say_all_reads(&self.core);
        self.core.keys.arrived(press.modifier, reads);
        // The shell has cut speech already; say-all stops in turn.
        if press.speech == KeySpeech::Cancels {
            self.arrive(Kind::Other, commands::Job::Cut.into(), None, None);
        }
        let held = press.held.map(|stroke| {
            let at = after(press.at, RELEASE_AFTER);
            let release = self.core.timers.at(at, Timed::Key(press.key));
            self.core.keys.hold(press.key, stroke, release);
            HeldKey::new(press.key, self.core.timers.drops())
        });
        // A key no job takes, if held, goes now.
        self.comes_to(resolved, held);
    }

    /// Queues what a press came to, its command's job owning `held`; says
    /// whether the key goes to the program, as NVDA's `executeGesture` raises
    /// `NoInputGestureAction` (`inputCore.py` 564 to 654).
    fn comes_to(&mut self, resolved: Resolved, held: Option<HeldKey>) -> KeyGoes {
        match resolved {
            Resolved::Runs(job) => {
                self.arrive(Kind::Command, job, held, None);
                KeyGoes::No
            }
            Resolved::Refused(Refused::Unbound) => {
                self.arrive(Kind::Other, commands::Job::Forget.into(), None, None);
                KeyGoes::Yes
            }
            Resolved::Refused(Refused::Passes) => KeyGoes::Yes,
            Resolved::Refused(Refused::Described) => KeyGoes::No,
        }
    }

    /// Runs `emulated`: what its gesture resolves to now is queued, or its
    /// chord pressed when no command takes it (`inputCore.py` 767 to 781).
    /// The key that ran it, if the hook held it, is consumed and never sent,
    /// as a script NVDA found consumes its gesture (`inputCore.py` 646 to
    /// 648); the chord takes its place in the line.
    pub(super) fn emulate(&mut self, emulated: &Emulated) -> Result<(), NeverSent> {
        let key = self.core.queue.key();
        // Its chord goes in the key line, as a job's own key does: after the
        // keys held ahead of it.
        if let Some(key) = key {
            let ahead = self.core.keys.ahead_of(key);
            self.send_keys(ahead);
        }
        let consumed = key.map(|key| self.core.keys.consume(key));
        if consumed == Some(KeyState::Dropped) {
            return Err(NeverSent);
        }
        let resolved = commands::resolve(&self.core, emulated.gesture());
        if self.comes_to(resolved, None) == KeyGoes::Yes {
            self.effects.push(Effect::Press(emulated.chord().clone()));
        }
        let sent = self.core.keys.ready();
        self.send_keys(sent);
        Ok(())
    }

    fn send_keys(&mut self, sent: Vec<SentTransition>) {
        if !sent.is_empty() {
            self.effects.push(Effect::SendKeys(sent));
        }
    }

    /// Sends the held key `key`, whose job ended or whose time ran out.
    fn let_go(&mut self, key: KeySeq) {
        let sent = self.core.keys.let_go(key);
        self.send_keys(sent);
    }

    /// Counts a message of `from`'s, which shows that it lives.
    fn count(&mut self, from: PeerGeneration) {
        let silent = after(self.core.now, SILENT_FOR);
        let probed = after(self.core.now, PROBED_FOR);
        let Some(up) = self.core.links.up(from) else {
            return;
        };
        up.counted.count();
        match &mut up.life {
            Life::Heard(due) => *due = self.core.timers.at(silent, Timed::Silent(from)),
            Life::Probed(ping) => {
                let due = self.core.timers.at(probed, Timed::Request(*ping));
                if let Some(out) = up.out.get_mut(ping) {
                    out.due = Some(due);
                }
            }
        }
    }

    fn answered(&mut self, from: PeerGeneration, answer: Answer) {
        let number = answer.number;
        let Some(up) = self.core.links.up(from) else {
            // Its generation was judged dead, and its pipe closed.
            self.log(Decision::Late(number));
            return;
        };
        let Some(out) = up.out.get(&number) else {
            self.log(Decision::Late(number));
            return;
        };
        let answer = answer.parse(from, out.program, &mut up.brought);
        match answer.part {
            Part::Item { item, .. } => self.item(from, number, item),
            Part::Final(outcome) => {
                self.settle(number, EndedBy::Peer(from), ending(outcome));
            }
        }
    }

    /// Judges a probed peer by how its probe ended.
    fn judge(&mut self, probed: PeerGeneration, ending: Ending) {
        let at = after(self.core.now, SILENT_FOR);
        let Some(up) = self.core.links.up(probed) else {
            // Its end is what ended the probe.
            return;
        };
        let step = ending.map(|results| results.steps.into_iter().next());
        match step {
            Ok(Some(StepOutcome::Done(Done::Ping(vitals))))
                if !vitals.stalled && vitals.abandoned < MOST_ABANDONED =>
            {
                up.life = Life::Heard(self.core.timers.at(at, Timed::Silent(probed)));
            }
            Ok(Some(StepOutcome::Done(Done::Ping(_)))) | Err(_) => self.kill(probed),
            Ok(_) => {
                self.log(Decision::Malformed(probed, Some(Malformed::Kind)));
                self.kill(probed);
            }
        }
    }

    /// Ends a listener whose watch on the desktop ended, or did not take a
    /// change of its filters, since nothing is heard without it.
    fn watch_failed(&mut self, listener: PeerGeneration, ending: &Ending) {
        if self.core.links.up(listener).is_none() {
            // Its end is what ended the request.
            return;
        }
        if ending.is_ok() {
            self.log(Decision::Malformed(listener, Some(Malformed::Kind)));
        }
        self.kill(listener);
    }

    /// Takes an item of the request `number`, by the request that carries it:
    /// each kind of item belongs to one kind of request, and any other pair
    /// is a broken message.
    fn item(&mut self, from: PeerGeneration, number: RequestNumber, item: Item) {
        let up = self.core.links.up(from);
        let carrier = up.and_then(|up| Some(Carrier::of(&up.out.get(&number)?.owner)));
        match (carrier, item) {
            // What it is asked waits for its `Ready`.
            (Some(Carrier::Serve), Item::Started { .. }) => {
                let at = after(self.core.now, HANDLING_DEADLINE);
                if let Some(Link {
                    state: State::Starting { due, .. },
                    ..
                }) = self.core.links.get(PeerGeneration(number))
                {
                    *due = Some(self.core.timers.at(at, Timed::Request(number)));
                }
            }
            (Some(Carrier::Serve), Item::Ready) => self.ready(PeerGeneration(number)),
            (Some(Carrier::Listen), Item::Mark { utterance, mark }) => {
                while let Some(job) = self.core.utterances.reached(utterance, mark) {
                    self.result(Awaited::Utterance(utterance), job);
                }
            }
            // The jobs of the marks it reached stay in the line.
            (Some(Carrier::Listen), Item::Ended { utterance }) => {
                self.core.utterances.ended(utterance);
            }
            (Some(Carrier::Desktop), Item::Process { pid, running }) => {
                let key = ProcessKey::of(pid, &running);
                let name = AppName::of(&running);
                self.programs.insert(pid, Told { key, name });
                let made = applications::Job(applications::Told::Started(key));
                self.queue(made.into());
            }
            (Some(Carrier::Desktop), Item::ProcessExited { pid }) => {
                self.programs.remove(&pid);
                let dropped = applications::Job(applications::Told::Exited(pid));
                self.queue(dropped.into());
                let gone = Role::Outpost(pid).program();
                for (_, up) in self.core.links.all_up() {
                    up.withdrawn
                        .retain(|(_, about)| Some(about.program) != gone);
                }
            }
            (Some(carrier @ (Carrier::Desktop | Carrier::Watch)), Item::Event(tell)) => {
                self.event(from, number, carrier, tell);
            }
            (_, _) => self.log(Decision::Malformed(from, Some(Malformed::Kind))),
        }
    }

    /// Queues the job of an event that the follow `number` carries.
    fn event(
        &mut self,
        from: PeerGeneration,
        number: RequestNumber,
        carrier: Carrier,
        tell: Box<Tell>,
    ) {
        if !Event::agrees(&tell) {
            self.log(Decision::Malformed(from, Some(Malformed::Kind)));
            return;
        }
        if let Payload::DesktopSwitch {
            input_desktop_open: false,
        } = tell.payload
        {
            // The keys held were not for the desktop in front.
            self.core.keys.reset();
        }
        let dropped = focus::dropped_on_arrival(&tell);
        let kind = Kind::of_event(number, &tell, dropped);
        let (job, of) = match carrier {
            Carrier::Watch => {
                let up = self.core.links.up(from);
                let owner = up.and_then(|up| Some(&up.out.get(&number)?.owner));
                let Some(Owner::Watch(each)) = owner else {
                    return;
                };
                (each(*tell), Some(Awaited::Request(number)))
            }
            Carrier::Desktop | Carrier::Serve | Carrier::Listen | Carrier::Other => {
                let Some(event) = Event::parse(*tell) else {
                    // The desktop's follow names no node.
                    self.log(Decision::Malformed(from, Some(Malformed::Kind)));
                    return;
                };
                (Some(desktop(&kind, event)), None)
            }
        };
        match job {
            Some(job) => self.arrive(kind, job, None, of),
            None => self.log(Decision::Untaken(number)),
        }
    }

    /// Queues `job`, a result of `of`.
    fn result(&mut self, of: Awaited, job: Job) {
        self.arrive(Kind::Other, job, None, Some(of));
    }

    /// Queues `job`, with its press's key and what it is a result of, and drops
    /// those it replaces.
    fn arrive(&mut self, kind: Kind, job: Job, key: Option<HeldKey>, of: Option<Awaited>) {
        let replaced = self.core.queue.replace(&kind);
        match kind {
            Kind::Event(watch, _) => {
                for _ in 0..replaced {
                    self.log(Decision::Replaced(watch));
                }
            }
            // It replaces none.
            Kind::Command | Kind::Focus | Kind::Other => {}
        }
        self.core.queue.join(kind, job, key, of);
    }

    // Timers and dropped tickets.

    fn fired(&mut self, by: TimerNumber, timed: Timed) {
        match timed {
            Timed::Job(job) => self.result(Awaited::Timer(by), job),
            Timed::Request(number) => {
                let why = Unanswered::NotResponding.into();
                self.withdraw(number, CancelReason::Withdrawn, why);
            }
            Timed::Silent(generation) => {
                let at = after(self.core.now, PROBED_FOR);
                let ping = self.post_own(
                    generation,
                    Asked::Batch(Batch::ping()),
                    Owner::Ping(generation),
                    Some(at),
                );
                if let Some(up) = self.core.links.up(generation) {
                    up.life = Life::Probed(ping);
                }
            }
            Timed::Key(key) => self.let_go(key),
            Timed::Check => self.ask_check(),
        }
    }

    pub(super) fn take_notices(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                Notice::Due(timer) => self.core.timers.cancel(timer),
                Notice::Key(key) => self.let_go(key),
                Notice::Ticket(of) => self.unwanted(of),
                Notice::Misread(number) => self.log(Decision::Defect(Defect::Misread(number))),
            }
        }
    }

    /// The ticket of `of` was dropped: what is to come is cancelled, and what
    /// has come leaves the line.
    fn unwanted(&mut self, of: Awaited) {
        match of {
            Awaited::Request(number) => {
                if let Some((out, sent_to)) = self.core.links.take(number) {
                    self.cancel(&out, number, sent_to, CancelReason::Withdrawn);
                }
            }
            Awaited::Timer(timer) => self.core.timers.cancel(timer),
            Awaited::Utterance(utterance) => self.core.utterances.unwanted(utterance),
        }
        self.core.queue.forget(of);
    }

    fn ticket(&self, of: Awaited) -> Ticket {
        Ticket::new(of, self.core.timers.drops())
    }

    // Requests.

    /// Ends the request `number` from Core's side.
    fn withdraw(&mut self, number: RequestNumber, reason: CancelReason, why: Halt) {
        self.settle(number, EndedBy::Core(reason), Err(why));
    }

    /// Ends the request `number`, if it is out, and hands its owner that
    /// ending.
    fn settle(&mut self, number: RequestNumber, by: EndedBy, ending: Ending) {
        let Some((out, sent_to)) = self.core.links.take(number) else {
            return;
        };
        let from = match by {
            EndedBy::Peer(from) => {
                // A bare "not there" can come while the call is still stuck.
                if let (Ok(_), Some(about), Some(up)) =
                    (&ending, out.about(), self.core.links.up(from))
                {
                    up.returned(number, &about);
                }
                Some(from)
            }
            EndedBy::Core(reason) => {
                self.cancel(&out, number, sent_to, reason);
                None
            }
            EndedBy::Shell => None,
        };
        self.deliver(out, number, from, ending);
    }

    /// Has the peer told, at the end of the step, that Core no longer
    /// awaits `out`.
    fn cancel(
        &mut self,
        out: &Out,
        number: RequestNumber,
        sent_to: Option<PeerGeneration>,
        reason: CancelReason,
    ) {
        if let Some(up) = sent_to.and_then(|generation| self.core.links.up(generation)) {
            // A follow may be open, and have no call: stopping it then does
            // nothing.
            if let (CancelReason::Withdrawn, Some(about)) = (reason, out.about()) {
                up.withdrawn.push((number, about));
            }
            up.cancels.push((number, reason));
        }
    }

    /// Hands a request's owner its one ending: the front entry and the driver
    /// at once, a record by a job. A watch's is logged alone.
    fn deliver(
        &mut self,
        out: Out,
        number: RequestNumber,
        from: Option<PeerGeneration>,
        ending: Ending,
    ) {
        match out.owner {
            Owner::Front(deliver) => {
                self.refused(from, deliver(ending).malformed);
                if let Some(front) = self.core.queue.front_mut()
                    && let Some(answered) = front.run.waits.answered()
                {
                    front.run.waits = answered;
                }
            }
            Owner::Call(deliver) => {
                let Delivered { outcome, malformed } = deliver(ending);
                self.refused(from, malformed);
                self.result(Awaited::Request(number), outcome);
            }
            Owner::Watch(_) => {
                let how = match ending {
                    Err(Halt::FollowEnded) => WatchEnd::Followed,
                    Err(Halt::Refused) => WatchEnd::Refused,
                    Err(Halt::Unanswered(why)) => WatchEnd::Unanswered(why),
                    Ok(_) | Err(Halt::Aborted(_)) => {
                        self.refused(from, Some(Malformed::Kind));
                        WatchEnd::Unanswered(Unanswered::Malformed)
                    }
                };
                self.log(Decision::WatchEnded(number, how));
            }
            Owner::Serve(generation) => {
                self.log(Decision::ServeEnded(generation));
                // Once it is up, its pipe's end is what ends it.
                if self.core.links.up(generation).is_none() {
                    let why = match ending {
                        Err(Halt::Unanswered(Unanswered::NotThere)) => Unanswered::NotThere,
                        _ => Unanswered::ReaderEnded,
                    };
                    self.end_generation(generation, why);
                }
            }
            Owner::Listen(speech) => self.log(Decision::ServeEnded(speech)),
            Owner::Ping(probed) => self.judge(probed, ending),
            Owner::Filters(_) if changed(&ending) => {}
            Owner::Desktop(listener) | Owner::Filters(listener) => {
                self.watch_failed(listener, &ending);
            }
        }
    }

    fn refused(&mut self, from: Option<PeerGeneration>, malformed: Option<Malformed>) {
        if let (Some(from), Some(malformed)) = (from, malformed) {
            self.log(Decision::Malformed(from, Some(malformed)));
        }
    }

    /// The run of `reader` to ask, which is started if it is a program's that
    /// is not run.
    fn run_of(&mut self, reader: Reader) -> Result<PeerGeneration, Unanswered> {
        let peer = match reader {
            Reader::None => return Err(Unanswered::NotThere),
            Reader::Run(run) => {
                let link = self.core.links.get(run);
                return link.map(|_link| run).ok_or(Unanswered::NotThere);
            }
            Reader::Program(pid) => Peer::Outpost(pid),
            #[cfg(test)]
            Reader::Listener => Peer::Listener,
        };
        self.run_peer(peer);
        self.core.links.serving(peer).ok_or(Unanswered::ReaderEnded)
    }

    /// Asks `reader` what the running job posed, whose results `owner` takes.
    /// It is awaited until `due`, or for as long as it lasts.
    fn ask<T>(
        &mut self,
        reader: Reader,
        posed: Posed<T>,
        due: Option<Time>,
        owner: fn(T) -> Owner,
    ) {
        let run = self.run_of(reader);
        let asked = run.and_then(|to| Ok((to, links::batch(posed.asked, &posed.names, to)?)));
        let run = run.ok();
        let named = posed.names.iter().flatten();
        let mut own = named.filter(|object| Some(object.of()) == run);
        let window = own.clone().find_map(|object| object.window());
        let link = run.and_then(|run| self.core.links.get(run));
        let role = link.and_then(|link| link.kind.peer().role());
        let program = role.and_then(Role::program);
        let program = program.or_else(|| own.next()?.program());
        let mut out = Out {
            owner: owner(posed.deliver),
            _names: posed.names,
            program,
            window: posed.window.or(window),
            sent: self.core.now,
            due: None,
        };
        match asked {
            Ok((generation, batch)) => {
                let timer = |at| self.core.timers.at(at, Timed::Request(posed.number));
                out.due = due.map(timer);
                let unsent = Unsent {
                    number: posed.number,
                    bound: due.map_or(Bound::Open, Bound::At),
                    ask: Asked::Batch(batch),
                    out,
                };
                self.post(generation, unsent);
            }
            Err(why) => {
                if why == Unanswered::Malformed {
                    self.log(Decision::Defect(Defect::Plan(posed.number)));
                }
                self.deliver(out, posed.number, None, Err(why.into()));
            }
        }
    }

    /// Asks for the driver itself.
    fn post_own(
        &mut self,
        generation: PeerGeneration,
        ask: Asked,
        owner: Owner,
        at: Option<Time>,
    ) -> RequestNumber {
        let number = match owner {
            // A served process's generation is its request's number.
            Owner::Serve(served) => served.0,
            _ => self.core.mint(),
        };
        let due = at.map(|at| self.core.timers.at(at, Timed::Request(number)));
        let unsent = Unsent {
            number,
            bound: at.map_or(Bound::Open, Bound::At),
            ask,
            out: Out {
                owner,
                _names: Names::new(),
                program: None,
                window: None,
                sent: self.core.now,
                due,
            },
        };
        self.post(generation, unsent);
        number
    }

    /// Sends a request, or keeps it until its peer is ready.
    fn post(&mut self, generation: PeerGeneration, unsent: Unsent) {
        if let Some(Link {
            state: State::Starting { waiting, .. },
            ..
        }) = self.core.links.get(generation)
        {
            waiting.push(unsent);
            return;
        }
        let Unsent {
            number,
            bound: due,
            ask,
            mut out,
        } = unsent;
        out.sent = self.core.now;
        let window = out.judged_by();
        let held = match window {
            // The shell may refuse to send it, so it tells the peer nothing
            // for certain.
            Some(_) => self.held(generation),
            None => self.tell_held(generation),
        };
        let Some(up) = self.core.links.up(generation) else {
            let ended = Unanswered::ReaderEnded.into();
            self.deliver(out, number, None, Err(ended));
            return;
        };
        up.out.insert(number, out);
        let ask = Ask {
            number,
            due,
            held,
            ask,
        };
        let window = window.map(|window| window.handle);
        self.effects
            .push(Effect::Send(generation, ToPeer::Ask(ask), window));
    }

    /// What Core holds of `generation`'s as a message is sent it.
    fn held(&mut self, generation: PeerGeneration) -> HeldView {
        let Some(up) = self.core.links.up(generation) else {
            return HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            };
        };
        up.brought.retain(|object| object.strong_count() > 0);
        let ids = up.held();
        let handled = up.counted.through();
        let many = !u32::try_from(ids.len()).is_ok_and(|held| held <= MOST_HELD);
        if many && !std::mem::replace(&mut up.crowded, true) {
            self.log(Decision::ManyHeld(generation, ids.len()));
        }
        HeldView { handled, ids }
    }

    /// The same, in a message sure to be sent.
    fn tell_held(&mut self, generation: PeerGeneration) -> HeldView {
        let held = self.held(generation);
        if let Some(up) = self.core.links.up(generation) {
            up.told = held.handled;
        }
        held
    }

    // Peers.

    fn generation(&mut self, generation: PeerGeneration) -> Generation {
        let at = after(self.core.now, SILENT_FOR);
        Generation {
            out: BTreeMap::new(),
            counted: Counted::default(),
            told: Handled::NoneYet,
            withdrawn: Vec::new(),
            cancels: Vec::new(),
            brought: Vec::new(),
            crowded: false,
            life: Life::Heard(self.core.timers.at(at, Timed::Silent(generation))),
        }
    }

    /// Runs `peer`, unless Core wants it run already.
    pub(super) fn run_peer(&mut self, peer: Peer) {
        if !self.core.peers.wants(peer) {
            self.run_anew(peer);
        }
    }

    /// Runs `peer` anew.
    pub(super) fn run_anew(&mut self, peer: Peer) {
        let generation = PeerGeneration(self.core.mint());
        self.core.peers.served(peer, self.core.now);
        self.serve(peer, generation);
    }

    fn serve(&mut self, peer: Peer, generation: PeerGeneration) {
        let (Some(role), Some(supervisor)) =
            (peer.role(), self.core.links.serving(Peer::Supervisor))
        else {
            return;
        };
        let state = State::Starting {
            waiting: Vec::new(),
            due: None,
        };
        let kind = links::Kind::of(peer);
        self.core.links.open(generation, Link { kind, state });
        self.post_own(
            supervisor,
            Asked::Serve(role),
            Owner::Serve(generation),
            None,
        );
    }

    /// Ends what a `Serve` runs: its pipe's end then ends its generation,
    /// unless it was never up.
    pub(super) fn unserve(&mut self, generation: PeerGeneration) {
        let why = Unanswered::ReaderEnded.into();
        self.withdraw(generation.0, CancelReason::Withdrawn, why);
    }

    /// The served process takes requests: it is sent what waited for it.
    fn ready(&mut self, generation: PeerGeneration) {
        let Some(Link {
            state: State::Starting { waiting, .. },
            ..
        }) = self.core.links.get(generation)
        else {
            return;
        };
        let waiting = std::mem::take(waiting);
        let up = State::Up(self.generation(generation));
        if let Some(link) = self.core.links.get(generation) {
            link.state = up;
        }
        for unsent in waiting {
            self.post(generation, unsent);
        }
    }

    /// Ends a peer judged dead.
    fn kill(&mut self, generation: PeerGeneration) {
        self.effects.push(Effect::ClosePipe(generation));
        self.end_generation(generation, Unanswered::ReaderEnded);
        self.unserve(generation);
    }

    /// A peer's generation ended: each request out to it is answered `why`. A
    /// job that names one of its objects runs, and what it asks is not sent.
    fn end_generation(&mut self, generation: PeerGeneration, why: Unanswered) {
        let Some(Link { kind, state }) = self.core.links.close(generation) else {
            return;
        };
        let peer = kind.peer();
        self.log(Decision::Ended(peer, generation));
        let out: Vec<(RequestNumber, Out)> = match state {
            State::Up(up) => up.out.into_iter().collect(),
            State::Starting { waiting, .. } => {
                let unsent = waiting.into_iter();
                unsent.map(|unsent| (unsent.number, unsent.out)).collect()
            }
        };
        for (number, out) in out {
            self.deliver(out, number, None, Err(why.into()));
        }
        let became = match (peer, why) {
            (Peer::Outpost(program), Unanswered::NotThere) => Became::Gone(program),
            _ => Became::Ended(peer, generation),
        };
        self.queue(peers::Job(became).into());
    }

    // What jobs do at once.

    /// Speaks for the running job, after telling the speech process the
    /// stack it is spoken under.
    pub(super) fn say(&mut self, speech: Speech) -> UtteranceId {
        self.tell_stack();
        let utterance = self.core.utterances.mint();
        let front = self.core.queue.front();
        let fence = front.map_or(KeySeq::NONE_YET, |front| front.fence);
        self.effects.push(Effect::Say(utterance, fence, speech));
        utterance
    }

    /// The same, and awaits the speech's marks.
    pub(super) fn say_marked(&mut self, speech: Marked) -> Ticket {
        let (speech, marks) = speech.apart();
        let utterance = self.say(speech);
        self.core.utterances.expect(utterance, marks);
        self.ticket(Awaited::Utterance(utterance))
    }

    /// Speaks the announcement of the focus `focus`, keeping which control
    /// it is about while `focus` names the commit held, so that a later
    /// commit culls it; otherwise it is plain speech, as NVDA never cancels
    /// speech about an object that never had the focus.
    pub(super) fn say_about(&mut self, focus: &FocusHandle, speech: Speech) {
        let utterance = self.say(speech);
        if let Some(subject) = self.core.focus.subject(focus) {
            self.core.utterances.about(utterance, subject);
        }
    }

    /// Cuts all speech, and stops say-all, as NVDA's `cancelSpeech` stops
    /// it (`speech/speech.py` 217 to 222).
    pub(in crate::machinery) fn cut(&mut self) {
        self.effects.push(Effect::Cut);
        self.core.features.say_all.stop();
    }

    /// Culls the focus utterances `expired`.
    pub(in crate::machinery) fn cull(&mut self, expired: Vec<UtteranceId>) {
        self.effects.push(Effect::Cull(expired));
    }

    pub(super) fn queue(&mut self, job: Job) {
        self.arrive(Kind::Other, job, None, None);
    }

    /// Queues `job` once `delay` has passed.
    pub(super) fn due_in(&mut self, delay: Duration, job: Job) -> Ticket {
        let at = after(self.core.now, delay);
        let timer = self.core.timers.add(at, Timed::Job(job));
        self.ticket(Awaited::Timer(timer))
    }

    /// Sends the running job's key, if the hook holds it, then `chord`.
    pub(super) fn press(&mut self, chord: Chord) -> Result<(), NeverSent> {
        self.send_key()?;
        self.effects.push(Effect::Press(chord));
        Ok(())
    }

    /// Sends the running job's key.
    pub(super) fn send_key(&mut self) -> Result<(), NeverSent> {
        match self.pass_key() {
            Some(KeyState::Dropped) => Err(NeverSent),
            Some(KeyState::Held | KeyState::Sent) | None => Ok(()),
        }
    }

    /// Sends the running job's key if the hook still holds it. What had become
    /// of it, `None` if the hook never held it.
    fn pass_key(&mut self) -> Option<KeyState> {
        let key = self.core.queue.key()?;
        let state = self.core.keys.state(key);
        let sent = self.core.keys.pass(key);
        self.send_keys(sent);
        Some(state)
    }

    /// Asks `asked` about `about`, whose outcome becomes the job `then` gives.
    pub(super) fn call<A: 'static, F: From<Unanswered> + 'static>(
        &mut self,
        about: Thing,
        asked: Prepared<A, F>,
        then: impl FnOnce(Result<A, F>) -> Job + Send + 'static,
    ) -> Ticket {
        let number = self.core.mint();
        let drops = self.core.timers.drops();
        let asked = asked.with_verdicts(|| self.core.walk_verdicts(about.window.as_ref()));
        let posed = Posed::new(asked, about.window, number, drops, |_by| None, then);
        let due = after(self.core.now, HANDLING_DEADLINE);
        self.ask(about.reader, posed, Some(due), Owner::Call);
        self.ticket(Awaited::Request(number))
    }

    /// Watches `node` for the events of `group`, each of which becomes the job
    /// `each` gives.
    pub(super) fn watch(&mut self, node: &IdRef<Node>, group: FollowGroup, each: Each) -> Ticket {
        let number = self.core.mint();
        let about = Thing::from(node);
        let posed = Posed::watch(Batch::watching(node, group), about.window, number, each);
        self.ask(about.reader, posed, None, Owner::Watch);
        self.ticket(Awaited::Request(number))
    }

    /// Tells the listener what to tell Core of, if that changed: opens its
    /// watch on the desktop if it is new. The change behind the opening is
    /// answered once its events are registered.
    fn tell_filters(&mut self) {
        let mut filters = self.core.features.filters();
        // The driver drops the held keys at one.
        filters.kinds.insert(EventKind::DesktopSwitch);
        // The focus job is Core's own.
        filters.kinds.insert(EventKind::UiaFocus);
        filters.kinds.insert(EventKind::MsaaFocus);
        let Some(listener) = self.core.links.serving(Peer::Listener) else {
            return;
        };
        let Some(links::Kind::Listener { filters: told }) = self.core.links.told(listener) else {
            return;
        };
        if told.as_ref() == Some(&filters) {
            return;
        }
        if told.replace(filters.clone()).is_none() {
            let known = self.programs.values().map(|told| told.key).collect();
            let opening = Asked::Batch(Batch::desktop(filters.clone(), known));
            self.post_own(listener, opening, Owner::Desktop(listener), None);
        }
        let at = after(self.core.now, HANDLING_DEADLINE);
        let change = Asked::Batch(Batch::filters(filters));
        self.post_own(listener, change, Owner::Filters(listener), Some(at));
    }

    /// Ends the step: sends what is owed the peers, and says when to wake.
    fn write(&mut self) {
        self.tell_filters();
        for (generation, cancelled) in self.core.links.take_cancels() {
            let held = self.tell_held(generation);
            let cancel = ToPeer::Cancel(Cancel { cancelled, held });
            self.effects.push(Effect::Send(generation, cancel, None));
        }
        for generation in self.core.links.unacknowledged(WINDOW) {
            let held = self.tell_held(generation);
            self.effects
                .push(Effect::Send(generation, ToPeer::Ack(held), None));
        }
        self.plan_check();
        self.take_notices();
        let wake_at = self.core.timers.next();
        if wake_at != self.wake_at {
            self.wake_at = wake_at;
            self.effects.push(Effect::WakeAt(wake_at));
        }
    }
}

/// What ended a request.
#[derive(Clone, Copy)]
enum EndedBy {
    /// Its peer answered it.
    Peer(PeerGeneration),
    /// The shell did not send it.
    Shell,
    /// Core no longer awaits it, for this reason, which its peer is told.
    Core(CancelReason),
}

/// Whether a change of filters ended as it should.
fn changed(ending: &Ending) -> bool {
    let right = |results: &Results| {
        matches!(
            results.steps.as_slice(),
            [StepOutcome::Done(Done::Follow(()))]
        )
    };
    ending.as_ref().is_ok_and(right)
}

/// How a request ended, by its outcome.
fn ending(outcome: Outcome) -> Ending {
    Err(match outcome {
        Outcome::Result(results) => return Ok(results),
        Outcome::Refused(_) => Halt::Refused,
        Outcome::NotThere => Unanswered::NotThere.into(),
        Outcome::NotResponding => Unanswered::NotResponding.into(),
        Outcome::Ended(EndReason::PeerEnded | EndReason::ProcessExited) => {
            Unanswered::ReaderEnded.into()
        }
        Outcome::Ended(EndReason::FollowEnded) => Halt::FollowEnded,
        Outcome::Ended(EndReason::Aborted(by)) => Halt::Aborted(by),
    })
}

/// The job of an event of the desktop's follow: Core's own focus job for a
/// UI Automation focus, its list's for any other.
fn desktop(kind: &Kind, event: Event) -> Job {
    match kind {
        Kind::Focus => focus::Job::new(event).into(),
        Kind::Command | Kind::Event(..) | Kind::Other => {
            lists::Job::new(event.map(On::Element)).into()
        }
    }
}

/// Whether a pressed or emulated key goes to the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyGoes {
    /// It does.
    Yes,
    /// It does not: a command took it, or input help described it.
    No,
}
