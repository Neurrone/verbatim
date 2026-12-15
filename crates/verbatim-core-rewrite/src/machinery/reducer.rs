//! The reducer: Core's one step, which takes an input at once, on the
//! reducer's own records, and then runs the queue's jobs until each waits
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules").

use std::cell::{Ref, RefCell};
use std::collections::BTreeMap;
use std::mem::Discriminant;
use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use super::acceptance::WhyNot;
use verbatim_model::objects::{FollowGroup, MsaaIds, Probe, objid};
use verbatim_model::property::PropertyId;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::{
    CallerUtteranceId, HANDLING_DEADLINE, KeySeq, Pid, ReaderSettings, UtteranceId, WindowHandle,
};
use verbatim_protocol::cause::{Began, Cause, Check, TraceNumber};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{MOST_ABANDONED, Malformed};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::{
    Answer, Cancel, CancelReason, Counted, Follow, FromListener, FromOutpost, Handled, HeldView,
    Id, ListenerAsk, NoPlace, NodeRef, NonEmpty, Outcome, PeerGeneration, ProcessKey, ProcessRun,
    RequestNumber, Time, Unanswered, WINDOW,
};
use verbatim_protocol::peer::{Backwards, NotRead, Object, ServedBy, Spent};
use verbatim_protocol::peer::{ListenerTell, OutpostTell, ToListener, WinEvent, WinEventTell};

use super::acceptance::{Background, Requested};
use super::applications;
use super::commands::{self, Chord, Emulated, Refused, Resolved};
use super::event::{Event, EventObject};
use super::events::{self as lists, Outcome as Ran, Start};
use super::failure::{GaveUp, NeverSent};
use super::focus::Arrival;
use super::focus::{self, AncestorNode, Committed, FocusHandle};
use super::harness::{self, ControlInput, Harness, HarnessNumber, IdleAnswer};
use super::keys::{HeldKey, KeySpeech, KeyState, Press, RELEASE_AFTER};
use super::kinds::{Kind, Teller};
use super::links::{
    self, Asking, AssignedOutpost, Bound, Child, ChildFacts, ChildKind, ChildState, Closing,
    Deadline, Delivered, Each, Ending, GenerationRecord, Halt, Integrity, Launch, LaunchTicket,
    Launched, Life, MOST_HELD, Names, Open, Out, Owner, Pair, Paired, Peer, Posed, Replied,
    Sending, ToChild, UnassignedOutpost, Unsent,
};
use super::peers::{self, Became};
use super::pump::{PUMP_MAX_DELAY, Urgency};
use super::queue::{Front, Placed, SharedTurn, Turn, Unsaid, WaitPoint, Waits};
use super::settings::ReportBackgroundProgressBars;
use super::settings::Stack;
use super::speech::{Marked, Speech};
use super::status::Status;
use super::thing::{Reader, Thing};
use super::tickets::{Awaited, Notice, Ticket, Timed, TimerNumber, Timers, Wake, after};
use super::what::On;
#[cfg(test)]
use super::work::WorkDone;
use super::work::{Work, WorkAnswered};
use crate::core::Core;
#[cfg(any(test, feature = "sim"))]
use crate::features::probe;
use crate::features::{FocusSlot, Job};
use crate::handlers::iaccessible_handler::ordered_win_event_limiter::Heard;

mod check;
pub(super) mod runner;
mod verdicts;

pub(crate) use self::verdicts::Verdicts;

pub use self::check::InUse;

/// How long a peer may be silent before it is probed.
pub(crate) const SILENT_FOR: Duration = Duration::from_secs(3);

/// How long a probed peer may stay silent before it is judged dead.
pub(crate) const PROBED_FOR: Duration = Duration::from_secs(6);

pub(crate) use verbatim_protocol::peer::end::{SHUTDOWN_LIMIT, TERMINATED_BOUND};

/// How often the check is made, and how long a wait lasts before it is ended
/// or frees its reader.
pub(crate) const CHECK: Duration = Duration::from_millis(500);

/// What Core's shell hands the reducer.
#[derive(Debug)]
pub enum Input {
    /// The listener's message (`docs/design/protocol.md`, change 3).
    Listener(PeerGeneration, FromListener),
    /// An outpost's message, in either of its states.
    Outpost(PeerGeneration, FromOutpost),
    /// A child's message that did not decode as its pair's.
    Undecoded(PeerGeneration),
    /// A peer's pipe ended, after every message it wrote.
    PipeEnded(PeerGeneration),
    /// A child's process started, with this id: its launch's ticket, become
    /// its open pipe.
    Launched(Open, Pid),
    /// A child's process could not be started: its launch's ticket, given
    /// back.
    LaunchFailed(LaunchTicket),
    /// A program was opened for its outpost: its run, as read, and its
    /// integrity level.
    Opened(PeerGeneration, ProcessRun, Integrity),
    /// A program could not be opened for its outpost, for this reason.
    Unopened(PeerGeneration, Unopened),
    /// A child's process exited, for this reason.
    Exited(PeerGeneration, ChildEnd),
    /// A program's run that Core had its shell watch ([`Effect::Watch`])
    /// exited, or was gone as its watch opened.
    ProgramExited(ProcessRun),
    /// The keyboard hook is installed, a fact of Core's readiness
    /// (`docs/design/protocol.md`, change 2).
    Hooked,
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
    /// A job's blocking work ended, as its [`Answer`](crate::WorkAnswer) said.
    Worked(WorkAnswered),
    /// The reducer's next wake, [`Reducer::next_due`], came.
    Time,
    /// What speech reached, posted by the speech root
    /// (`docs/design/protocol.md`, change 11).
    SpeechProgress(SpeechProgress),
    /// The harness's key of this number reached Core, after every
    /// transition of its stroke.
    HarnessKey(HarnessNumber),
    /// A request of the control plane's.
    Control(ControlInput),
    /// Quit, in this way: every child is closed, and Core exits at the end
    /// of the step. A second quit does nothing.
    Quit(Leaving),
    /// A probe to queue.
    #[cfg(any(test, feature = "sim"))]
    Probe(probe::Job),
}

#[cfg(test)]
impl Input {
    /// Work `number`'s answer, `None` when it had not started in time,
    /// made as no shell can make it, for tests of a malformed answer and
    /// of answers built by hand.
    pub(crate) const fn worked(number: RequestNumber, done: Option<WorkDone>) -> Self {
        Self::Worked(WorkAnswered::new(number, done))
    }
}

/// Why a program could not be opened for its outpost. Each leaves the run
/// as gone to Core, which opens it again for the next request that needs
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unopened {
    /// The harness names its process to be ignored.
    Ignored,
    /// Its run has ended, or its process is another run.
    Gone,
    /// Windows refused the opening, as for a protected process.
    Refused,
    /// The opening failed for another reason, logged where it failed.
    Failed,
}

/// What speech reached, in order with the utterances Core said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SpeechProgress {
    /// Speech reached a mark.
    Mark {
        /// The utterance.
        utterance: UtteranceId,
        /// The mark's number in it.
        mark: u32,
        /// When speech reached it, which begins the trace of what its job
        /// says (`docs/design/logging-latency.md`, section 4.1).
        reached: Time,
    },
    /// An utterance was spoken to its end or dropped, once for every
    /// utterance.
    Ended {
        /// The utterance.
        utterance: UtteranceId,
    },
}

/// What the reducer has Core's shell do, in order.
#[derive(Debug)]
pub enum Effect {
    /// Send a child a message of its pair's, unless this window of the
    /// request is hung. Only [`Open::send`] makes one, while the child's
    /// pipe is open.
    Send(Sending),
    /// Watch each of these runs for its exit, told as
    /// [`Input::ProgramExited`], at once for one already gone; a run
    /// watched already is not watched twice, and one that cannot be opened
    /// is not watched (`docs/design/protocol.md`, change 4).
    Watch(NonEmpty<ProcessRun>),
    /// Close a child's pipe, and wait for its exit.
    ClosePipe(Open),
    /// Start a child of this kind, answering with the ticket.
    Launch(LaunchTicket, ChildKind),
    /// Open a program for its outpost, as the next input says.
    Open(PeerGeneration, ProcessRun),
    /// End a child that did not exit in time.
    EndChild(PeerGeneration),
    /// Speak, with what the saying job hands speech: its cause, times and
    /// figures, which Core's shell completes as it applies this
    /// (`docs/design/logging-latency.md`, section 4.2).
    Say(CallerUtteranceId, KeySeq, Speech, Unsaid),
    /// Tell the speech root the profile stack, which changed here, in order
    /// with speech.
    Profiles(Stack),
    /// Stop all speech, as NVDA's `speech.cancelSpeech` does.
    StopAllSpeech,
    /// Drop these focus utterances, each where the speech process still
    /// holds it, as NVDA's speech manager drops cancelled speech
    /// (`speech/manager.py` 565 to 580): their subject is no longer current.
    /// An id it no longer holds is ignored.
    DropStaleSpeech(Vec<UtteranceId>),
    /// Send the program these keys.
    SendKeys(Vec<SentTransition>),
    /// Send the program this chord: its modifiers not down pressed first
    /// and released after, its key's press and its release.
    Press(Chord),
    /// Find which of these requests' windows are hung, and what is in use.
    Check(Vec<(RequestNumber, WindowHandle)>),
    /// Do this blocking work, unless its time has passed.
    Work(Work),
    /// Give up on the worker doing this blocking work.
    AbandonWork(RequestNumber),
    /// Core is ready, said once: its keyboard hook is installed, its
    /// listener's desktop registration is made, its first focus is committed, and
    /// Verbatim's own outpost and two unassigned outposts are up
    /// (`docs/design/protocol.md`, change 2).
    Ready,
    /// The outpost of this program exited, for this reason, and Core has
    /// handled its end: sent to the control plane's event subscribers
    /// (`docs/design/protocol.md`, change 9).
    OutpostEnded(ProcessRun, ChildEnd),
    /// Answer a control request now.
    Answer(harness::Answer),
    /// Answer that Core is idle once speech has taken in every utterance
    /// said before.
    AnswerAfterSpeech(IdleAnswer),
    /// Open Verbatim's menu at the desktop's centre, as NVDA's `showGui`
    /// does (`gui/__init__.py` 202 to 207).
    ShowMenu,
    /// Core quits: its process ends, after the exit sound for
    /// `Leaving::Quit` and with none for `Leaving::Replaced`. The last
    /// effect Core gives.
    Exit(Leaving),
    /// Log a decision, with the trace of the entry it is about.
    Log(Traced, Decision),
}

/// The trace a decision is about (`docs/design/logging-latency.md`,
/// section 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Traced {
    /// The trace of the entry it is about.
    Of(TraceNumber),
    /// None: it is about a peer, or the reducer's own records.
    OutOfTurn,
}

/// A decision of the reducer's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// A peer's message was for a request Core no longer awaits.
    Late(RequestNumber),
    /// A peer's message broke the protocol.
    Malformed(PeerGeneration, Option<Malformed>),
    /// An event of this watch that no feature takes.
    Untaken(RequestNumber),
    /// A newer event of this teller's replaced a waiting one.
    Replaced(Teller),
    /// This watch ended, or could not be opened, in this way.
    WatchEnded(RequestNumber, WatchEnd),
    /// This caret pass's ask was withdrawn, as a command joined.
    Aborted(RequestNumber),
    /// The user had left what this request or blocking work was about.
    Left(RequestNumber),
    /// This job gave up, having last waited here, for this reason.
    GaveUp(&'static str, Option<WaitPoint>, GaveUp),
    /// What was to be kept for a focus was dropped, since its focus is not
    /// the one committed.
    NotFocused(NotKept),
    /// A peer's generation ended: its pipe ended, or it never started.
    Ended(Peer, PeerGeneration),
    /// An outpost's generation never started, since its program could not
    /// be opened, for this reason.
    NotOpened(Peer, PeerGeneration, Unopened),
    /// A child's process exited, for this reason.
    Exited(PeerGeneration, ChildEnd),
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
    /// An event was refused, at its arrival or at the drain, so: no entry
    /// was made of it.
    Refused(Refusal),
    /// The object with the focus was not found, so.
    NoObject(NoObject),
    /// The object in front was not read, so the foreground steps took the
    /// line's outermost entry, as NVDA's `doPreGainFocus` falls back to the
    /// focus's ancestors (`eventHandler.py` 405 to 410).
    NoForeground(NoObject),
    /// An event was dropped, so, with no entry made of it.
    Dropped(Dropped),
    /// An event was beyond the limiter's caps at the drain.
    Capped,
    /// A focus repeated the last queued focus: valid, and nothing queued.
    Repeat,
    /// A focus older than the one the drain took, never tried.
    Skipped,
    /// A menu or switch end with no valid focus in its drain: the object
    /// with the focus is read 50 ms later unless another control is
    /// committed first, NVDA's fake focus.
    Faked,
    /// A dialog the commit enters is said without its text, so
    /// (`docs/design/live-focus.md`, section 13.5).
    NoDialogText(NoDialogText),
    /// A defect of Core's own.
    Defect(Defect),
}

