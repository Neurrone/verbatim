//! The decisions and defects the shell logs, and why each was taken.

use std::mem::Discriminant;

use verbatim_model::synth::{SettingId, SettingValue, SynthId};
use verbatim_model::{Role, TraceId};
use verbatim_protocol::peer::batch::Malformed;
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::walk_answers::StopWhy;
use verbatim_protocol::peer::{
    Backwards, NoPlace, NotRead, PeerGeneration, ProgramOf, RequestNumber, StepFailed, Unanswered,
};
use verbatim_rule_matcher::HeldFacts;
use verbatim_rule_types::{ModuleName, RuleId};

use super::inputs::Unopened;
use crate::features::FocusSlot;
use crate::machinery::acceptance::WhyNot;
use crate::machinery::events::{Outcome as Ran, Start};
use crate::machinery::failure::GaveUp;
use crate::machinery::kinds::Teller;
use verbatim_settings::dialog::{ChangeNumber, How, Problem, SettingAt};

use crate::machinery::failure::{WorkFailed, WorkLeft};
use crate::machinery::links::Peer;
use crate::machinery::queue::WaitPoint;
use crate::machinery::what::{On, Silence};

/// A rule that decided, and the control that it decided about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByRule {
    /// Its module.
    module: ModuleName,
    /// It, by its own name.
    rule: RuleId,
    /// The control, as far as the rule's judge held it.
    of: HeldFacts,
}

impl ByRule {
    /// The rule `rule` of `module`, about `of`.
    pub(in crate::machinery) fn new(module: &ModuleName, rule: &RuleId, of: HeldFacts) -> Self {
        Self {
            module: module.clone(),
            rule: rule.clone(),
            of,
        }
    }
}

/// Its module, then its own name.
impl std::fmt::Display for ByRule {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} {}", self.module.as_str(), self.rule.as_str())
    }
}

/// What a rule refused by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleSaw {
    /// What the event brought.
    Event,
    /// What was read of the object.
    Object,
}

/// What a rule did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ruled {
    /// It refused an event, or the focus Core read for itself, by this.
    Refused(RuleSaw),
    /// It had an event taken wherever it came from.
    AnySource,
    /// It let a focus repeat the last one.
    Repeats,
    /// It had a focus taken on a control that does not say it is focused, with no look at
    /// what is above.
    Trusted,
    /// It put the content of a window inside in a focus's place.
    InnerWindow,
    /// It left out this much of the announcement of a focus.
    LeftOut(Silence),
    /// It gives the focus to another control, which came to this.
    Redirected(Redirection),
}

/// What came of the control that a rule gives a focus to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redirection {
    /// It was committed in place of the one that reported the focus, or had the focus
    /// already ([`Decision::Repeat`]).
    Went,
    /// It could not be read, so the focus was committed where it was reported.
    Unread(GaveUp),
    /// The same, since the job's time was used up.
    TimeUsedUp,
    /// It is in another program, so the focus was committed where it was reported.
    OtherProgram,
    /// The same, since the program of one of the two could not be read.
    ProgramUnread,
}

impl std::fmt::Display for Ruled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Redirected(Redirection::Unread(why)) => {
                return write!(formatter, "not redirected, control not read: {why:?}");
            }
            Self::Refused(RuleSaw::Event) => "refused by its event",
            Self::Refused(RuleSaw::Object) => "refused by its object",
            Self::AnySource => "taken from any source",
            Self::Repeats => "allowed to repeat",
            Self::Trusted => "trusted as focused",
            Self::InnerWindow => "inner window",
            Self::LeftOut(Silence::Everywhere) => "left out of announcement",
            Self::LeftOut(Silence::InSpeech) => "left out of speech",
            Self::Redirected(Redirection::Went) => "redirected",
            Self::Redirected(Redirection::TimeUsedUp) => "not redirected, time used up",
            Self::Redirected(Redirection::OtherProgram) => "not redirected, in another program",
            Self::Redirected(Redirection::ProgramUnread) => "not redirected, program not read",
        })
    }
}

