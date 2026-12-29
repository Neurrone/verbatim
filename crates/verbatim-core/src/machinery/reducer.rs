//! The reducer: Core's one step, which takes an input at once, on the
//! reducer's own records, and then runs the queue's jobs until each waits
//! (ADR 0007, "The rewrite", "How a feature's control flow is written").

mod arrivals;
mod calls;
mod check;
mod decisions;
mod inputs;
mod launches;
mod presses;
mod quiet;
mod reports;
mod requests;
pub(super) mod runner;
mod verdicts;

use std::cell::{Ref, RefCell};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_model::stroke::SentTransition;
use verbatim_model::{Earcon, HookForeground, Pid, SegmentContent, TraceId};
use verbatim_protocol::cause::{Began, Cause};
use verbatim_protocol::peer::Backwards;
use verbatim_protocol::peer::{
    NonEmpty, PeerGeneration, ProcessKey, ProcessRun, ServedBy, Time, Unanswered,
};
use verbatim_protocol::speech::SpeechAsk;

#[cfg(any(test, feature = "sim"))]
use super::kinds::Kind;
use super::links::{Integrity, Peer};
#[cfg(any(test, feature = "sim"))]
use super::pump::Urgency;
use super::queue::Jobs;
#[cfg(any(test, feature = "sim"))]
use super::queue::{Arrival, Awaiting};
use super::rules::reload::Reload;
use super::rules::{self, BuiltInModules};
use super::settings::dialog;
use super::settings::speech::SpeechSettings;
use super::tickets::{Notice, Timers, Wake, after};
use super::{applications, message};
use crate::core::{Core, NotSend, SPEECH_REQUEST};

pub(crate) use self::verdicts::Verdicts;

pub use self::check::InUse;

#[cfg(test)]
pub(crate) use verbatim_protocol::peer::end::{SHUTDOWN_LIMIT, TERMINATED_BOUND};

pub use decisions::{
    Decision, Defect, Dropped, NoDialogText, NoObject, NotKept, PlanFault, Refusal, Severity,
    WatchEnd,
};
pub use inputs::{Effect, Input, Saying, Sounded, Unopened};
use launches::EndedBy;
pub use quiet::{Busy, NotQuiet, Quiet, Restored};
pub use reports::Dump;

/// How long a peer may be silent before it is probed.
pub(crate) const SILENT_FOR: Duration = Duration::from_secs(3);

/// How long a probed peer may stay silent before it is judged dead.
pub(crate) const PROBED_FOR: Duration = Duration::from_secs(6);

/// How often the check is made, and how long a wait lasts before it is ended
/// or frees its reader.
pub(crate) const CHECK: Duration = Duration::from_millis(500);

/// Core's records after its end took its unsent keys
/// ([`Reducer::into_unsent_keys`]): held, never stepped, until the process
/// ends.
#[derive(Debug)]
pub struct Spent {
    _records: Reducer,
}

/// What a step comes to: its effects, in order, and Core's exit when it asks
/// it, which its shell carries out only once every effect was applied.
#[derive(Debug)]
#[must_use = "a step's effects are applied, then its exit carried out"]
pub struct Stepped {
    effects: Vec<Effect>,
    end: Option<Exit>,
}

impl Stepped {
    /// Its effects, and Core's exit.
    #[must_use]
    pub fn into_parts(self) -> (Vec<Effect>, Option<Exit>) {
        (self.effects, self.end)
    }

    /// Its effects, for a test of a step whose exit it does not ask about.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn into_effects(self) -> Vec<Effect> {
        self.effects
    }
}

/// Core's exit, as the exit rule asked it: no effect, so none of its step comes
/// after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Core quits, and plays its exit sound.
    Quit(Sounded),
    /// Core quits, and plays none, as the user has it. Its end is on this trace.
    QuitUnsounded(TraceId),
    /// Another Core takes its place, so it plays none. Its end is on this
    /// trace.
    Replaced(TraceId),
}

impl Exit {
    /// The trace of its farewell.
    #[must_use]
    pub const fn trace(self) -> TraceId {
        match self {
            Self::Quit(Sounded { trace, .. })
            | Self::QuitUnsounded(trace)
            | Self::Replaced(trace) => trace,
        }
    }

    /// One a test asks.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn asked(leaving: Leaving, trace: TraceId) -> Self {
        match leaving {
            Leaving::Quit => Self::Quit(Sounded::fixture(Earcon::Exit, trace)),
            Leaving::Replaced => Self::Replaced(trace),
        }
    }
}