/// How loud a decision is in Core's log (`docs/design/logging-latency.md`,
/// section 3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// A defect of Verbatim's own, written on the defect target.
    Defect,
    /// A reader or the system misbehaving.
    Warn,
    /// A lifecycle.
    Info,
    /// A decision about requests and entries.
    Debug,
    /// An executed entry.
    Trace,
}

impl Decision {
    /// How loud this decision is.
    #[must_use]
    pub const fn severity(&self) -> Severity {
        match self {
            Self::Defect(_) | Self::Malformed(..) => Severity::Defect,
            Self::ManyHeld(..) => Severity::Warn,
            // Once per start or return to the user's desktop.
            Self::Ended(..) | Self::NotOpened(..) | Self::Exited(..) | Self::NoObject(_) => {
                Severity::Info
            }
            Self::Entry { .. } | Self::Runs { .. } => Severity::Trace,
            Self::Late(_)
            | Self::Untaken(_)
            | Self::Replaced(_)
            | Self::WatchEnded(..)
            | Self::Aborted(..)
            | Self::Left(_)
            | Self::GaveUp(..)
            | Self::NotFocused(_)
            | Self::Unmade { .. }
            | Self::Refocused(_)
            | Self::Unusable(_)
            | Self::Refused(_)
            | Self::Dropped(_)
            | Self::Repeat
            | Self::Skipped
            | Self::Faked
            // NVDA's `debugWarning` (`eventHandler.py` 405 to 406).
            | Self::NoForeground(_)
            | Self::NoDialogText(_)
            // NVDA's limiter logs its cap at debug
            // (`IAccessibleHandler/orderedWinEventLimiter.py` 104 to 105).
            | Self::Capped => Severity::Debug,
        }
    }
}

/// Why a dialog is said without its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoDialogText {
    /// The walk of its descendants had no answer.
    Unread(NotRead),
    /// The element of its window, which a dialog the listener read is
    /// walked from, is not the dialog.
    NotTheWindows,
}

/// Why NVDA's `objectWithFocus` gave no object to queue
/// (`docs/design/live-focus.md`, section 6.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoObject {
    /// A hung window, which is not asked (ADR 0003, "A frozen window").
    Hung,
    /// The window went before Core's shell read it.
    Gone,
    /// A console window whose console host could not be read, so no
    /// reader serves it.
    ConsoleHostUnread,
    /// Core's shell's read of the window failed.
    Failed(crate::machinery::failure::WorkFailed),
    /// The program's read had no answer, so.
    Unread(NotRead),
}

/// Why an event was refused (`docs/design/jobs-and-pump.md`, "Each
/// candidate's fate, and its log").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A focus on a menu bar's own object, at the limiter's add.
    MenuBar,
    /// A follow's focus, which only its watch takes.
    Followed,
    /// A UI Automation focus whose element is not native.
    NotNative,
    /// A UI Automation focus that repeats the last queued focus.
    Repeat,
    /// By acceptance, so.
    Acceptance(WhyNot),
    /// A UI Automation focus whose element has no keyboard focus.
    NoKeyboardFocus,
    /// A focus on a child window of an SDM window.
    Sdm,
    /// An MSAA event of a UI Automation window.
    UiaWindow,
    /// A candidate whose read had no answer, so.
    Unread(NotRead),
    /// A candidate without the focused state on itself or an ancestor.
    NotFocused,
    /// A foreground whose window is not in front.
    NotInFront,
    /// A foreground of the window the last queued focus is in.
    FocusWithin,
    /// A foreground with the last queued focus's event ids.
    SameIds,
    /// A menu start on an object that is no menu.
    NotMenu,
    /// A show of an object NVDA takes no show of.
    ShowObject,
    /// An MSAA caret event while the last queued focus is a UI Automation
    /// Word document, which ignores it.
    WordDocument,
    /// An MSAA caret event with no last queued focus to go to.
    NoQueuedFocus,
    /// A candidate after the drain's due passed.
    Due,
    /// An event of a window Windows reports hung, which NVDA drops as it
    /// makes its object (`IAccessibleHandler/__init__.py` 545 to 575).
    Hung,
    /// An event of a window an ignored process serves, or under a top-level
    /// window of one (`docs/design/protocol.md`, change 5).
    Ignored,
    /// An event of a window no program Core can name serves.
    Unserved,
    /// A name change of the mouse cursor, which NVDA makes no event of
    /// (`IAccessibleHandler/__init__.py` 673).
    Cursor,
    /// A window's destruction, which Core keeps nothing for: NVDA drops its
    /// own objects of the window (`processDestroyWinEvent`, 911 to 940).
    Destroy,
}

/// Why an event was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// An MSAA caret event sent to the last queued focus, which was never
    /// committed.
    NeverCommitted,
    /// Its window had gone when the drain read it.
    WindowGone,
    /// The drain's read of its window had not started in time.
    Unread,
    /// The reader broke its own rule reading its window.
    ReaderBroke,
    /// Its listener ended before a drain took it.
    ReaderEnded,
    /// An MSAA caret event sent to the focus found none committed whose
    /// node is found at its turn.
    NoFocus,
}

/// What was to be kept for a focus no longer committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotKept {
    /// A late result, for this slot.
    Late(FocusSlot),
    /// A review position.
    Review,
    /// A focus announcement, about a control the focus left before it was
    /// said.
    Speech,
    /// A focus's commit, whose walk was given a line another commit replaced
    /// while it asked: its job walks again.
    Walk,
}

/// How a watch ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchEnd {
    /// Its peer ended it: what it watched is gone, or cannot be followed.
    Followed,
    /// Its peer refused it.
    Refused,
    /// It had no result, for this reason.
    Unanswered(Unanswered),
}

/// How a plan broke a rule of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanFault(Fault);

/// The rule a plan broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// Its batch was refused, for this reason, so this request was never
    /// sent.
    Unsent(RequestNumber, Unsendable),
    /// A step named a handle that names none of its steps, so its job gave
    /// up before it asked (`docs/design/protocol.md`, change 16).
    NoPlace(NoPlace),
}

/// Why a batch was refused before it was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unsendable {
    /// It breaks this rule of the protocol.
    Malformed(Malformed),
    /// Its kind is not the one its reader's pair takes.
    Unpaired,
}

impl PlanFault {
    /// Its batch was refused, as `why` says, so the request `number` was
    /// never sent.
    const fn unsent(number: RequestNumber, why: Unsendable) -> Self {
        Self(Fault::Unsent(number, why))
    }

    /// A step named a handle that names none of its steps, for this reason.
    pub(crate) fn no_place(no_place: NoPlace) -> Self {
        Self(Fault::NoPlace(no_place))
    }
}

/// A defect of Core's own, on which a test or a replay fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defect {
    /// A job waited on something other than its context; it was ended.
    StrayWait,
    /// A sleep's timer fired with no front job asleep on it.
    StraySleep,
    /// A plan broke a rule of the protocol.
    Plan(PlanFault),
    /// A job read this request's answers through another plan's handle.
    Misread(RequestNumber),
    /// This child found a message of Core's malformed.
    WroteMalformed(PeerGeneration),
    /// This child did not exit within the bound after it was ended.
    NeverExited(PeerGeneration),
    /// A handler ran an event nested deeper than any but a loop could.
    TooDeep,
    /// A job acted on what it had read here, which changed across its wait
    /// there.
    #[cfg(feature = "sim")]
    Carried(&'static std::panic::Location<'static>, Option<WaitPoint>),
    /// A job decided here after its wait there, which only its first turn
    /// may do.
    #[cfg(feature = "sim")]
    DecidedLate(&'static std::panic::Location<'static>, Option<WaitPoint>),
    /// Two stamps on the run's one clock came out of order, which spoils
    /// the figures of the job they were taken for.
    Backwards(Backwards),
    /// One Core run began its 2^32nd trace, past which its numbers would
    /// meet the earcons' trace ids (`docs/design/logging-latency.md`,
    /// section 4.1).
    TraceBound,
    /// The shell failed to read windows' acceptance facts, which user32's
    /// reads of a window never do.
    AcceptanceFailed,
    /// The drain had no read of an event's window, which it asked for.
    AcceptanceMissed,
    /// The limiter gave an event other than a foreground in two places,
    /// which only a foreground's add does.
    HeardTwice,
    /// The shell failed to find the foreground window, which
    /// `GetForegroundWindow` never does; the deferral ends, so the drain
    /// takes its events.
    ForegroundFailed,
    /// A UI Automation focus's tell lacked a value its kind caches, or held
    /// one of the wrong kind, which the listener's rule gives every one:
    /// the focus is dropped.
    Uncached,
}

/// Core's reducer.
pub struct Reducer {
    /// What it and its running job take turns to use.
    shared: Rc<RefCell<Shared>>,
}

/// What the reducer and its running job take turns to use.
pub(super) struct Shared {
    pub(super) core: Core,
    notices: Receiver<Notice>,
    check: check::Next,
    pub(super) effects: Vec<Effect>,
    /// The profile stack the speech root was last told, which it starts
    /// with Core's own.
    told_stack: Stack,
    /// Whether Core has said it is ready, and the facts of its readiness
    /// that only an input gives.
    readiness: Readiness,
    /// The harness's records: its keys, its idle waiters and their round.
    pub(super) harness: Harness,
    /// Whether Core quits.
    pub(super) lifetime: Lifetime,
    /// The recording's announcement, owed until the first focus Core
    /// speaks.
    pub(super) recording: Announcement,
    /// How many calls jobs have made in this step.
    #[cfg(feature = "sim")]
    calls: u32,
}

/// How many outposts with no program Core keeps ready (ADR 0001, "Spare
/// outposts").
const POOL: usize = 2;

/// Whether Core has said it is ready (`docs/design/protocol.md`, change 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readiness {
    /// Not yet: whether its keyboard hook is installed, and whether a
    /// listener has answered the `Barrier` that follows its desktop
    /// registration. Its other facts are read from Core's records as it is
    /// checked.
    Waiting { hooked: bool, registered: bool },
    /// Every fact but the committed focus has held, so the startup focus
    /// job was queued, once (`docs/design/live-focus.md`, section 6.9).
    /// Its other facts are read from Core's records as it is checked.
    Focusing,
    /// It has.
    Said,
}

/// The recording's announcement of its level (`docs/design/recording.md`,
/// section 7.6): owed from Core's start until the first focus it commits,
/// which says it after that focus's cancel and before its own speech, so
/// nothing cuts it; Core's startup always commits a focus before it says
/// it is ready.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Announcement {
    /// Said with the first focus.
    Owed(verbatim_model::Message),
    /// None is owed: the run is not recorded, or it was said.
    #[default]
    None,
}

impl Announcement {
    /// The announcement owed, which is then no longer owed.
    pub(super) fn take(&mut self) -> Option<verbatim_model::Message> {
        match std::mem::take(self) {
            Self::Owed(said) => Some(said),
            Self::None => None,
        }
    }
}

/// How Core leaves when it quits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaving {
    /// Asked to quit: by the menu's Exit, the control plane or the guardian.
    Quit,
    /// A new Verbatim replaces this one, which stops at once and plays
    /// nothing (`docs/parity/system.md` 12).
    Replaced,
}