/// A decision of the reducer's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// This rule did this.
    ByRule(ByRule, Ruled),
    /// The rules' request on a focus had no answer, so: those still open did
    /// nothing.
    RulesUnjudged(Unanswered),
    /// A peer's message, or speech's answer, was for a request Core does not
    /// await.
    Late(RequestNumber),
    /// A peer's message broke the protocol.
    Malformed(PeerGeneration, Option<Malformed>),
    /// An event of this watch that no feature takes.
    Untaken(RequestNumber),
    /// This trace goes on from these: a job or an utterance of theirs asked
    /// for what began it, or its drain took their events
    /// (ADR 0011, "Logging and latency").
    Joined(Vec<TraceId>),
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
    /// An event was refused, at its arrival or at the drain, so: no entry
    /// was made of it.
    Refused(Refusal),
    /// The object with the focus was not found, so.
    NoObject(NoObject),
    /// The object in front was not read, so the foreground steps took the
    /// ancestry's outermost entry, as NVDA's `doPreGainFocus` falls back to the
    /// focus's ancestors (`eventHandler.py` 405 to 410).
    NoForeground(NoObject),
    /// An event was dropped, so, with no entry made of it.
    Dropped(Dropped),
    /// An event was beyond the limiter's caps at the drain.
    Capped,
    /// A focus repeated the last queued focus: valid, and nothing queued; or, on
    /// a list item that reads the same, queued, and nothing committed or said.
    Repeat,
    /// A focus older than the one the drain took, never tried, or than one
    /// told while the focus was read again.
    Skipped,
    /// A menu or switch end with no valid focus in its drain: the object
    /// with the focus is read 50 ms later unless another control is
    /// committed first, NVDA's fake focus.
    Faked,
    /// A dialog the commit enters is said without its text, for this reason.
    NoDialogText(NoDialogText),
    /// What a commit's cells say of their tables was not read, for this reason.
    NoCellTable(NotRead),
    /// How many are selected beside a selected focus was not read, for this reason,
    /// so "selected" is said.
    NoSelectedCount(NotRead),
    /// The walk of a dialog's descendants ended before its tree did, so, at
    /// a tree that loops or is too deep: the text read before it is said.
    DialogTextCut(StopWhy),
    /// One of a dialog's texts is longer than a step answers: its start is
    /// said.
    DialogTextTooLong,
    /// A focus's ancestry took the most ancestors it may, so the desktop is
    /// taken as the topmost, NVDA's "Never ending focus ancestry" (`api.py`
    /// 111 to 118): the outermost entry read.
    NeverEndingAncestry {
        /// Its role.
        role: Option<Role>,
        /// Its window's class.
        window_class: Option<String>,
        /// Its window's program.
        program: ProgramOf,
    },
    /// Speech answered a change of a setting with another value than the one
    /// asked: it was refused, held within a range, or dropped as a host was
    /// lost at it. The settings file keeps what it had.
    SettingNotTaken {
        /// The synthesizer.
        synthesizer: SynthId,
        /// The setting.
        setting: SettingId,
        /// The value asked.
        asked: SettingValue,
        /// The value that runs, if the answer told one.
        runs: Option<SettingValue>,
    },
    /// A command asked for this value of a setting, which cannot have it: it is
    /// not asked. A defect.
    UnusableSetting(SettingId, SettingValue),
    /// A change of the settings dialog was refused, for these reasons.
    ChangeRefused(ChangeNumber, Vec<Problem>),
    /// The settings dialog asked this of a setting for which no control asks it.
    MisroutedSetting(SettingAt, How),
    /// A defect of Core's own.
    Defect(Defect),
}

/// What a decision is in Core's log (ADR 0011, "Logging and latency").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// A defect of Verbatim's own.
    Defect,
    /// Verbatim's own state past what it should ever need.
    Warning,
    /// A process's start or end.
    Info,
    /// Something went wrong, in an application or in a read of one, and
    /// Core coped.
    DebugWarning,
    /// Routine detail about events, requests and entries.
    Debug,
}