/// No live read misses.
impl From<std::convert::Infallible> for Exit {
    fn from(never: std::convert::Infallible) -> Self {
        match never {}
    }
}

/// What Core's reducer starts from, given once by the shell that starts it.
#[derive(Debug)]
pub struct ReducerStart {
    /// The settings file, as it was read.
    pub settings: verbatim_settings::Settings,
    /// Core's own process, whose program's outpost Core opens and records as
    /// any other.
    pub own: ProcessRun,
    /// Core's own integrity level, as its shell read it.
    pub own_integrity: Integrity,
    /// The build of the Windows Core runs on, none when it could not be read.
    pub windows: Option<u32>,
    /// Which Core its guardian ran this one as, from which its traces take
    /// their ids.
    pub generation: NonZeroU32,
    /// The message that announces the recording at its level, owed to the
    /// first focus Core commits: none when nothing is recorded.
    pub announcement: Option<verbatim_model::Message>,
    /// The built-in modules, those that loaded being the first generation of
    /// rules, and the others said after the recording's message.
    pub modules: BuiltInModules,
    /// What the user is told of in a box once speech can say it: a settings file
    /// that failed to load, whose place the defaults in `settings` take.
    pub notice: Option<verbatim_settings::dialog::Notice>,
}

#[cfg(any(test, feature = "sim"))]
impl ReducerStart {
    /// The start of a test that needs only some reducer: the default
    /// settings, a process of its own, which is not `fixtures::RUN`, the level
    /// most programs run at, and nothing recorded. A test sets by struct
    /// update the fields that matter to it, and no other.
    #[must_use]
    pub fn of_test() -> Self {
        Self {
            settings: verbatim_settings::Settings::default(),
            own: ProcessRun {
                pid: Pid::of::<7>(),
                created: 1,
            },
            own_integrity: Integrity::Level(0x2000),
            windows: None,
            generation: NonZeroU32::MIN,
            announcement: None,
            modules: BuiltInModules::none(),
            notice: None,
        }
    }
}

/// Core's reducer.
pub struct Reducer {
    /// What it and its running job take turns to use.
    shared: Rc<RefCell<Shared>>,
}

/// What the reducer and its running job take turns to use: Core's records,
/// one root, and what runs on them, which no record holds: the queue's jobs,
/// the notices of dropped tokens, and the effects of the step.
pub(super) struct Shared {
    pub(super) core: Core,
    /// The queue's jobs: those waiting, the one at the front and those
    /// paused under it.
    pub(super) jobs: Jobs,
    notices: Receiver<Notice>,
    pub(super) effects: Vec<Effect>,
    /// Core's exit, once the step asks it.
    end: Option<Exit>,
    /// How many calls jobs have made in this step.
    #[cfg(feature = "sim")]
    calls: u32,
}

/// The reducer's own facts of Core's life, one record of Core's root.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ReducerFacts {
    /// Core's own integrity level, read by its shell once at its start: no
    /// key is held for a window whose program's level is higher.
    pub(super) own_integrity: Integrity,
    /// The build of the Windows it runs on, which rules of extensions test:
    /// none when its shell could not read it.
    windows: Option<u32>,
    /// The next check of what waits.
    pub(super) check: check::Next,
    /// Whether Core has said it is ready, and the facts of its readiness
    /// that only an input gives.
    pub(super) readiness: Readiness,
    /// The reload of the rules under way.
    pub(super) reload: Reload,
    /// The synthesizer that runs, which Core's readiness waits for, with its
    /// settings.
    pub(super) speech_settings: SpeechSettings,
    /// Whether Core quits.
    pub(super) lifetime: Lifetime,
    /// What Core says of its start, in order: the recording's message of its
    /// level, the built-in modules that failed to load, then a synthesizer
    /// that could not be started. Owed until the
    /// first focus Core commits, which says each after its cancel and before
    /// its own speech, so nothing cuts it; Core's startup always commits a
    /// focus before it says it is ready.
    pub(super) owed: Vec<SegmentContent>,
    _not_send: NotSend,
}