/// Whether Core is quitting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Lifetime {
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
    /// guardian waits out the rest (`docs/design/guardian.md`, section 7); a
    /// child still launching ends as its pipe to Core closes with Core's
    /// process.
    fn quit(&mut self, leaving: Leaving) {
        if self.lifetime != Lifetime::Running {
            return;
        }
        self.lifetime = Lifetime::Quitting(leaving);
        for generation in self.core.links.generations() {
            if !self.core.links.launching(generation) {
                self.close(generation, Unanswered::ReaderEnded);
            }
        }
    }

    /// Whether Core is quitting, so runs no child.
    pub(super) fn quitting(&self) -> bool {
        self.lifetime != Lifetime::Running
    }

    /// The exit rule, at the end of every step: once Core quits, the keys
    /// Windows has down are released, then, unless Core is replaced,
    /// speech is cut, and Core exits, once, with its farewell, as NVDA
    /// cancels speech and then plays its exit sound (`core.py` 1138 to
    /// 1145).
    fn exit_rule(&mut self) {
        let Lifetime::Quitting(leaving) = self.lifetime else {
            return;
        };
        self.lifetime = Lifetime::Exiting;
        let released = self.core.keys.exit();
        if !released.is_empty() {
            self.effects.push(Effect::SendKeys(released));
        }
        if leaving == Leaving::Quit {
            self.effects.push(Effect::StopAllSpeech);
        }
        self.effects.push(Effect::Exit(leaving));
    }
}

impl Shared {
    /// Tells the speech root the profile stack, in order with speech, if it
    /// differs from the one it was last told: the one path by which the
    /// stack is told, run at the end of every call that acts and before each
    /// utterance, so that a change by any of its inputs is told before any
    /// later speech.
    pub(super) fn tell_stack(&mut self) {
        let stack = self.core.stack();
        if self.told_stack == stack {
            return;
        }
        self.told_stack = stack.clone();
        self.effects.push(Effect::Profiles(stack));
    }

    /// Has Core's shell watch `runs` for their exits, which it tells as
    /// [`Input::ProgramExited`] (`docs/design/protocol.md`, change 4).
    pub(super) fn watch_runs(&mut self, runs: NonEmpty<ProcessRun>) {
        self.effects.push(Effect::Watch(runs));
    }
}

/// Core's focus and what it is doing, for the control plane's `DumpFocus`.
#[derive(Clone, Debug)]
pub struct FocusReport {
    /// The committed focus.
    focus: Committed,
    /// The queue's entries, the front first, then the paused jobs, the
    /// first to resume first, then those waiting: each one's job, and
    /// where a job started waits.
    pending: Vec<(&'static str, Option<WaitPoint>)>,
    /// The request the front entry awaits.
    asked: Option<AskedRequest>,
    /// The ids of each reader's objects Core holds.
    held: Vec<(PeerGeneration, Vec<Id>)>,
}

/// The request the front entry awaits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskedRequest {
    /// Its number.
    number: RequestNumber,
    /// The process it is about, if known.
    program: Option<Pid>,
    /// When Core stops waiting for it; `None` for one that lasts.
    due: Option<Time>,
}

impl FocusReport {
    /// The committed focus.
    #[must_use]
    pub const fn focus(&self) -> &Committed {
        &self.focus
    }

    /// The queue's entries, the front first, then the paused jobs, then
    /// those waiting: each one's job, and where a job started waits.
    #[must_use]
    pub fn pending(&self) -> &[(&'static str, Option<WaitPoint>)] {
        &self.pending
    }

    /// The request the front entry awaits.
    #[must_use]
    pub const fn asked(&self) -> Option<AskedRequest> {
        self.asked
    }

    /// The ids of each reader's objects Core holds.
    #[must_use]
    pub fn held(&self) -> &[(PeerGeneration, Vec<Id>)] {
        &self.held
    }
}

impl AskedRequest {
    /// Its number.
    #[must_use]
    pub const fn number(&self) -> RequestNumber {
        self.number
    }

    /// The process it is about, if known.
    #[must_use]
    pub const fn program(&self) -> Option<Pid> {
        self.program
    }

    /// When Core stops waiting for it; `None` for one that lasts.
    #[must_use]
    pub const fn due(&self) -> Option<Time> {
        self.due
    }
}

/// What a dump shows of the reducer.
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

impl std::fmt::Debug for Reducer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.dump().fmt(formatter)
    }
}

impl Reducer {
    /// Core as it starts, its own process `own`: it launches the listener,
    /// and opens its own program's outpost, which is recorded as any other
    /// (`docs/design/protocol.md`, changes 2 and 4).
    #[must_use]
    pub fn new(now: Time, settings: &ReaderSettings, own: ProcessRun) -> Self {
        let (notice, notices) = channel();
        let core = Core::new(now, Timers::new(notice), settings, own);
        // The speech root starts with the stack Core starts with.
        let told_stack = core.stack();
        let mut shared = Shared {
            core,
            notices,
            check: check::Next::None,
            effects: Vec::new(),
            told_stack,
            readiness: Readiness::Waiting {
                hooked: false,
                registered: false,
            },
            harness: Harness::default(),
            lifetime: Lifetime::Running,
            recording: Announcement::None,
            #[cfg(feature = "sim")]
            calls: 0,
        };
        shared.core.peers.served(Peer::UnassignedOutpost, now);
        shared.run_peer(Peer::Listener);
        let recorded = applications::Job(applications::Told::Started(ProcessKey::Run(own)));
        shared.queue(recorded.into());
        shared.run_peer(Peer::Outpost(own));
        Self {
            shared: Rc::new(RefCell::new(shared)),
        }
    }

    /// Owes the recording's announcement, `said`, which Core's shell
    /// resolves from the level it was handed before Core's first step,
    /// to the first focus Core commits ([`Announcement`]).
    pub fn announce_recording(&mut self, said: verbatim_model::Message) {
        self.shared.borrow_mut().recording = Announcement::Owed(said);
    }