impl Decision {
    /// That the rule `by` refused a focus or a change by what was read of its object.
    pub(in crate::machinery) const fn by_object(by: ByRule) -> Self {
        Self::ByRule(by, Ruled::Refused(RuleSaw::Object))
    }

    /// Whether a focus, a foreground or a menu that did not join for this leaves a later
    /// focus on the last queued item a repeat of it: a repeat, and a refusal that says
    /// nothing of where the user went ([`Refusal::leaves_repeats`]), as one by a rule on
    /// its event alone, with its object not asked for.
    pub(in crate::machinery) const fn leaves_repeats(&self) -> bool {
        if let Self::Refused(why) = self {
            return why.leaves_repeats();
        }
        matches!(
            self,
            Self::Repeat | Self::ByRule(_, Ruled::Refused(RuleSaw::Event))
        )
    }

    /// What this decision is in the log.
    #[must_use]
    pub const fn severity(&self) -> Severity {
        match self {
            Self::Defect(_) | Self::Malformed(..) | Self::UnusableSetting(..) | Self::MisroutedSetting(..) => Severity::Defect,
            Self::ManyHeld(..) => Severity::Warning,
            Self::Ended(..) | Self::Exited(..) => Severity::Info,
            Self::NotOpened(..)
            | Self::NoObject(_)
            // NVDA's `debugWarning` (`eventHandler.py` 405 to 406).
            | Self::NoForeground(_)
            | Self::GaveUp(..)
            | Self::Unmade { .. }
            | Self::NoDialogText(_)
            | Self::NoCellTable(_)
            | Self::NoSelectedCount(_)
            | Self::RulesUnjudged(_)
            | Self::ByRule(
                _,
                Ruled::Redirected(
                    Redirection::Unread(_)
                    | Redirection::TimeUsedUp
                    | Redirection::OtherProgram
                    | Redirection::ProgramUnread,
                ),
            )
            | Self::SettingNotTaken { .. }
            | Self::ChangeRefused(..)
            | Self::DialogTextCut(_)
            | Self::DialogTextTooLong
            | Self::WatchEnded(_, WatchEnd::Refused | WatchEnd::Unanswered(_))
            | Self::Refused(Refusal::Unread(_) | Refusal::Due | Refusal::Hung)
            | Self::Dropped(Dropped::Unread | Dropped::ReaderBroke | Dropped::ReaderEnded)
            | Self::NeverEndingAncestry { .. } => Severity::DebugWarning,
            Self::ByRule(
                _,
                Ruled::Refused(_)
                | Ruled::AnySource
                | Ruled::Repeats
                | Ruled::Trusted
                | Ruled::InnerWindow
                | Ruled::LeftOut(_)
                | Ruled::Redirected(Redirection::Went),
            )
            | Self::Entry { .. }
            | Self::Runs { .. }
            | Self::Joined(_)
            | Self::Late(_)
            | Self::Untaken(_)
            | Self::Replaced(_)
            | Self::WatchEnded(_, WatchEnd::Followed)
            | Self::Aborted(..)
            | Self::Left(_)
            | Self::NotFocused(_)
            | Self::Refocused(_)
            | Self::Refused(
                Refusal::MenuBar
                | Refusal::Followed
                | Refusal::NotNative
                | Refusal::Repeat
                | Refusal::Acceptance(_)
                | Refusal::NoKeyboardFocus
                | Refusal::Unclassed
                | Refusal::UiaWindow
                | Refusal::NotFocused
                | Refusal::InnerItem
                | Refusal::NotInFront
                | Refusal::FocusWithin
                | Refusal::SameIds
                | Refusal::NotMenu
                | Refusal::ShowObject
                | Refusal::WordDocument
                | Refusal::Ia2Focus
                | Refusal::NoQueuedFocus
                | Refusal::Ignored
                | Refusal::Unserved
                | Refusal::Cursor
                | Refusal::Destroy
                | Refusal::Unregistered,
            )
            | Self::Dropped(
                Dropped::NotFocus
                | Dropped::WindowGone
                | Dropped::LeftAncestry,
            )
            | Self::Repeat
            | Self::Skipped
            | Self::Faked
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

/// Why NVDA's `objectWithFocus` gave no object to queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoObject {
    /// A hung window at the retake after a listener was replaced, which leaves
    /// it unread (ADR 0003, "A frozen window").
    Hung,
    /// The window went before Core's shell read it.
    Gone,
    /// A console window whose console host could not be read, so no
    /// reader serves it.
    ConsoleHostUnread,
    /// Core's shell's read of the window failed.
    Failed(WorkFailed),
    /// The user left before Core's shell had read the window.
    Left,
    /// The program's read had no answer, so.
    Unread(NotRead),
}

impl NoObject {
    /// Whether the window, or what was read in it, has gone: before the
    /// shell's read or during the reader's. A reader that ended is not
    /// counted, since its answer comes before Core learns whether its program
    /// exited or the reader crashed.
    pub(in crate::machinery) fn gone(&self) -> bool {
        match self {
            Self::Gone
            | Self::Unread(
                NotRead::Unanswered(Unanswered::NotThere) | NotRead::Step(StepFailed::NotThere),
            ) => true,
            Self::Hung
            | Self::ConsoleHostUnread
            | Self::Failed(_)
            | Self::Left
            | Self::Unread(_) => false,
        }
    }
}

impl From<WorkFailed> for NoObject {
    fn from(why: WorkFailed) -> Self {
        Self::Failed(why)
    }
}

impl From<WorkLeft> for NoObject {
    fn from(_left: WorkLeft) -> Self {
        Self::Left
    }
}

/// Why an event was refused.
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
    /// A UI Automation focus told with a failed read of what tells its element
    /// apart.
    Unclassed,
    /// An MSAA event of a UI Automation window.
    UiaWindow,
    /// A candidate whose read had no answer, so.
    Unread(NotRead),
    /// A candidate without the focused state on itself or an ancestor.
    NotFocused,
    /// A control whose place a list inside would take, one of whose items has the
    /// focus: the list's own focus says it.
    InnerItem,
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
    /// An MSAA caret event while the last queued focus is an `IAccessible2`
    /// object, which ignores it.
    Ia2Focus,
    /// An MSAA caret event with no last queued focus to go to.
    NoQueuedFocus,
    /// A candidate after the drain's due passed.
    Due,
    /// An event of a window Windows reports hung, which NVDA drops as it
    /// makes its object (`IAccessibleHandler/__init__.py` 545 to 575).
    Hung,
    /// An event of a window an ignored process serves, or under a top-level
    /// window of one.
    Ignored,
    /// An event of a window no program Core can name serves.
    Unserved,
    /// A name change of the mouse cursor, which NVDA makes no event of
    /// (`IAccessibleHandler/__init__.py` 673).
    Cursor,
    /// A window's destruction, which Core keeps nothing for: NVDA drops its
    /// own objects of the window (`processDestroyWinEvent`, 911 to 940).
    Destroy,
    /// A `WinEvent` told before the first listener answered its registration.
    Unregistered,
}

impl Refusal {
    /// Whether a focus, a foreground or a menu refused so leaves a later focus
    /// on the last queued item a repeat of it, since the refusal says nothing of
    /// where the user went (ADR 0004, "MSAA candidates"). Any other ends that,
    /// so that the return to the item is said.
    const fn leaves_repeats(self) -> bool {
        match self {
            // Refused by its window or its event alone, with its object not
            // asked for.
            Self::MenuBar
            | Self::Followed
            | Self::NotNative
            | Self::Acceptance(_)
            | Self::UiaWindow
            | Self::Due
            | Self::Hung
            | Self::Ignored
            | Self::Unserved
            // The last queued focus again, or its own window's foreground.
            | Self::Repeat
            | Self::FocusWithin
            | Self::SameIds
            // An event that is no try of a focus.
            | Self::ShowObject
            | Self::WordDocument
            | Self::Ia2Focus
            | Self::NoQueuedFocus
            | Self::Cursor
            | Self::Destroy
            | Self::Unregistered => true,
            Self::NoKeyboardFocus
            | Self::Unclassed
            | Self::Unread(_)
            | Self::NotFocused
            | Self::InnerItem
            | Self::NotInFront
            | Self::NotMenu => false,
        }
    }
}

/// Why an event was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// An MSAA caret event sent to the last queued focus, which was not the
    /// committed focus at its turn.
    NotFocus,
    /// Its window had gone when the drain read it.
    WindowGone,
    /// The drain's read of its window failed, or was left.
    Unread,
    /// The reader broke its own rule reading its window.
    ReaderBroke,
    /// Its listener ended before a drain took it.
    ReaderEnded,
    /// An event a job queued about the focus or an ancestor of it, which was
    /// neither at its turn.
    LeftAncestry,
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
    /// A focus's commit, whose walk was given an ancestry another commit
    /// replaced while it asked: its job walks again.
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
    /// up before it asked.
    NoPlace(NoPlace),
}