impl ReducerFacts {
    /// Core's at its start, with what it is to say of it, each other argument
    /// the field of [`ReducerStart`] of its name.
    pub(crate) fn new(
        own_integrity: Integrity,
        windows: Option<u32>,
        owed: Vec<SegmentContent>,
        notice: Option<verbatim_settings::dialog::Notice>,
    ) -> Self {
        Self {
            own_integrity,
            windows,
            check: check::Next::None,
            readiness: Readiness::Waiting {
                hooked: false,
                registered: false,
            },
            reload: Reload::Idle,
            speech_settings: SpeechSettings::Starting {
                request: SPEECH_REQUEST,
                notice,
                open: None,
            },
            lifetime: Lifetime::Running,
            owed,
            _not_send: NotSend::default(),
        }
    }

    /// Takes what is owed to the first focus, for a test.
    #[cfg(test)]
    pub(crate) fn take_owed(&mut self) -> Vec<SegmentContent> {
        std::mem::take(&mut self.owed)
    }

    /// Whether nothing of its start is still owed, for a test.
    #[cfg(test)]
    pub(crate) const fn owes_nothing(&self) -> bool {
        self.owed.is_empty()
    }
}

/// How many outposts with no program Core keeps ready
/// (`books/dev/src/explanation/design/focus-in-core.md`, "Spare outposts").
const POOL: usize = 2;

/// Whether Core has said it is ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Readiness {
    /// Not yet: whether its keyboard hook is installed, and whether a
    /// listener has answered the `Barrier` that follows its desktop
    /// registration. Its other facts are read from Core's records as it is
    /// checked.
    Waiting { hooked: bool, registered: bool },
    /// Every fact but the committed focus has held, so the startup focus job
    /// was queued, once. Its other facts are read from Core's records as it
    /// is checked.
    Focusing,
    /// It has.
    Said,
}

impl Shared {
    /// Whether the startup will still read the focus: its job is not queued
    /// yet, and no focus has joined, which would leave that job nothing to read.
    /// Until then a read of the focus after a change of the listener, or of its
    /// rules, is left to it.
    pub(super) fn startup_will_read_focus(&self) -> bool {
        matches!(self.core.reducer.readiness, Readiness::Waiting { .. })
            && !self.core.focus_joined()
    }
}

/// How Core leaves when it quits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Leaving {
    /// Asked to quit: by the menu's Exit, the control plane or the guardian.
    Quit,
    /// A new Verbatim replaces this one, which stops at once and plays
    /// nothing (`docs/parity/system.md`, "Replacing a running instance").
    Replaced,
}

/// Whether Core is quitting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Lifetime {
    #[default]
    Running,
    /// Every child's pipe is closed; Core exits at the end of the step, in
    /// this way.
    Quitting(Leaving),
    /// Core has said to exit, once.
    Exiting,
}

impl Shared {
    /// Quits, once: every child's pipe is closed, and Core exits at the
    /// end of the step, stepping none of its children's exits: its shell
    /// waits for them within its exit's bound, to record them, and its
    /// guardian waits out the rest (ADR 0010, "The guardian"); a
    /// child still launching ends as its pipe to Core closes with Core's
    /// process.
    fn quit(&mut self, leaving: Leaving) {
        if self.core.reducer.lifetime != Lifetime::Running {
            return;
        }
        self.core.reducer.lifetime = Lifetime::Quitting(leaving);
        // Its reply's drop answers it, as abandoned.
        self.core.reducer.reload = Reload::Idle;
        for generation in self.core.links.generations() {
            if !self.core.links.launching(generation) {
                self.close(generation, Unanswered::ReaderEnded);
            }
        }
    }

    /// Whether Core is quitting, so runs no child.
    pub(super) fn quitting(&self) -> bool {
        self.core.reducer.lifetime != Lifetime::Running
    }

    /// The exit rule, at the end of every step: once Core quits, the keys
    /// whose last unsent transition is a release are released where Windows
    /// still has them down, then, unless Core is replaced,
    /// speech is cut, and Core exits, once, with its farewell, as NVDA
    /// cancels speech and then plays its exit sound (`core.py` 1138 to
    /// 1145).
    fn exit_rule(&mut self) {
        let Lifetime::Quitting(leaving) = self.core.reducer.lifetime else {
            return;
        };
        self.core.reducer.lifetime = Lifetime::Exiting;
        let released = self.core.keys.exit();
        if !released.is_empty() {
            self.effects.push(Effect::ReleaseAtExit(released));
        }
        if leaving == Leaving::Quit {
            self.effects.push(Effect::Speech(SpeechAsk::StopAllSpeech));
        }
        // The farewell begins a trace of its own.
        let trace = self.own_cause().trace();
        self.end = Some(match leaving {
            Leaving::Quit => match self.start_or_exit(Earcon::Exit, trace) {
                Some(sounded) => Exit::Quit(sounded),
                None => Exit::QuitUnsounded(trace),
            },
            Leaving::Replaced => Exit::Replaced(trace),
        });
    }