    /// The generation that serves `peer`, whose pipe carries its messages.
    #[must_use]
    pub fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        self.core().links.serving(peer)
    }

    /// Tells the reader `generation` what Core holds of its objects, as the
    /// held view of its next message would: the message, and the ids it
    /// names. `None` once the reader is not up. A replay's end gives it the
    /// reader, which then keeps those ids and no others.
    #[cfg(feature = "sim")]
    #[must_use]
    pub fn held_view(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(
        crate::ToChild,
        std::collections::BTreeSet<verbatim_protocol::peer::Id>,
    )> {
        let mut shared = self.shared.borrow_mut();
        let pair = shared.core.links.pair(generation)?;
        let held = shared.tell_held(generation)?;
        let ids = held.ids.clone();
        Some((pair.held_view(held), ids))
    }

    /// The process of `peer`'s child, from its launch until it ends.
    #[must_use]
    pub fn child_pid(&self, peer: Peer) -> Option<Pid> {
        self.core().links.pid(peer)
    }

    /// The integrity level of the program `run`, as Core's shell read it for
    /// its outpost; `None` until its outpost is opened.
    #[must_use]
    pub fn integrity(&self, run: ProcessRun) -> Option<Integrity> {
        match self.core().links.facts(Peer::Outpost(run))? {
            ChildFacts::Assigned(outpost) => Some(outpost.integrity()),
            ChildFacts::Listener | ChildFacts::Unassigned(_) => None,
        }
    }

    /// Whether the child of `generation` is an outpost with no program.
    #[cfg(test)]
    pub(crate) fn pooled(&self, generation: PeerGeneration) -> bool {
        self.core().links.pooled(generation)
    }

    /// How many outposts with no program Core holds, in any state, and how
    /// many of them are up.
    #[must_use]
    pub fn pool(&self) -> (usize, usize) {
        self.core().links.pool()
    }

    /// Core's status for the control plane's `Status`, read from its
    /// records between two steps (`docs/design/protocol.md`, change 9).
    #[must_use]
    pub fn status(&self) -> Status {
        let shared = self.shared.borrow();
        let ready = shared.readiness == Readiness::Said;
        Status::read(&shared.core.links, &shared.core.peers, ready)
    }

    /// How many of Core's children are starting or ending, which the
    /// harness's idle report counts.
    #[must_use]
    pub fn unsettled(&self) -> usize {
        self.core().links.unsettled()
    }

    /// Core's records, let go of before the next step.
    #[must_use]
    pub fn core(&self) -> Ref<'_, Core> {
        Ref::map(self.shared.borrow(), |shared| &shared.core)
    }

    /// What a dump shows.
    #[must_use]
    pub fn dump(&self) -> Dump {
        let core = self.core();
        // Between steps no job is polled, so the front is in the queue.
        let front = core.queue.front();
        let requests = core.links.requests().into_iter();
        Dump {
            front: front.and_then(Front::point),
            awaited: front.and_then(|front| match front.turn.borrow().run.waits {
                Waits::Answer { number, .. } | Waits::CaretPass { number, .. } => Some(number),
                Waits::Nothing { .. }
                | Waits::Work { .. }
                | Waits::Sleep { .. }
                | Waits::Paused { .. } => None,
            }),
            paused: core.queue.paused(),
            waiting: core.queue.len(),
            requests: requests.map(|(number, _)| number).collect(),
            utterances: core.utterances.awaited(),
            subjects: core.utterances.subjects(),
            held: core
                .links
                .held()
                .into_iter()
                .map(|(of, ids)| (of, ids.len()))
                .collect(),
        }
    }

    /// Core's focus and what it is doing, for the control plane's
    /// `DumpFocus`, read between two steps.
    #[must_use]
    pub fn focus_report(&self) -> FocusReport {
        let core = self.core();
        let asked = core
            .queue
            .front()
            .and_then(|front| match front.turn.borrow().run.waits {
                Waits::Answer { number, .. } | Waits::CaretPass { number, .. } => Some(number),
                Waits::Nothing { .. }
                | Waits::Work { .. }
                | Waits::Sleep { .. }
                | Waits::Paused { .. } => None,
            });
        let requests = core.links.requests();
        let asked = asked.map(|number| {
            let out = requests
                .iter()
                .find(|(out_number, _)| *out_number == number);
            let out = out.map(|(_, out)| out);
            AskedRequest {
                number,
                program: out.and_then(|out| out.program()).map(|key| match key {
                    ProcessKey::Run(run) => run.pid,
                    ProcessKey::Unopenable(pid) => pid,
                }),
                due: out.and_then(|out| core.timers.time_of(out.due()?)),
            }
        });
        FocusReport {
            focus: core.focus.control_report(),
            pending: core.queue.entries(),
            asked,
            held: core.links.held(),
        }
    }

    /// When the earliest timer is due, and whether it ends a job's sleep.
    #[must_use]
    pub fn next_due(&self) -> Option<Wake> {
        self.core().timers.next()
    }

    /// Takes `input` at `now`, and runs what it lets run.
    pub fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        self.shared.borrow_mut().begin(input, now);
        self.run();
        let mut shared = self.shared.borrow_mut();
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
        self.take(input);
        self.take_notices();
        while let Some((timer, timed)) = self.core.timers.fire(now) {
            self.fired(timer, timed);
            self.take_notices();
        }
        self.queue_initial_focus();
    }

    /// Logs a decision about a peer or the reducer's own records.
    pub(in crate::machinery) fn log(&mut self, decision: Decision) {
        self.effects.push(Effect::Log(Traced::OutOfTurn, decision));
    }

    /// Logs a decision on the trace `traced`.
    pub(in crate::machinery) fn log_traced(&mut self, traced: Traced, decision: Decision) {
        self.effects.push(Effect::Log(traced, decision));
    }

    /// Logs a decision about the entry of trace `trace`.
    pub(in crate::machinery) fn log_of(&mut self, trace: TraceNumber, decision: Decision) {
        self.effects.push(Effect::Log(Traced::Of(trace), decision));
    }

    /// Begins a trace at this step, as `began` says.
    pub(in crate::machinery) fn begin_trace(&mut self, began: Began) -> Cause {
        let (cause, bound) = self.core.queue.begin_trace(began, self.core.now);
        if bound {
            self.log_of(cause.trace(), Decision::Defect(Defect::TraceBound));
        }
        cause
    }

    /// A cause of Core's own, made at this step.
    pub(super) fn own_cause(&mut self) -> Cause {
        self.begin_trace(Began::Core(self.core.now))
    }

    /// Logs the stamps out of order that spoiled the figures of trace
    /// `trace`'s job, if they did.
    pub(in crate::machinery) fn spoiled(
        &mut self,
        trace: TraceNumber,
        counted: Result<(), Backwards>,
    ) {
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
                    self.log(Decision::Malformed(from, None));
                }
            }
            Input::PipeEnded(from) => self.close(from, Unanswered::ReaderEnded),
            Input::Launched(open, pid) => self.launched(open, pid),
            Input::ProgramExited(run) => self.run_exited(run),
            // Its ticket comes back once, so a child it names is still pending.
            Input::LaunchFailed(ticket) => self.close(ticket.generation(), Unanswered::ReaderEnded),
            Input::Opened(generation, run, integrity) => self.opened(generation, run, integrity),
            Input::Unopened(generation, why) => self.unopened(generation, why),
            Input::Exited(generation, end) => self.exited(generation, end),
            Input::Hooked => {
                if let Readiness::Waiting { hooked, .. } = &mut self.readiness {
                    *hooked = true;
                }
            }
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
            Input::Worked(answered) => self.worked(answered),
            Input::Time => {}
            Input::SpeechProgress(progress) => self.speech_progress(progress),
            Input::HarnessKey(number) => self.harness_key(number),
            Input::Control(input) => self.control(input),
            Input::Quit(leaving) => self.quit(leaving),
            #[cfg(any(test, feature = "sim"))]
            // A probe stands for a command's job, which asks at once.
            Input::Probe(job) => {
                let cause = self.own_cause();
                self.arrive_asking(Urgency::Now, Kind::Other, job.into(), (None, None), cause);
            }
        }
    }

    fn pressed(&mut self, press: Press, resolved: Resolved) {
        self.core.queue.pressed(press.key);
        let reads = commands::say_all_reads(&self.core);
        self.core.keys.arrived(press.modifier, reads);
        // One trace for what the key queues, begun by the first job it
        // queues; a key that queues nothing begins none.
        let began = Began::Key(press.at);
        let mut cause = None;
        // The shell has cut speech already; say-all stops in turn.
        if press.speech == KeySpeech::Cancels {
            let cause = *cause.get_or_insert_with(|| self.begin_trace(began));
            let cut = commands::Job::Cut.into();
            self.arrive_asking(Urgency::Now, Kind::Other, cut, (None, None), cause);
        }
        let held = press.held.map(|stroke| {
            let at = after(press.at, RELEASE_AFTER);
            let release = self.core.timers.at(at, Timed::Key(press.key));
            self.core.keys.hold(press.key, stroke, release);
            HeldKey::new(press.key, self.core.timers.drops())
        });
        // A key no job takes, if held, goes now.
        self.comes_to(resolved, held, (&mut cause, began));
    }

    /// Queues what a press came to, its command's job owning `held`, on the
    /// trace `cause` holds, or one begun as `began` if it holds none yet;
    /// says whether the key goes to the program, as NVDA's `executeGesture`
    /// raises `NoInputGestureAction` (`inputCore.py` 564 to 654).
    fn comes_to(
        &mut self,
        resolved: Resolved,
        held: Option<HeldKey>,
        (cause, began): (&mut Option<Cause>, Began),
    ) -> KeyGoes {
        match resolved {
            Resolved::Runs(job) => {
                let cause = *cause.get_or_insert_with(|| self.begin_trace(began));
                self.arrive(Kind::Command, job, (held, None), cause);
                KeyGoes::No
            }
            Resolved::Refused(Refused::Unbound) => {
                let cause = *cause.get_or_insert_with(|| self.begin_trace(began));
                let forget = commands::Job::Forget.into();
                self.arrive_asking(Urgency::Now, Kind::Other, forget, (None, None), cause);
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
    pub(super) fn emulate(
        &mut self,
        (key, cause): (Option<KeySeq>, Cause),
        emulated: &Emulated,
    ) -> Result<(), NeverSent> {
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
        let began = cause.began();
        if self.comes_to(resolved, None, (&mut Some(cause), began)) == KeyGoes::Yes {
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
        if let Some(linked) = self.core.links.linked(from) {
            linked.counted.count();
        }
        let Some(up) = self.core.links.up(from) else {
            return;
        };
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

    /// Takes a message of the listener's: an answer, or what it tells
    /// whatever it is asked, from its launch on (`docs/design/protocol.md`,
    /// change 4).
    fn listener_said(&mut self, from: PeerGeneration, message: FromListener) {
        let of = match &message {
            FromListener::Answer(answer) => Some(answer.number),
            FromListener::Event(_) | FromListener::Process(_) => None,
        };
        let Ok(about) = self.taken(from, Pair::Listener, of) else {
            return;
        };
        let Some(linked) = self.core.links.linked(from) else {
            return;
        };
        match message.parse(from, about, &mut linked.brought) {
            FromListener::Answer(Answer {
                number,
                outcome,
                spent,
            }) => {
                let ending = ending(outcome.map(Replied::from));
                self.settle(number, EndedBy::Peer(from, spent), ending);
            }
            FromListener::Event(tell) => self.listener_event(from, *tell),
            FromListener::Process(key) => {
                let made = applications::Job(applications::Told::Started(key));
                self.queue(made.into());
            }
        }
    }

    /// A watched run exited: its record is dropped in turn, the answers
    /// withdrawn for it are forgotten, the listener is told, whose pipe is
    /// open, so that it drops its record of the run, and its outpost ends.
    fn run_exited(&mut self, run: ProcessRun) {
        let key = ProcessKey::Run(run);
        let dropped = applications::Job(applications::Told::Exited(key));
        self.queue(dropped.into());
        for (_, up) in self.core.links.all_up() {
            up.withdrawn.retain(|(_, about)| about.program != key);
        }
        // A listener ending has its requests answered by its end, and one
        // not launched yet holds no record.
        if let Some(generation) = self.core.links.serving(Peer::Listener)
            && let Some((_, _, open)) = self.core.links.sending(generation)
        {
            let exited = ToChild::Listener(ToListener::Exited(run));
            open.send(&mut self.effects, exited, None);
        }
        self.program_exited(run);
    }

    /// Takes a message of an outpost's: an answer, or an event of a follow.
    fn outpost_said(&mut self, from: PeerGeneration, message: FromOutpost) {
        let of = match &message {
            FromOutpost::Answer(answer) => answer.number,
            FromOutpost::Event { follow, .. } => *follow,
        };
        let Ok(about) = self.taken(from, Pair::Assigned, Some(of)) else {
            return;
        };
        let Some(linked) = self.core.links.linked(from) else {
            return;
        };
        match message.parse(from, about, &mut linked.brought) {
            FromOutpost::Answer(Answer {
                number,
                outcome,
                spent,
            }) => {
                let ending = ending(outcome.map(Replied::from));
                self.settle(number, EndedBy::Peer(from, spent), ending);
            }
            FromOutpost::Event { follow, tell } => self.followed(from, follow, *tell),
        }
    }

    /// Whether a message of `pair`'s from `from`, of the request `of` if it
    /// names one, is taken, and the program that request is about. An
    /// ending child's frames are dropped unparsed, since its requests are
    /// answered; a message of another pair's than its child's, or naming a
    /// request a starting child was never sent, is malformed.
    fn taken(
        &mut self,
        from: PeerGeneration,
        pair: Pair,
        of: Option<RequestNumber>,
    ) -> Result<Option<ProcessKey>, NotTaken> {
        let Some((peer, child)) = self.core.links.child(from) else {
            // Its generation was judged dead, and its pipe closed.
            if let Some(number) = of {
                self.log(Decision::Late(number));
            }
            return Err(NotTaken);
        };
        if child.ending() {
            return Err(NotTaken);
        }
        // An outpost writes one message set in either of its states.
        let wrote = match peer {
            Peer::Listener => Pair::Listener,
            Peer::Outpost(_) | Peer::UnassignedOutpost => Pair::Assigned,
        };
        let Some(linked) = self.core.links.linked(from).filter(|_| wrote == pair) else {
            // One of another pair's, or of a child with no pipe yet, which
            // wrote nothing.
            self.log(Decision::Malformed(from, Some(Malformed::Kind)));
            return Err(NotTaken);
        };
        let Some(number) = of else {
            return Ok(None);
        };
        if let Some(out) = linked.out.get(&number) {
            return Ok(out.program);
        }
        // A starting child is asked only its first `Ping`, so any other
        // message about a request of its is malformed.
        if self.core.links.up(from).is_none() {
            self.log(Decision::Malformed(from, Some(Malformed::Kind)));
        } else {
            self.log(Decision::Late(number));
        }
        Err(NotTaken)
    }

    /// Judges a probed peer by how its `Ping` ended: a healthy answer keeps
    /// it, and brings a starting one up.
    fn judge(&mut self, probed: PeerGeneration, ending: &Ending) {
        let at = after(self.core.now, SILENT_FOR);
        if self.core.links.linked(probed).is_none() {
            // Its end is what ended the probe.
            return;
        }
        match ending {
            Ok(Replied::Pong(vitals)) if !vitals.stalled && vitals.abandoned < MOST_ABANDONED => {
                let heard = self.core.timers.at(at, Timed::Silent(probed));
                match self.core.links.up(probed) {
                    Some(up) => up.life = Life::Heard(heard),
                    None => self.ready(probed),
                }
            }
            Ok(Replied::Pong(_))
            | Err(Halt::Unanswered(_) | Halt::Refused | Halt::Ended | Halt::Withdrawn) => {
                self.kill(probed);
            }
            Ok(Replied::Steps(_) | Replied::Idle) => {
                self.log(Decision::Malformed(probed, Some(Malformed::Kind)));
                self.kill(probed);
            }
        }
    }

    /// Ends a listener whose first `Barrier` was not answered `Idle`, as
    /// its desktop registration was not made (`docs/design/protocol.md`,
    /// change 4).
    fn registration_failed(&mut self, listener: PeerGeneration, ending: &Ending) {
        if self.core.links.up(listener).is_none() {
            // Its end is what ended the request.
            return;
        }
        if ending.is_ok() {
            self.log(Decision::Malformed(listener, Some(Malformed::Kind)));
        }
        self.kill(listener);
    }

    /// Takes what speech reached.
    fn speech_progress(&mut self, progress: SpeechProgress) {
        match progress {
            SpeechProgress::Mark {
                utterance,
                mark,
                reached,
            } => {
                let mut cause = None;
                while let Some(job) = self.core.utterances.reached(utterance, mark) {
                    let cause =
                        *cause.get_or_insert_with(|| self.begin_trace(Began::Mark(reached)));
                    self.result(Awaited::Utterance(utterance), job, cause);
                }
            }
            // The jobs of the marks it reached stay in the line.
            SpeechProgress::Ended { utterance } => self.core.utterances.ended(utterance),
        }
    }

    /// Queues the job of an event of the follow `follow`, a watch's.
    fn followed(&mut self, from: PeerGeneration, follow: RequestNumber, tell: OutpostTell) {
        let up = self.core.links.up(from);
        let owner = up.and_then(|up| Some(&up.out.get(&follow)?.owner));
        let Some(Owner::Watch(each)) = owner else {
            // Only a watch is a follow, whose events these are.
            self.log(Decision::Malformed(from, Some(Malformed::Kind)));
            return;
        };
        let at = match &tell {
            OutpostTell::Uia(tell) => tell.at,
            OutpostTell::Terminal(tell) => tell.at,
            OutpostTell::Hung(tell) => tell.at,
        };
        let kind = Kind::of_event(Teller::Follow(follow), tell.kind(), tell.merge_key());
        match each(tell) {
            Some(job) => {
                let began = Began::Event {
                    at,
                    check: Check::Unchecked,
                };
                let cause = self.begin_trace(began);
                let of = Some(Awaited::Request(follow));
                self.arrive(kind, job, (None, of), cause);
            }
            None => self.log(Decision::Untaken(follow)),
        }
    }

    /// Queues the job of an event the listener told: a `WinEvent` into the
    /// unsorted events, which the drain judges; a UI Automation event as
    /// the arrival judges it (`docs/design/live-focus.md`, section 6.2).
    fn listener_event(&mut self, from: PeerGeneration, tell: ListenerTell) {
        let teller = Teller::Listener(from);
        let background = if self.core.setting::<ReportBackgroundProgressBars>() {
            Background::Reported
        } else {
            Background::NotReported
        };
        match tell {
            ListenerTell::WinEvent(tell) => self.win_event(from, tell),
            ListenerTell::UiaFocus(tell) => {
                self.core.verdicts.write(tell.checked.probe, self.core.now);
                let check = Check::Checked(tell.checked.worked);
                let cause = self.begin_trace(Began::Event { at: tell.at, check });
                let last = &self.core.queue.last_focus;
                let arrival = focus::judge_focus(&tell, last, background, &Requested::default());
                let trace = cause.trace();
                let queued = match arrival {
                    Arrival::Focus(queued) => queued,
                    other @ (Arrival::Dropped(_)
                    | Arrival::Broken
                    | Arrival::Uncached
                    | Arrival::Event) => return self.unqueued(trace, &other),
                };
                let Some(job) = focus::Job::of_focus(tell) else {
                    self.log(Decision::Malformed(from, Some(Malformed::Kind)));
                    return;
                };
                let after = self.core.focus.this_commit();
                self.core.queue.last_focus.queue(queued, after);
                self.arrive(Kind::Focus, job.into(), (None, None), cause);
            }
            ListenerTell::Uia { tell, checked } => {
                self.core.verdicts.write(checked.probe, self.core.now);
                let check = Check::Checked(checked.worked);
                let cause = self.begin_trace(Began::Event { at: tell.at, check });
                let arrival = focus::judge_event(&tell, background, &Requested::default());
                if !matches!(arrival, Arrival::Event) {
                    return self.unqueued(cause.trace(), &arrival);
                }
                let kind = Kind::of_event(teller, tell.event.kind(), tell.merge_key());
                let event = Event::listened(tell);
                let job = lists::Job::new(event.map(On::Element)).into();
                self.arrive(kind, job, (None, None), cause);
            }
            ListenerTell::Hung(tell) => {
                let check = Check::Unchecked;
                let cause = self.begin_trace(Began::Event { at: tell.at, check });
                let kind = Kind::of_event(teller, EventKind::HungWindow, tell.merge_key());
                let ids = MsaaIds {
                    window: tell.window.window.handle,
                    object: objid::WINDOW,
                    child: 0,
                };
                let event = Event::of_hung(tell.window, tell.process, EventObject::Msaa(ids));
                let job = lists::Job::new(event.map(On::Element)).into();
                self.arrive(kind, job, (None, None), cause);
            }
        }
    }

    /// Logs what the arrival made of a UI Automation tell it queued nothing
    /// for, on the trace `trace`.
    fn unqueued(&mut self, trace: TraceNumber, arrival: &Arrival) {
        let decision = match *arrival {
            Arrival::Dropped(why) => Decision::Refused(why),
            Arrival::Broken => Decision::Dropped(Dropped::ReaderBroke),
            Arrival::Uncached => Decision::Defect(Defect::Uncached),
            // Queued by the caller.
            Arrival::Event | Arrival::Focus(_) => return,
        };
        self.log_of(trace, decision);
    }

    /// Takes a `WinEvent` the listener's hook told: into the unsorted
    /// events, which the drain judges, but for a destroy, which Core keeps
    /// nothing for, and a console's events, which no hook of the listener's
    /// hears.
    fn win_event(&mut self, from: PeerGeneration, tell: WinEventTell) {
        let check = Check::Unchecked;
        let cause = self.begin_trace(Began::Event { at: tell.at, check });
        let trace = cause.trace();
        let asks = match tell.event {
            WinEvent::DesktopSwitch {
                input_desktop_open: false,
            } => {
                // The keys held were not for the desktop in front.
                self.core.keys.reset();
                Urgency::Delayed
            }
            WinEvent::Destroy => return self.log_of(trace, Decision::Refused(Refusal::Destroy)),
            WinEvent::ConsoleCaret
            | WinEvent::ConsoleUpdateRegion
            | WinEvent::ConsoleUpdateSimple
            | WinEvent::ConsoleUpdateScroll
            | WinEvent::ConsoleLayout => {
                return self.log(Decision::Malformed(from, Some(Malformed::Kind)));
            }
            // NVDA's callback asks at once only for a focus
            // (`internalWinEventHandler.py` 193).
            WinEvent::Focus => Urgency::Now,
            WinEvent::Foreground
            | WinEvent::MenuStart
            | WinEvent::MenuEnd
            | WinEvent::PopupStart
            | WinEvent::PopupEnd
            | WinEvent::SwitchEnd
            | WinEvent::ScrollingStart
            | WinEvent::DesktopSwitch { .. }
            | WinEvent::Alert
            | WinEvent::NameChange
            | WinEvent::ValueChange
            | WinEvent::StateChange
            | WinEvent::DescriptionChange
            | WinEvent::Selection
            | WinEvent::SelectionAdd
            | WinEvent::SelectionRemove
            | WinEvent::SelectionWithin
            | WinEvent::Show
            | WinEvent::Hide
            | WinEvent::SystemCaret
            | WinEvent::LiveRegionChange
            | WinEvent::Ia2CaretMoved
            | WinEvent::Ia2DocumentLoadComplete
            | WinEvent::Ia2AttributeChanged
            | WinEvent::Ia2PageChanged => Urgency::Delayed,
        };
        let core = &mut self.core;
        let at = after(core.now, PUMP_MAX_DELAY);
        let heard = (from, Heard::new(tell, cause));
        let added = core
            .queue
            .add_unsorted(heard, asks, || core.timers.at(at, Timed::Pump));
        if added.menu_bar() {
            self.log_of(trace, Decision::Refused(Refusal::MenuBar));
        }
        for older in added.into_replaced() {
            self.log_of(older.trace(), Decision::Replaced(Teller::Listener(from)));
        }
    }

    /// Queues `job`, a result of `of`, on the trace of `cause`.
    fn result(&mut self, of: Awaited, job: Job, cause: Cause) {
        self.arrive(Kind::Other, job, (None, Some(of)), cause);
    }

    /// Queues `job`, with its press's key and what it is a result of, on the
    /// trace of `cause`, and drops those it replaces, each logged on its
    /// own trace.
    pub(super) fn arrive(
        &mut self,
        kind: Kind,
        job: Job,
        (key, of): (Option<HeldKey>, Option<Awaited>),
        cause: Cause,
    ) {
        // A focus and a key ask at once (`eventHandler.py` 66, `inputCore.py`
        // 583 to 604); so does Core's own bookkeeping of its peers, which
        // stands for work NVDA does in place (Claude, 2026-12-10); any other
        // entry within the pump's delay.
        let asks = match kind {
            Kind::Command | Kind::Focus => Urgency::Now,
            Kind::Other if job.is_bookkeeping() => Urgency::Now,
            Kind::Event(..) | Kind::Other => Urgency::Delayed,
        };
        self.arrive_asking(asks, kind, job, (key, of), cause);
    }

    /// Queues `job` as [`Shared::arrive`] does, asking for a pump as `asks`
    /// says.
    pub(super) fn arrive_asking(
        &mut self,
        asks: Urgency,
        kind: Kind,
        job: Job,
        (key, of): (Option<HeldKey>, Option<Awaited>),
        cause: Cause,
    ) {
        self.ask_pump(asks);
        let replaced = self.core.queue.replace(&kind);
        match kind {
            Kind::Event(teller, ..) => {
                for trace in replaced {
                    self.log_of(trace, Decision::Replaced(teller));
                }
            }
            // It replaces none.
            Kind::Command | Kind::Focus | Kind::Other => {}
        }
        self.core
            .queue
            .join((kind, job), (key, of), (cause, Placed::Back), self.core.now);
    }

    /// Queues `job`, a desktop switch the drain chose, ahead of every
    /// waiting entry, where NVDA handles it inside its drain: it runs in
    /// the round that runs, and asks for no pump.
    pub(super) fn arrive_front(&mut self, job: Job, cause: Cause) {
        let now = self.core.now;
        let joined = ((Kind::Focus, job), (None, None), (cause, Placed::Front));
        self.core.queue.join(joined.0, joined.1, joined.2, now);
    }

    /// Asks for a pump, as `asks` says, NVDA's `requestPump`.
    pub(in crate::machinery) fn ask_pump(&mut self, asks: Urgency) {
        let core = &mut self.core;
        let at = after(core.now, PUMP_MAX_DELAY);
        core.queue
            .ask_pump(asks, || core.timers.at(at, Timed::Pump));
    }

    // Timers and dropped tickets.

    fn fired(&mut self, by: TimerNumber, timed: Timed) {
        match timed {
            Timed::Job(job) => {
                let cause = self.own_cause();
                self.result(Awaited::Timer(by), job, cause);
            }
            Timed::Request(number) => {
                let why = Unanswered::NotResponding.into();
                self.withdraw(number, CancelReason::Withdrawn, why);
            }
            // Its timer is its link's, which only a child up holds.
            Timed::Silent(generation) => {
                if let Some(pair) = self.core.links.pair(generation) {
                    let at = after(self.core.now, PROBED_FOR);
                    let owner = Owner::Ping(generation);
                    let ping = self.post_own(generation, pair.ping(), owner, Some(at));
                    if let Some(up) = self.core.links.up(generation) {
                        up.life = Life::Probed(ping);
                    }
                }
            }
            Timed::Key(key) => self.let_go(key),
            // Its timer is its starting state's, so the child is starting.
            Timed::Start(generation) => self.close(generation, Unanswered::ReaderEnded),
            Timed::Ending(generation) => self.ending_due(generation),
            Timed::Check => self.ask_check(),
            Timed::Idle(key) => self.idle_due(key),
            Timed::Sleep => self.slept(by),
            Timed::Direct => {
                let cause = self.own_cause();
                self.core.queue.direct_due(by, cause, self.core.now);
            }
            Timed::Pump => self.core.queue.pump_due(by),
        }
    }

    /// The sleep of timer `by` ended: the front job, which sleeps on it, can
    /// go on, its chain of requests ended, as another kind of wait ends it.
    fn slept(&mut self, by: TimerNumber) {
        let now = self.core.now;
        let woken = self.core.queue.front().and_then(|front| {
            let mut turn = front.turn.borrow_mut();
            let (slept_at, wake) = turn.run.waits.take_sleep(by)?;
            let counted = turn.slept(slept_at, now);
            Some((wake, turn.cause.trace(), counted))
        });
        match woken {
            Some((wake, trace, counted)) => {
                // The job waits at its sleep, holding the receiver.
                let _ = wake.send(());
                self.spoiled(trace, counted);
            }
            // Only the front holds a sleep's timer, and dropping it cancels
            // the timer before any fires.
            None => self.log(Decision::Defect(Defect::StraySleep)),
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
        let (from, spent) = match by {
            EndedBy::Peer(from, spent) => {
                // A bare "not there" can come while the call is still stuck.
                if let (Ok(_), Some(about), Some(up)) =
                    (&ending, out.about(), self.core.links.up(from))
                {
                    up.returned(number, &about);
                }
                (Some(from), Some(spent))
            }
            EndedBy::Core(reason) => {
                self.cancel(&out, number, sent_to, reason);
                (None, None)
            }
            EndedBy::Shell => (None, None),
        };
        self.deliver(out, number, (from, spent), ending);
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

    /// Hands a request's owner its one ending, with the peer that answered
    /// and what it spent on it, if one did: the front entry and the reducer
    /// at once, the front entry's figures counting it, a record by a job. A
    /// watch's is logged alone.
    fn deliver(
        &mut self,
        out: Out,
        number: RequestNumber,
        (from, spent): (Option<PeerGeneration>, Option<Spent>),
        ending: Ending,
    ) {
        match out.owner {
            Owner::Front(deliver, turn) => {
                let probes = answer_probes(&ending);
                let malformed = deliver(ending).malformed;
                self.write_answered(probes, malformed);
                self.refused(from, malformed);
                let mut turn = turn.borrow_mut();
                if let Some(answered) = turn.run.waits.answered() {
                    turn.run.waits = answered;
                }
                let counted = turn.delivered(out.sent, self.core.now, spent);
                let trace = turn.cause.trace();
                drop(turn);
                self.spoiled(trace, counted);
            }
            Owner::Call(deliver) => {
                let probes = answer_probes(&ending);
                let Delivered { outcome, malformed } = deliver(ending);
                self.write_answered(probes, malformed);
                self.refused(from, malformed);
                let cause = self.own_cause();
                self.result(Awaited::Request(number), outcome, cause);
            }
            Owner::Watch(_) => {
                let how = match ending {
                    Err(Halt::Ended) => WatchEnd::Followed,
                    Err(Halt::Refused) => WatchEnd::Refused,
                    Err(Halt::Unanswered(why)) => WatchEnd::Unanswered(why),
                    Ok(_) | Err(Halt::Withdrawn) => {
                        self.refused(from, Some(Malformed::Kind));
                        WatchEnd::Unanswered(Unanswered::Malformed)
                    }
                };
                self.log(Decision::WatchEnded(number, how));
            }
            Owner::Ping(probed) => self.judge(probed, &ending),
            Owner::Registration(_) if matches!(ending, Ok(Replied::Idle)) => {
                if let Readiness::Waiting { registered, .. } = &mut self.readiness {
                    *registered = true;
                }
            }
            Owner::Registration(listener) => self.registration_failed(listener, &ending),
            Owner::Barrier(reader) => {
                let answered = match &ending {
                    Ok(Replied::Idle) | Err(Halt::Unanswered(Unanswered::ReaderEnded)) => true,
                    Ok(Replied::Steps(_) | Replied::Pong(_)) => {
                        self.refused(from, Some(Malformed::Kind));
                        false
                    }
                    Err(Halt::Unanswered(_) | Halt::Ended | Halt::Refused | Halt::Withdrawn) => {
                        false
                    }
                };
                self.barrier_ended(reader, answered);
            }
            Owner::Control(deliver) => {
                let Delivered { outcome, malformed } = deliver(ending);
                self.refused(from, malformed);
                self.effects.push(Effect::Answer(outcome));
            }
        }
    }

    /// Writes the probes of an answer that reached its request, before the
    /// request's job resumes, whether or not the job reads them; an answer
    /// that did not parse writes none.
    fn write_answered(&mut self, probes: Vec<Probe>, malformed: Option<Malformed>) {
        if malformed.is_none() {
            self.core.verdicts.write(probes, self.core.now);
        }
    }

    fn refused(&mut self, from: Option<PeerGeneration>, malformed: Option<Malformed>) {
        if let (Some(from), Some(malformed)) = (from, malformed) {
            self.log(Decision::Malformed(from, Some(malformed)));
        }
    }

    /// The run of `reader` to ask, with its pair, which is started if it is
    /// a program's that is not run.
    fn run_of(&mut self, reader: Reader) -> Result<(PeerGeneration, Pair), Unanswered> {
        let peer = match reader {
            // No outpost can be opened in a process no one can open.
            Reader::None | Reader::Program(ProcessKey::Unopenable(_)) => {
                return Err(Unanswered::NotThere);
            }
            // A generation whose pipe is closed keeps nothing, whether or
            // not its child has exited yet.
            Reader::Run(run) => {
                let child = self.core.links.child(run);
                let open = child.filter(|(_, child)| !child.ending());
                return open
                    .map(|(peer, _)| (run, Pair::of(peer)))
                    .ok_or(Unanswered::NotThere);
            }
            Reader::Program(ProcessKey::Run(run)) => Peer::Outpost(run),
            Reader::Plain => Peer::Listener,
        };
        // Its ending child is no one's to wait for: the address's next run
        // starts at its exit, and serves the next request.
        if self.core.links.ends(peer) {
            return Err(Unanswered::ReaderEnded);
        }
        self.run_peer(peer);
        let run = self
            .core
            .links
            .serving(peer)
            .ok_or(Unanswered::ReaderEnded)?;
        Ok((run, Pair::of(peer)))
    }

    /// Asks `reader` what the running job posed, whose results `owner` takes,
    /// a broken plan logged on the trace `traced`. It is awaited until
    /// `due`, or for as long as it lasts.
    pub(super) fn ask<T>(
        &mut self,
        (reader, traced): (Reader, Traced),
        posed: Posed<T>,
        due: Option<Time>,
        owner: impl FnOnce(T) -> Owner,
    ) {
        let run = self.run_of(reader);
        let asked = run.map_err(NotAsked::Unanswered).and_then(|(to, pair)| {
            let asking =
                links::batch(posed.asked, &posed.names, to).map_err(NotAsked::Malformed)?;
            Ok((to, pair.ask(asking)))
        });
        let run = run.ok().map(|(run, _)| run);
        let named = posed.names.iter().flatten();
        let mut own = named.filter(|object| Some(object.of()) == run);
        let window = own.clone().find_map(|object| object.window().cloned());
        let peer = run.and_then(|run| Some(self.core.links.child(run)?.0));
        let program = peer.and_then(Peer::program);
        let program = program.or_else(|| own.next()?.program());
        let mut out = Out {
            owner: owner(posed.deliver),
            _names: posed.names,
            program,
            // A plain window is read with no call into its application, so
            // no hang check judges it.
            window: posed
                .window
                .or(window)
                .filter(|window| !window.process.is_plain()),
            sent: self.core.now,
            due: None,
        };
        match asked {
            Ok((generation, Ok(paired))) => {
                let timer = |at| self.core.timers.at(at, Timed::Request(posed.number));
                out.due = due.map(timer);
                let unsent = Unsent {
                    number: posed.number,
                    deadline: due,
                    ask: paired,
                    out,
                };
                self.post(generation, unsent);
            }
            // As the reader would refuse it (`docs/design/protocol.md`,
            // change 3).
            Ok((_, Err(Asking::Steps(_) | Asking::Follow(_)))) => {
                let unsent = PlanFault::unsent(posed.number, Unsendable::Unpaired);
                self.log_traced(traced, Decision::Defect(Defect::Plan(unsent)));
                self.deliver(out, posed.number, (None, None), Err(Halt::Refused));
            }
            Err(NotAsked::Malformed(malformed)) => {
                let why = Unsendable::Malformed(malformed);
                let unsent = PlanFault::unsent(posed.number, why);
                self.log_traced(traced, Decision::Defect(Defect::Plan(unsent)));
                let why = Unanswered::Malformed;
                self.deliver(out, posed.number, (None, None), Err(why.into()));
            }
            Err(NotAsked::Unanswered(why)) => {
                self.deliver(out, posed.number, (None, None), Err(why.into()));
            }
        }
    }

    /// Asks for the reducer itself.
    pub(super) fn post_own(
        &mut self,
        generation: PeerGeneration,
        ask: Paired,
        owner: Owner,
        at: Option<Time>,
    ) -> RequestNumber {
        let number = self.core.mint();
        let due = at.map(|at| self.core.timers.at(at, Timed::Request(number)));
        let unsent = Unsent {
            number,
            deadline: at,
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
        if let Some((
            _,
            Child {
                state: ChildState::Starting { requests, .. },
                ..
            },
        )) = self.core.links.child(generation)
        {
            requests.push(unsent);
            return;
        }
        self.send(generation, unsent);
    }

    /// Sends a request to the linked child `generation` as its pair's
    /// message, the one place an ask becomes one; ends it as one whose
    /// reader ended when the child has no pipe
    /// (`docs/design/protocol.md`, change 3).
    fn send(&mut self, generation: PeerGeneration, unsent: Unsent) {
        let Unsent {
            number,
            deadline,
            ask,
            mut out,
        } = unsent;
        // The wait for its reader to start, if it waited, counts for the
        // job that awaits it, before its time is overwritten.
        if let Owner::Front(_, turn) = &out.owner {
            let mut turn = turn.borrow_mut();
            let counted = turn.started_reader(out.sent, self.core.now);
            let trace = turn.cause.trace();
            drop(turn);
            self.spoiled(trace, counted);
        }
        out.sent = self.core.now;
        let window = out.judged_by().map(|window| window.handle);
        let Some((_, linked, open)) = self.core.links.sending(generation) else {
            let ended = Unanswered::ReaderEnded.into();
            self.deliver(out, number, (None, None), Err(ended));
            return;
        };
        let held = match window {
            // The shell may refuse to send it, so it tells the peer nothing
            // for certain.
            Some(_) => held(generation, linked, &mut self.effects),
            None => tell_held(generation, linked, &mut self.effects),
        };
        linked.out.insert(number, out);
        let message = ask.message(number, deadline, held);
        open.send(&mut self.effects, message, window);
    }

    /// What Core holds of the linked child `generation`'s, as a message
    /// sure to be sent it: `None` once its pipe has ended.
    #[cfg(feature = "sim")]
    fn tell_held(&mut self, generation: PeerGeneration) -> Option<HeldView> {
        let (_, linked, _) = self.core.links.sending(generation)?;
        Some(tell_held(generation, linked, &mut self.effects))
    }

    // Peers.

    /// Runs `peer`, unless Core wants it run already.
    pub(super) fn run_peer(&mut self, peer: Peer) {
        if !self.core.peers.wants(peer) {
            self.run_anew(peer);
        }
    }

    /// Runs `peer` anew, at its empty address: the listener is launched,
    /// and a program's outpost opens its program first.
    pub(super) fn run_anew(&mut self, peer: Peer) {
        // A quitting Core runs no child.
        if self.core.links.holds(peer) || self.quitting() {
            return;
        }
        self.core.peers.served(peer, self.core.now);
        let generation = PeerGeneration(self.core.mint());
        let launch = match peer {
            Peer::Listener => {
                let facts = ChildFacts::Listener;
                self.effects.push(Effect::Launch(
                    LaunchTicket::new(generation),
                    ChildKind::Listener,
                ));
                Launch::Pending(facts)
            }
            Peer::Outpost(run) => {
                self.effects.push(Effect::Open(generation, run));
                Launch::Opening
            }
            // The pool's rule launches them, at the end of the step.
            Peer::UnassignedOutpost => return,
        };
        let state = ChildState::Starting {
            requests: Vec::new(),
            deadline: self.start_deadline(generation),
            launch,
        };
        self.core.links.start(peer, Child { generation, state });
    }

    /// The deadline of a child started now: a process not ready a due
    /// time after its launch is ended.
    fn start_deadline(&mut self, generation: PeerGeneration) -> Deadline {
        let at = after(self.core.now, HANDLING_DEADLINE);
        Deadline {
            at,
            _timer: self.core.timers.at(at, Timed::Start(generation)),
        }
    }

    /// The pool's rule, run at the end of every step: while Verbatim's own
    /// outpost is up and the pool waits out no failure, it holds two
    /// outposts with no program, an ending one counted until its exit
    /// (`docs/design/protocol.md`, change 2).
    fn fill_pool(&mut self) {
        if !self.core.links.is_up(Peer::Outpost(self.core.own)) || self.quitting() {
            return;
        }
        while self.core.peers.runs(Peer::UnassignedOutpost) && self.core.links.pool().0 < POOL {
            let generation = PeerGeneration(self.core.mint());
            self.effects.push(Effect::Launch(
                LaunchTicket::new(generation),
                ChildKind::Outpost,
            ));
            let state = ChildState::Starting {
                requests: Vec::new(),
                deadline: self.start_deadline(generation),
                launch: Launch::Pending(ChildFacts::Unassigned(UnassignedOutpost::default())),
            };
            let child = Child { generation, state };
            self.core.links.start(Peer::UnassignedOutpost, child);
        }
    }

    /// Says Core is ready, once, when every fact of its readiness holds;
    /// checked at the end of every step, since children come up out of turn.
    fn say_ready(&mut self) {
        if self.readiness == Readiness::Focusing && self.up() && self.core.focus.committed() {
            self.readiness = Readiness::Said;
            self.effects.push(Effect::Ready);
        }
    }

    /// Whether Core's own outpost and two of the pool are up.
    fn up(&self) -> bool {
        let links = &self.core.links;
        links.is_up(Peer::Outpost(self.core.own)) && links.pool().1 >= POOL
    }

    /// Queues the startup focus job once every fact of readiness but the
    /// committed focus holds, as NVDA queues `_setInitialFocus` once its
    /// handlers are up, behind any focus already queued (`core.py` 983).
    /// Checked as each step's input is taken, since those facts change only
    /// by inputs, so the job runs in that step.
    fn queue_initial_focus(&mut self) {
        let waiting = Readiness::Waiting {
            hooked: true,
            registered: true,
        };
        if self.readiness == waiting && self.up() {
            self.readiness = Readiness::Focusing;
            self.queue(focus::Job::initial().into());
        }
    }

    /// The program of the outpost `generation` was opened: the oldest
    /// outpost of the pool that is up is given it, or one is launched, its
    /// assignment owed.
    fn opened(&mut self, generation: PeerGeneration, run: ProcessRun, integrity: Integrity) {
        let opening = |child: &Child| {
            matches!(
                child.state,
                ChildState::Starting {
                    launch: Launch::Opening,
                    ..
                }
            )
        };
        let held = self.core.links.child(generation);
        if !held.is_some_and(|(peer, child)| peer == Peer::Outpost(run) && opening(child)) {
            return;
        }
        if let Some(taken) = self.core.links.take_unassigned() {
            return self.assign(generation, run, integrity, taken);
        }
        let deadline = self.start_deadline(generation);
        let Some((
            _,
            Child {
                state:
                    ChildState::Starting {
                        launch,
                        deadline: due,
                        ..
                    },
                ..
            },
        )) = self.core.links.child(generation)
        else {
            return;
        };
        *launch = Launch::Pending(ChildFacts::Assigned(AssignedOutpost::owed(integrity)));
        *due = deadline;
        self.effects.push(Effect::Launch(
            LaunchTicket::new(generation),
            ChildKind::Outpost,
        ));
    }

    /// Gives the program `run`, opened for the child `opening` with
    /// `integrity`, the outpost `taken` from the pool, in one transition: it
    /// becomes the program's child, is written its assignment and then what
    /// waited for `opening`, which is dropped unlaunched.
    fn assign(
        &mut self,
        opening: PeerGeneration,
        run: ProcessRun,
        integrity: Integrity,
        taken: Child,
    ) {
        // What waited for the opening child moves to the outpost taken; with
        // none, the taken outpost goes back to the pool, its open pipe kept.
        let Some((
            _,
            Child {
                state: ChildState::Starting { requests, .. },
                ..
            },
        )) = self.core.links.remove(opening)
        else {
            return self.core.links.start(Peer::UnassignedOutpost, taken);
        };
        let Child { generation, state } = taken;
        let ChildState::Up {
            link,
            child,
            open,
            facts: ChildFacts::Unassigned(unassigned),
        } = state
        else {
            // Only an outpost of the pool that is up is taken.
            return self
                .core
                .links
                .start(Peer::UnassignedOutpost, Child { generation, state });
        };
        let assigned = unassigned.assign(&open, run, integrity, &mut self.effects);
        let state = ChildState::Up {
            link,
            child,
            open,
            facts: ChildFacts::Assigned(assigned),
        };
        self.core
            .links
            .start(Peer::Outpost(run), Child { generation, state });
        for unsent in requests {
            self.post(generation, unsent);
        }
        self.queue(focus::Job::reattach(run).into());
    }

    /// The program of the outpost `generation` could not be opened: it is
    /// gone, and so is what Core wants of it.
    fn unopened(&mut self, generation: PeerGeneration, why: Unopened) {
        // One given up as it was opened has ended already.
        let Some((peer, Child { generation, state })) = self.core.links.remove(generation) else {
            return;
        };
        let requests = match state {
            ChildState::Starting {
                requests,
                launch: Launch::Opening,
                ..
            } => requests,
            state @ (ChildState::Starting { .. }
            | ChildState::Up { .. }
            | ChildState::Ending(_)) => {
                return self.core.links.start(peer, Child { generation, state });
            }
        };
        self.log(Decision::NotOpened(peer, generation, why));
        self.answer_all(unsent(requests).collect(), Unanswered::NotThere);
        if let Peer::Outpost(run) = peer {
            self.queue(peers::Job(Became::Gone(run)).into());
        }
    }

    /// The child `generation`'s process runs: it is told its program, if it
    /// is an outpost's, and then asked whether it is up. One Core no longer
    /// holds pending is ended unwritten: its launch's ticket comes back
    /// once, so a child held is pending, and any other is ended rather than
    /// left running.
    fn launched(&mut self, open: Open, pid: Pid) {
        let generation = open.generation();
        let held = self.core.links.remove(generation);
        let (peer, requests, deadline, facts) = match held {
            Some((
                peer,
                Child {
                    state:
                        ChildState::Starting {
                            requests,
                            deadline,
                            launch: Launch::Pending(facts),
                        },
                    ..
                },
            )) => (peer, requests, deadline, facts),
            held => {
                if let Some((peer, child)) = held {
                    self.core.links.start(peer, child);
                }
                self.effects.push(Effect::ClosePipe(open));
                self.effects.push(Effect::EndChild(generation));
                return;
            }
        };
        let probe = self.core.mint();
        let link = GenerationRecord {
            out: BTreeMap::new(),
            counted: Counted::default(),
            told: Handled::NoneYet,
            withdrawn: Vec::new(),
            cancels: Vec::new(),
            brought: Vec::new(),
            crowded: false,
            life: Life::Probed(probe),
        };
        // An outpost's program is written before any request.
        if let (ChildFacts::Assigned(_), Peer::Outpost(program)) = (&facts, peer) {
            open.send(&mut self.effects, ToChild::assignment(program), None);
        }
        let due = deadline.at;
        let launch = Launch::Launched(Box::new(Launched {
            child: pid,
            open,
            facts,
            link,
        }));
        let state = ChildState::Starting {
            requests,
            deadline,
            launch,
        };
        self.core.links.start(peer, Child { generation, state });
        // Its deadline is the start's, whose own timer ends it.
        let ping = Unsent {
            number: probe,
            deadline: Some(due),
            ask: Pair::of(peer).ping(),
            out: Out {
                owner: Owner::Ping(generation),
                _names: Names::new(),
                program: None,
                window: None,
                sent: self.core.now,
                due: None,
            },
        };
        self.send(generation, ping);
    }

    /// The child `generation` answered its first `Ping`: it is up, and sent
    /// what waited for it.
    fn ready(&mut self, generation: PeerGeneration) {
        let at = after(self.core.now, SILENT_FOR);
        let Some((peer, child)) = self.core.links.remove(generation) else {
            return;
        };
        let ChildState::Starting {
            requests,
            launch: Launch::Launched(launched),
            ..
        } = child.state
        else {
            return self.core.links.start(peer, child);
        };
        let Launched {
            child: pid,
            open,
            facts,
            mut link,
        } = *launched;
        link.life = Life::Heard(self.core.timers.at(at, Timed::Silent(generation)));
        let state = ChildState::Up {
            link,
            child: pid,
            open,
            facts,
        };
        self.core.links.start(peer, Child { generation, state });
        for unsent in requests {
            self.post(generation, unsent);
        }
        if let Peer::Outpost(run) = peer {
            self.queue(focus::Job::reattach(run).into());
        }
        if peer == Peer::Listener {
            self.ask_registration(generation);
        }
    }

    /// Ends a peer judged dead.
    fn kill(&mut self, generation: PeerGeneration) {
        self.close(generation, Unanswered::ReaderEnded);
    }

    /// The listener told that `run` exited: its outpost is forgotten, so
    /// that its exit counts no failure and runs none again, and its child,
    /// in any state but ending, is ended with its requests answered as
    /// asking of a program that is not there (`docs/design/protocol.md`,
    /// change 1, sequence 8).
    fn program_exited(&mut self, run: ProcessRun) {
        let peer = Peer::Outpost(run);
        self.queue(peers::Job(Became::Gone(run)).into());
        if let Some(generation) = self.core.links.serving(peer) {
            self.close(generation, Unanswered::NotThere);
        }
    }

    /// Closes the child `generation`'s pipe, for its pipe's end, Core's
    /// judgement, its program's exit, its launch's failure or its start's
    /// deadline, its requests answered `why`: the generation's half of its
    /// end, and the focus detached. The address's half waits for its exit.
    /// One with no process yet is dropped at once with both halves of its
    /// end, and one ending already is left as it is.
    pub(super) fn close(&mut self, generation: PeerGeneration, why: Unanswered) {
        let ended = self.core.now;
        let at = after(ended, SHUTDOWN_LIMIT);
        // A generation no child holds has ended already.
        let Some((peer, Child { generation, state })) = self.core.links.remove(generation) else {
            return;
        };
        let (open, out) = match state {
            ChildState::Ending(closing) => {
                let state = ChildState::Ending(closing);
                return self.core.links.start(peer, Child { generation, state });
            }
            ChildState::Starting {
                requests,
                launch: Launch::Opening | Launch::Pending(_),
                ..
            } => {
                self.log(Decision::Ended(peer, generation));
                self.answer_all(unsent(requests).collect(), why);
                return self.exited_at(peer, ended);
            }
            ChildState::Starting {
                requests,
                launch: Launch::Launched(launched),
                ..
            } => {
                let Launched { open, link, .. } = *launched;
                let mut out: Vec<_> = link.out.into_iter().collect();
                out.extend(unsent(requests));
                (open, out)
            }
            ChildState::Up { link, open, .. } => (open, link.out.into_iter().collect()),
        };
        let bound = Bound::Closed {
            _until: self.core.timers.at(at, Timed::Ending(generation)),
        };
        let state = ChildState::Ending(Closing { ended, bound });
        self.core.links.start(peer, Child { generation, state });
        self.effects.push(Effect::ClosePipe(open));
        self.log(Decision::Ended(peer, generation));
        if peer == Peer::Listener {
            self.listener_ended(generation);
        }
        self.answer_all(out, why);
        self.queue(peers::Job(Became::Closed(generation)).into());
    }

    /// The listener `generation` ended: the last queued focus's element of
    /// it and its unsorted events go, so no record names its ids.
    fn listener_ended(&mut self, generation: PeerGeneration) {
        self.core.queue.last_focus.listener_ended(generation);
        for cause in self.core.queue.drop_unsorted_of(generation) {
            self.log_of(cause.trace(), Decision::Dropped(Dropped::ReaderEnded));
        }
    }

    /// Queues the address's half of `peer`'s end, its pipe ended at `ended`.
    /// The pool's own is decided at once, since only the reducer's pool rule
    /// reads the pool's record, which would otherwise run before the job and
    /// launch with no backoff (Claude, 2026-12-08).
    fn exited_at(&mut self, peer: Peer, ended: Time) {
        match peer {
            Peer::UnassignedOutpost => self.peer_ended(peer, ended),
            Peer::Listener | Peer::Outpost(_) => {
                self.queue(peers::Job(Became::Exited(peer, ended)).into());
            }
        }
    }

    /// An ending child's time is up: it is ended, and then dropped as if it
    /// had exited, since no thread of it runs.
    fn ending_due(&mut self, generation: PeerGeneration) {
        let at = after(self.core.now, TERMINATED_BOUND);
        let Some((_, child)) = self.core.links.child(generation) else {
            return;
        };
        let ChildState::Ending(Closing { bound, .. }) = &mut child.state else {
            return;
        };
        if matches!(bound, Bound::Closed { .. }) {
            *bound = Bound::Terminated {
                _until: self.core.timers.at(at, Timed::Ending(generation)),
            };
            self.effects.push(Effect::EndChild(generation));
            return;
        }
        self.log(Decision::Defect(Defect::NeverExited(generation)));
        self.drop_exited(generation, None);
    }

    /// The child `generation` exited: the address's half of its end.
    fn exited(&mut self, generation: PeerGeneration, end: ChildEnd) {
        self.log(Decision::Exited(generation, end));
        if end == ChildEnd::Deliberate(ReaderEnd::Malformed) {
            self.log(Decision::Defect(Defect::WroteMalformed(generation)));
        }
        // The shell waits for an exit only once Core has closed the pipe,
        // but the exit alone ends the record: a child still up is closed
        // here, and one already ending is left as it is.
        self.close(generation, Unanswered::ReaderEnded);
        self.drop_exited(generation, Some(end));
    }

    /// Drops the ending child `generation`, and queues the address's half
    /// of its end: a program gone takes its `Gone` path, and any other end
    /// counts a failure at its pipe's end's time.
    fn drop_exited(&mut self, generation: PeerGeneration, end: Option<ChildEnd>) {
        let Some((peer, ended)) = self.core.links.remove_ending(generation) else {
            // A generation no ending child holds: the shell releases its
            // resources.
            return;
        };
        if let (Peer::Outpost(run), Some(end)) = (peer, end) {
            self.effects.push(Effect::OutpostEnded(run, end));
        }
        match peer {
            Peer::Outpost(run) if end.is_some_and(ChildEnd::program_gone) => {
                self.queue(peers::Job(Became::Gone(run)).into());
            }
            Peer::Outpost(_) | Peer::Listener | Peer::UnassignedOutpost => {
                self.exited_at(peer, ended);
            }
        }
    }

    /// Answers every request `out` of a child that ended with `why`. A job
    /// that names one of its objects runs, and what it asks is not sent.
    fn answer_all(&mut self, out: Vec<(RequestNumber, Out)>, why: Unanswered) {
        for (number, out) in out {
            self.deliver(out, number, (None, None), Err(why.into()));
        }
    }
    // What jobs do at once.

    /// Speaks for the running job of `turn`, whose entry arrived when its
    /// latest key was the newest key, after telling the speech root the
    /// stack it is spoken under.
    pub(super) fn say(&mut self, turn: &Turn, speech: Speech) -> UtteranceId {
        self.tell_stack();
        let utterance = self.core.utterances.mint();
        self.effects.push(Effect::Say(
            utterance,
            turn.latest_key,
            speech,
            turn.unsaid(),
        ));
        utterance.id()
    }

    /// The same, and awaits the speech's marks.
    pub(super) fn say_marked(&mut self, turn: &Turn, speech: Marked) -> Ticket {
        let (speech, marks) = speech.apart();
        let utterance = self.say(turn, speech);
        self.core.utterances.expect(utterance, marks);
        self.ticket(Awaited::Utterance(utterance))
    }

    /// Speaks the announcement of the focus `focus`, keeping which control
    /// it is about, so that a later commit drops it as stale; speech whose
    /// control is already stale is dropped unsaid, and logged
    /// (`Focus::mark`).
    pub(super) fn say_about(&mut self, turn: &Turn, focus: &FocusHandle, speech: Speech) {
        let Some(subject) = self.core.focus.mark(focus) else {
            self.log(Decision::NotFocused(NotKept::Speech));
            return;
        };
        let utterance = self.say(turn, speech);
        self.core.utterances.about(utterance, subject);
    }

    /// Speaks `speech` about the focus's ancestor `ancestor`, as
    /// [`Shared::say_about`] does about the focus.
    pub(super) fn say_about_ancestor(
        &mut self,
        turn: &Turn,
        ancestor: &AncestorNode,
        speech: Speech,
    ) {
        let Some(subject) = self.core.focus.mark_entry(ancestor) else {
            self.log(Decision::NotFocused(NotKept::Speech));
            return;
        };
        let utterance = self.say(turn, speech);
        self.core.utterances.about(utterance, subject);
    }

    /// Stops all speech, and stops say-all, as NVDA's `cancelSpeech` stops
    /// it (`speech/speech.py` 217 to 222).
    pub(in crate::machinery) fn stop_all_speech(&mut self) {
        self.effects.push(Effect::StopAllSpeech);
        self.core.features.say_all.stop();
    }

    /// Drops the stale focus utterances `expired`.
    pub(in crate::machinery) fn drop_stale_speech(&mut self, expired: Vec<UtteranceId>) {
        self.effects.push(Effect::DropStaleSpeech(expired));
    }

    /// Queues `job`, a job of Core's own, which begins its own trace.
    pub(super) fn queue(&mut self, job: Job) {
        let cause = self.own_cause();
        self.arrive(Kind::Other, job, (None, None), cause);
    }

    /// Queues `job` once `delay` has passed.
    /// Has the job of `turn` sleep for `delay`, waiting at `at` for
    /// `wake`.
    pub(super) fn sleep(
        &mut self,
        turn: &SharedTurn,
        at: &'static Location<'static>,
        delay: Duration,
        wake: Sender<()>,
    ) {
        let now = self.core.now;
        let due = self.core.timers.at(after(now, delay), Timed::Sleep);
        let mut turn = turn.borrow_mut();
        turn.at = Some(at);
        turn.run.waits = Waits::Sleep {
            due,
            slept_at: now,
            wake,
        };
    }

    /// Puts `job` in the direct table, to run `delay` from now, ahead of
    /// the waiting entries.
    pub(super) fn run_ahead_after(&mut self, delay: Duration, job: Job) {
        let due = self
            .core
            .timers
            .at(after(self.core.now, delay), Timed::Direct);
        self.core.queue.run_ahead(due, job);
    }

    pub(super) fn queue_after(&mut self, delay: Duration, job: Job) -> Ticket {
        let at = after(self.core.now, delay);
        let timer = self.core.timers.add(at, Timed::Job(job));
        self.ticket(Awaited::Timer(timer))
    }

    /// Sends the running job's key `key`, if the hook holds it, then
    /// `chord`.
    pub(super) fn press(&mut self, key: Option<KeySeq>, chord: Chord) -> Result<(), NeverSent> {
        self.send_key(key)?;
        self.effects.push(Effect::Press(chord));
        Ok(())
    }

    /// Sends the running job's key `key`, `None` when the hook held none.
    pub(super) fn send_key(&mut self, key: Option<KeySeq>) -> Result<(), NeverSent> {
        match self.pass_key(key) {
            Some(KeyState::Dropped) => Err(NeverSent),
            Some(KeyState::Held | KeyState::Sent) | None => Ok(()),
        }
    }

    /// Sends the running job's key `key` if the hook still holds it. What
    /// had become of it, `None` if the hook never held it.
    pub(super) fn pass_key(&mut self, key: Option<KeySeq>) -> Option<KeyState> {
        let key = key?;
        let state = self.core.keys.state(key);
        let sent = self.core.keys.pass(key);
        self.send_keys(sent);
        Some(state)
    }

    /// Asks `asked` about `about` for the job of trace `traced`, whose
    /// outcome becomes the job `then` gives.
    pub(super) fn call<A: 'static, F: From<Unanswered> + 'static>(
        &mut self,
        traced: Traced,
        about: Thing,
        asked: Prepared<A, F>,
        then: impl FnOnce(Result<A, F>) -> Job + Send + 'static,
    ) -> Ticket {
        let number = self.core.mint();
        let drops = self.core.timers.drops();
        let asked = asked.with_verdicts(|| self.core.walk_verdicts());
        let posed = Posed::new(asked, about.window, number, drops, || None, then);
        let due = after(self.core.now, HANDLING_DEADLINE);
        self.ask((about.reader, traced), posed, Some(due), Owner::Call);
        self.ticket(Awaited::Request(number))
    }

    /// Watches `node` for the events of `group`, each of which becomes the job
    /// `each` gives. Only a UI Automation element is followed, since a
    /// follow registers handlers on elements alone and the listener hears an
    /// MSAA object's events; an MSAA object's watch, and a plain window's
    /// node's, which no program serves, send no follow, and such a ticket
    /// ends with its holder as any (`docs/design/live-focus.md`, section 8.5;
    /// `docs/design/typed-protocol.md`, section 9).
    pub(super) fn watch(&mut self, node: &NodeRef, group: FollowGroup, each: Each) -> Ticket {
        let number = self.core.mint();
        if let NodeRef::Uia(element) = node {
            let plain =
                element
                    .object()
                    .and_then(Object::window)
                    .is_some_and(|window| match window.process {
                        ServedBy::Plain => true,
                        ServedBy::Process(_) | ServedBy::Unreadable => false,
                    });
            if !plain {
                let about = Thing::from(node);
                let posed = Posed::watch(Follow::of(element, group), about.window, number, each);
                self.ask((about.reader, Traced::OutOfTurn), posed, None, Owner::Watch);
            }
        }
        self.ticket(Awaited::Request(number))
    }

    /// Asks the listener up, `listener`, for a `Barrier`, which it answers
    /// once its desktop registration is made and no work is left: a fact
    /// of Core's readiness, and one it is ended without
    /// (`docs/design/protocol.md`, change 4).
    fn ask_registration(&mut self, listener: PeerGeneration) {
        let at = after(self.core.now, HANDLING_DEADLINE);
        let barrier = Paired::Listener(ListenerAsk::Barrier);
        self.post_own(listener, barrier, Owner::Registration(listener), Some(at));
    }

    /// Ends the step: sends what is owed the peers, and says when to wake.
    fn write(&mut self) {
        self.fill_pool();
        self.say_ready();
        self.idle_rules();
        self.exit_rule();
        // Each generation named is linked, as the list was taken in this call.
        for (generation, cancelled) in self.core.links.take_cancels() {
            let Some((pair, linked, open)) = self.core.links.sending(generation) else {
                continue;
            };
            // An outpost with no program is asked only its `Ping`s, which
            // end with it, so it is told no cancel.
            if pair == Pair::Unassigned {
                continue;
            }
            let held = tell_held(generation, linked, &mut self.effects);
            if let Some(cancel) = pair.cancel(Cancel { cancelled, held }) {
                open.send(&mut self.effects, cancel, None);
            }
        }
        for generation in self.core.links.unacknowledged(WINDOW) {
            let Some((pair, linked, open)) = self.core.links.sending(generation) else {
                continue;
            };
            let held = tell_held(generation, linked, &mut self.effects);
            open.send(&mut self.effects, pair.held_view(held), None);
        }
        self.plan_check();
        self.take_notices();
    }
}

/// What Core holds of the objects of `generation`, whose link is `linked`,
/// as a message is sent it; a reader's first count past the most it may hold
/// is logged in `effects`.
fn held(
    generation: PeerGeneration,
    linked: &mut GenerationRecord,
    effects: &mut Vec<Effect>,
) -> HeldView {
    linked.brought.retain(|object| object.strong_count() > 0);
    let ids = linked.held();
    let handled = linked.counted.through();
    let many = !u32::try_from(ids.len()).is_ok_and(|held| held <= MOST_HELD);
    if many && !std::mem::replace(&mut linked.crowded, true) {
        let many = Decision::ManyHeld(generation, ids.len());
        effects.push(Effect::Log(Traced::OutOfTurn, many));
    }
    HeldView { handled, ids }
}

/// The same, in a message sure to be sent, which then tells the reader
/// what Core has stepped.
fn tell_held(
    generation: PeerGeneration,
    linked: &mut GenerationRecord,
    effects: &mut Vec<Effect>,
) -> HeldView {
    let held = held(generation, linked, effects);
    linked.told = held.handled;
    held
}

/// The requests that waited for a starting child, by their numbers.
fn unsent(requests: Vec<Unsent>) -> impl Iterator<Item = (RequestNumber, Out)> {
    requests
        .into_iter()
        .map(|unsent| (unsent.number, unsent.out))
}

/// A child's message Core does not take.
struct NotTaken;

/// Why a posed plan was not asked of its reader.
enum NotAsked {
    /// No reader serves it, for this reason.
    Unanswered(Unanswered),
    /// It breaks this rule of the protocol.
    Malformed(Malformed),
}

/// What ended a request.
#[derive(Clone, Copy)]
enum EndedBy {
    /// Its peer answered it, having spent this on it.
    Peer(PeerGeneration, Spent),
    /// The shell did not send it.
    Shell,
    /// Core no longer awaits it, for this reason, which its peer is told.
    Core(CancelReason),
}

/// How a request ended, by its outcome.
fn ending(outcome: Outcome<Replied>) -> Ending {
    Err(match outcome {
        Outcome::Result(replied) => return Ok(replied),
        Outcome::Refused => Halt::Refused,
        Outcome::NotThere => Unanswered::NotThere.into(),
        Outcome::NotResponding => Unanswered::NotResponding.into(),
        Outcome::Ended => Halt::Ended,
    })
}

/// Every provider probe an answer `ending` carries.
fn answer_probes(ending: &Ending) -> Vec<Probe> {
    match ending {
        Ok(Replied::Steps(results)) => results.probes(),
        Ok(Replied::Pong(_) | Replied::Idle)
        | Err(Halt::Ended | Halt::Refused | Halt::Unanswered(_) | Halt::Withdrawn) => Vec::new(),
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