/// Why a batch was refused before it was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unsendable {
    /// It breaks this rule of the protocol.
    Malformed(Malformed),
    /// Its kind is not the one its reader's pair takes.
    Unpaired,
}

impl PlanFault {
    /// Its batch was refused, as `why` says, so the request `number` was
    /// never sent.
    pub(super) const fn unsent(number: RequestNumber, why: Unsendable) -> Self {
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
    /// This request named an object by a reader's own id, which nothing says
    /// whose it is, and not by what Core holds; it was asked as of one
    /// nowhere.
    Unheld(RequestNumber),
    /// This child's message was taken with no record of what Core holds of
    /// its objects; it was dropped.
    NoLink(PeerGeneration),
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
    /// The shell failed to read windows' acceptance facts, which user32's
    /// reads of a window never do.
    AcceptanceFailed,
    /// The drain had no read of an event's window, which it asked for.
    AcceptanceMissed,
    /// A place of the limiter named an event it did not hold, which every
    /// place's event is until no place holds it: the place was dropped.
    LimiterLost,
    /// The shell failed to find the foreground window, which
    /// `GetForegroundWindow` never does; the deferral ends, so the drain
    /// takes its events.
    ForegroundFailed,
    /// A UI Automation focus's tell lacked a value its kind caches, or held
    /// one of the wrong kind, which the listener's rule gives every one:
    /// the focus is dropped.
    Uncached,
}

impl Defect {
    /// Whether Core's own code found it, so that a replay which finds it is at
    /// fault. The other two are the recorded run's to tell: what a child's exit
    /// said of Core, and Windows not ending a child in time.
    #[must_use]
    pub const fn found_by_core(&self) -> bool {
        match self {
            Self::WroteMalformed(_) | Self::NeverExited(_) => false,
            Self::StrayWait
            | Self::StraySleep
            | Self::Plan(_)
            | Self::Misread(_)
            | Self::Unheld(_)
            | Self::NoLink(_)
            | Self::TooDeep
            | Self::Backwards(_)
            | Self::AcceptanceFailed
            | Self::AcceptanceMissed
            | Self::LimiterLost
            | Self::ForegroundFailed
            | Self::Uncached => true,
            #[cfg(feature = "sim")]
            Self::Carried(..) | Self::DecidedLate(..) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Decision, Dropped, Refusal, Severity};

    /// An event let go because something went wrong is logged as that, and
    /// one NVDA's rules let go as routine detail.
    #[test]
    fn an_event_lost_to_a_failure_is_no_routine_detail() {
        for (decision, severity) in [
            (Decision::Refused(Refusal::Hung), Severity::DebugWarning),
            (Decision::Refused(Refusal::Due), Severity::DebugWarning),
            (Decision::Refused(Refusal::NotNative), Severity::Debug),
            (Decision::Dropped(Dropped::Unread), Severity::DebugWarning),
            (Decision::Dropped(Dropped::WindowGone), Severity::Debug),
        ] {
            assert_eq!(decision.severity(), severity, "{decision:?}");
        }
    }
}