    /// The start or the exit sound on `trace`, where the user has them played.
    fn start_or_exit(&self, earcon: Earcon, trace: TraceId) -> Option<Sounded> {
        let general = self.core.settings.file().general;
        let plays = general.play_start_and_exit_sounds;
        plays.then(|| self.sounded(earcon, trace))
    }

    /// `earcon` on `trace`, heard as the settings are now.
    fn sounded(&self, earcon: Earcon, trace: TraceId) -> Sounded {
        Sounded {
            earcon,
            trace,
            rendering: self.core.rendering(),
        }
    }
}

impl Shared {
    /// Has Core's shell watch `runs` for their exits, which it tells as
    /// [`Input::ProgramExited`].
    pub(super) fn watch_runs(&mut self, runs: NonEmpty<ProcessRun>) {
        self.effects.push(Effect::Watch(runs));
    }
}

impl std::fmt::Debug for Reducer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.dump().fmt(formatter)
    }
}

impl Reducer {
    /// Core as it starts, at `now`, from `start`: it asks for its synthesizer,
    /// plays the start sound, unless the user has it off, before anything else it
    /// plays or says, launches
    /// the listener, and opens its own program's outpost, which is recorded as
    /// any other.
    #[must_use]
    pub fn new(now: Time, start: ReducerStart) -> Self {
        let (notice, notices) = channel();
        let timers = Timers::new(notice);
        let own = start.own;
        let core = Core::new(now, timers, start);
        let mut shared = Shared {
            core,
            jobs: Jobs::default(),
            notices,
            effects: Vec::new(),
            end: None,
            #[cfg(feature = "sim")]
            calls: 0,
        };
        shared.effects.push(Effect::Speech(SpeechAsk::ApplySpeech {
            request: SPEECH_REQUEST,
            asked: shared.core.settings.speech_wanted(&[], &[]),
        }));
        let started = shared.own_cause().trace();
        let start = shared.start_or_exit(Earcon::Start, started);
        shared.effects.extend(start.map(Effect::Play));
        shared.core.peers.served(Peer::UnassignedOutpost, now);
        shared.run_peer(Peer::Listener);
        let recorded = applications::Job(applications::Told::Started(ProcessKey::Run(own)));
        shared.queue(recorded.into());
        shared.run_peer(Peer::Outpost(own));
        Self {
            shared: Rc::new(RefCell::new(shared)),
        }
    }

    /// The build of the Windows it runs on, none when it could not be read.
    #[must_use]
    pub fn windows(&self) -> Option<u32> {
        self.core().reducer.windows
    }

    /// The generation that serves `peer`, whose pipe carries its messages.
    #[must_use]
    pub fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        self.core().links.serving(peer)
    }

    /// The process of `peer`'s child, from its launch until it ends.
    #[must_use]
    pub fn child_pid(&self, peer: Peer) -> Option<Pid> {
        self.core().links.pid(peer)
    }

    /// The integrity level of the program `run`, as Core's shell read it as
    /// it last opened the program for its outpost, kept while that outpost
    /// ends and runs again; `None` until its outpost is first opened, and
    /// once the program is gone.
    #[must_use]
    pub fn integrity(&self, run: ProcessRun) -> Option<Integrity> {
        self.core().peers.level(run)
    }

    /// The keyboard hook's view of the window in front, derived from Core's
    /// records as they are now, which Core's shell publishes after every
    /// step: `None` until the first
    /// foreground steps wrote the foreground object. Its window is that
    /// object's top-level window; keys are held there only while the
    /// program serving it opened at a level no higher than Core's own;
    /// its focus text is the committed focus's, while its node is watched
    /// ([`crate::features::focus_text`]); its count is the switches away
    /// Core handled. NVDA reads its focus at the key instead
    /// (`keyboardHandler.py` 311 to 315, `inputCore.py` 564 to 569).
    #[must_use]
    pub fn hook_view(&self) -> Option<HookForeground> {
        let core = self.core();
        let own = core.reducer.own_integrity;
        let (window, served) = core.foreground.in_front()?;
        let holds_keys = match served {
            ServedBy::Process(ProcessKey::Run(run)) => matches!(
                (self.integrity(run), own),
                (Some(Integrity::Level(level)), Integrity::Level(own)) if level <= own
            ),
            ServedBy::Process(ProcessKey::Unopenable(_))
            | ServedBy::Unreadable
            | ServedBy::Plain => false,
        };
        Some(HookForeground {
            window,
            holds_keys,
            focus_text: crate::features::focus_text(&core),
            // A console's own thread comes with the terminals' re-add.
            keyboard_thread: None,
            desktop_switches: core.keys.switches_away(),
        })
    }

    /// Whether the child of `generation` is an outpost with no program.
    #[cfg(test)]
    pub(crate) fn pooled(&self, generation: PeerGeneration) -> bool {
        self.core().links.pooled(generation)
    }

    /// Core knows the program `program`, whose exit is watched.
    #[cfg(test)]
    pub(crate) fn knows(&self, program: &verbatim_protocol::peer::Program) {
        let core = &mut self.shared.borrow_mut().core;
        core.applications.knows(program.key);
        core.names.learn(program);
    }

    /// How many outposts with no program Core holds, in any state, and how
    /// many of them are up.
    #[must_use]
    pub fn pool(&self) -> (usize, usize) {
        self.core().links.pool()
    }

    /// How many of Core's children are starting or ending, which the
    /// harness's idle report counts.
    #[must_use]
    pub fn unsettled(&self) -> usize {
        self.core().links.unsettled()
    }

    /// Whether a focus waits: one queued, or the focus job paused while the
    /// committed focus's waiting changes run, as NVDA's queue holds the focus
    /// behind them.
    #[cfg(test)]
    pub(crate) fn focus_waits(&self) -> bool {
        self.shared.borrow().jobs.focus_waits()
    }

    /// Core's records, let go of before the next step.
    #[must_use]
    pub fn core(&self) -> Ref<'_, Core> {
        Ref::map(self.shared.borrow(), |shared| &shared.core)
    }

    /// Changes Core's records with no entry of the queue, as an input handled
    /// ahead of the queue does.
    #[cfg(test)]
    pub(crate) fn change_ahead(&self, change: impl FnOnce(&mut Core)) {
        change(&mut self.shared.borrow_mut().core);
    }

    /// When the earliest timer is due, and whether it ends a job's sleep.
    #[must_use]
    pub fn next_due(&self) -> Option<Wake> {
        self.core().timers.next()
    }

    /// Core's end (ADR 0010, "The guardian"): its unsent keys,
    /// every held stroke and deferred transition in order, then the release
    /// of each key a deferred press among them leaves down, none when a panic
    /// inside a change of them tore them; and its records, held so that no
    /// live child's open pipe is dropped before the process ends. It takes
    /// the reducer, so no step can follow, and no second send.
    #[must_use]
    pub fn into_unsent_keys(self) -> (Vec<SentTransition>, Spent) {
        let keys = self.shared.borrow_mut().core.keys.take_at_end();
        (keys, Spent { _records: self })
    }

    /// Takes `input` at `now`, and runs what it lets run.
    pub fn step(&mut self, input: Input, now: Time) -> Stepped {
        self.shared.borrow_mut().begin(input, now);
        self.run();
        let mut shared = self.shared.borrow_mut();
        shared.write();
        Stepped {
            effects: std::mem::take(&mut shared.effects),
            end: shared.end.take(),
        }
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
        self.take(input);
        self.take_notices();
        while let Some((timer, timed)) = self.core.timers.fire(now) {
            self.fired(timer, timed);
            self.take_notices();
        }
        self.queue_initial_focus();
    }

    /// Logs a decision about a peer, or about a request whose record is
    /// gone, which no trace is known for. A job has a trace, so it cannot
    /// call this.
    pub(in crate::machinery) fn log_own(&mut self, decision: Decision) {
        self.effects.push(Effect::Log(None, decision));
    }

    /// Logs a decision on the trace `trace`.
    pub(in crate::machinery) fn log_of(&mut self, trace: TraceId, decision: Decision) {
        self.effects.push(Effect::Log(Some(trace), decision));
    }

    /// Begins a trace at this step, as `began` says.
    pub(in crate::machinery) fn begin_trace(&mut self, began: Began) -> Cause {
        self.core.queue.begin_trace(began, self.core.now)
    }

    /// Begins a trace of Core's at this step for what the trace `asked`
    /// asked for, and logs that the two are one chain.
    fn cause_joined(&mut self, began: Began, asked: TraceId) -> Cause {
        let cause = self.begin_trace(began);
        self.log_of(cause.trace(), Decision::Joined(vec![asked]));
        cause
    }

    /// The cause of a tell whose reader began the trace `trace`, taken at
    /// this step.
    const fn told_cause(&self, trace: TraceId, began: Began) -> Cause {
        Cause::new(trace, began, self.core.now)
    }

    /// A cause of Core's own, made at this step.
    pub(super) fn own_cause(&mut self) -> Cause {
        self.begin_trace(Began::Core(self.core.now))
    }

    /// Logs the stamps out of order that spoiled the figures of trace
    /// `trace`'s job, if they did.
    pub(in crate::machinery) fn spoiled(&mut self, trace: TraceId, counted: Result<(), Backwards>) {
        if let Err(backwards) = counted {
            self.log_of(trace, Decision::Defect(Defect::Backwards(backwards)));
        }
    }

    // Inputs.

    fn take(&mut self, input: Input) {
        // Counted here alone, whatever becomes of it.
        if let Input::Listener(from, _) | Input::Outpost(from, _) | Input::Undecoded(from) = &input
        {
            self.count(*from);
        }
        match input {
            Input::Listener(from, message) => self.listener_said(from, message),
            Input::Outpost(from, message) => self.outpost_said(from, message),
            // An ending child's frames are dropped unparsed.
            Input::Undecoded(from) => {
                let child = self.core.links.child(from);
                if child.is_some_and(|(_, child)| !child.ending()) {
                    self.log_own(Decision::Malformed(from, None));
                }
            }
            Input::PipeEnded(from) => self.close(from, Unanswered::ReaderEnded),
            Input::Launched(open, pid) => self.launched(open, pid),
            Input::ProgramExited(run) => self.run_exited(run),
            // Its ticket comes back once, so a child it names is still pending.
            Input::LaunchFailed(ticket) => self.close(ticket.generation(), Unanswered::ReaderEnded),
            Input::Opened(generation, run, name, integrity) => {
                self.opened(generation, run, name, integrity);
            }
            Input::Unopened(generation, why) => self.unopened(generation, why),
            Input::Exited(generation, end) => self.exited(generation, end),
            Input::Hooked => {
                if let Readiness::Waiting { hooked, .. } = &mut self.core.reducer.readiness {
                    *hooked = true;
                }
            }
            Input::Pressed(press, job) => self.pressed(press, job),
            Input::Deferred {
                stroke,
                pressed,
                key,
            } => {
                let sent = self.core.keys.defer((stroke, pressed), key);
                self.send_keys(sent);
            }
            // It was never sent, so there is nothing to cancel.
            Input::RefusedHung(number) => {
                let why = Unanswered::NotResponding.into();
                self.settle(number, EndedBy::Shell, Err(why));
            }
            Input::Checked(hung, in_use) => self.checked(hung, in_use),
            Input::Worked(answered) => self.worked(answered),
            Input::Time => {}
            Input::Speech(answer) => self.speech_told(answer),
            Input::Dialog(said) => self.queue(dialog::Job::Said(said).into()),
            Input::DeviceOpened { request, opened } => {
                self.queue(dialog::Job::DeviceAnswered { request, opened }.into());
            }
            Input::ModulesRead(_ticket, read) => self.queue(rules::reload::Job(read).into()),
            Input::Saved { keeps, written } => self.saved(keeps, written),
            Input::HarnessKey(number) => self.harness_key(number),
            Input::Control(input) => self.control(input),
            // One sound, and nothing that can log an error, so that an
            // error line never raises another.
            Input::ErrorLogged(line) => {
                let trace = line.unwrap_or_else(|| self.own_cause().trace());
                let error = self.sounded(Earcon::Error, trace);
                self.effects.push(Effect::Play(error));
            }
            Input::Say(message) => {
                self.queue(message::Job(SegmentContent::Message(message)).into());
            }
            Input::Remind(within) => self.core.timers.remind(after(self.core.now, within)),
            Input::Quit(leaving) => self.quit(leaving),
            #[cfg(any(test, feature = "sim"))]
            // A probe stands for a command's job, which asks at once.
            Input::Probe(job) => {
                let cause = self.own_cause();
                let probe = Arrival {
                    kind: Kind::Other,
                    job: job.into(),
                    awaits: Awaiting::Nothing,
                    cause,
                };
                self.arrive_asking(Urgency::Now, probe);
            }
        }
    }
}
