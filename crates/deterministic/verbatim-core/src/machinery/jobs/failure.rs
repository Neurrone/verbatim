//! Why a call of a job's has no answer: one small type per call, each holding
//! only what that call can produce, and [`GaveUp`], which each converts into,
//! so that `?` works in every job and the log carries the reason
//! (ADR 0007, "The rewrite", "How Core asks the readers"). The
//! request's and the step's own types are the model's. [`OrEmpty`] is the
//! one way a property read that failed in its application is used.

use verbatim_protocol::peer::{
    AppFailure, Backwards, Failure, NoPlace, NotRead, StepFailed, Unanswered,
};

/// A property's read as the reader sent it: its value, none, or why its
/// call failed in the application, read as empty where it is used.
pub trait OrEmpty<T> {
    /// The value, or none for a read that has none or failed.
    ///
    /// NVDA empties a failed read inside each getter, in the process that
    /// made the call: a UI Automation property read through
    /// `_getUIACacheablePropertyValue_handlesCOMErrors`
    /// (`nvda/source/NVDAObjects/UIA/__init__.py` 1155 to 1170) and an
    /// MSAA name, value, description, shortcut or states read
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 973 to 984, 1044
    /// to 1087, 1174 to 1185) each answer empty when the call fails.
    /// A failed MSAA role is 0 there, the unknown role
    /// (1053 to 1057), which a control is then presented as
    /// ([`Presented`](crate::features::announcement::Presented)).
    /// Verbatim's reader logs the failure and carries it across the pipe, since some
    /// uses tell it from an empty answer: a UI Automation change is given up, the
    /// focus's record keeps what it last read, a focus of which NVDA makes no
    /// object is dropped, and a rule is told that a fact is unreadable. A use that
    /// takes the two alike empties it, by this name.
    fn or_empty(self) -> Option<T>;
}

impl<T> OrEmpty<T> for Result<Option<T>, AppFailure> {
    #[expect(
        clippy::manual_unwrap_or_default,
        reason = "the failure is emptied by name, the one place it is"
    )]
    fn or_empty(self) -> Option<T> {
        match self {
            Ok(value) => value,
            Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
        }
    }
}

/// Why [`Cx::send_key`](crate::Cx::send_key) failed: the key will never reach
/// the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeverSent;

/// Why a caret key's wait has no answer: why
/// [`Cx::send_caret_key`](crate::Cx::send_caret_key) did not send the key, or
/// why a pass of the wait was not answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEffect {
    /// The question had no result.
    Unanswered(Unanswered),
    /// The key was sent before it could be asked what the key does.
    KeySent,
    /// The key will never be sent.
    NeverSent,
    /// A command that joined withdrew a caret pass's ask.
    Withdrawn,
}

impl From<Unanswered> for KeyEffect {
    fn from(why: Unanswered) -> Self {
        Self::Unanswered(why)
    }
}

/// The user left what a job's blocking work was about, so the job no longer waits
/// for it. It is no [`WorkFailed`], so that a command that says that its work failed
/// says nothing in the window the user went to: it leaves by `?`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkLeft;

/// Why blocking work a job waited for to its end gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkFailed {
    /// The work failed.
    Failed,
    /// Another work's answer came: only a defect of Core's own could make
    /// it, since the shell answers local work through its own kind's
    /// [`WorkAnswer`](crate::WorkAnswer), and held work by its own `done`.
    Malformed,
}

/// Why a job gave up: what it returns, and what the log carries. Only `From`
/// makes one, from the failure of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GaveUp(Why);

/// The failure a job gave up for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Unanswered(Unanswered),
    Step(StepFailed),
    NeverSent,
    Key(KeyEffect),
    Work(WorkFailed),
    WorkLeft,
    TooDeep,
    TooFar,
    NoPlace(NoPlace),
    Clock(Backwards),
}

impl GaveUp {
    /// A handler ran an event more deeply nested than any but a loop could
    /// (`machinery/commands_and_events/events.rs`).
    pub(crate) const TOO_DEEP: Self = Self(Why::TooDeep);

    /// A move in simple review passed over more controls than it may
    /// (`machinery/navigator/moves/simple.rs`).
    pub(crate) const TOO_FAR: Self = Self(Why::TooFar);

    /// Whether a request or a call had no answer since the program did not respond.
    pub(crate) const fn not_responding(self) -> bool {
        matches!(
            self.0,
            Why::Unanswered(Unanswered::NotResponding)
                | Why::Step(StepFailed::Failed(Failure::Call(AppFailure::TimedOut)))
        )
    }

    /// Why its plan named no step, when that is why it gave up: Core's own
    /// defect, logged as one.
    pub(crate) const fn no_place(self) -> Option<NoPlace> {
        match self.0 {
            Why::NoPlace(why) => Some(why),
            Why::Unanswered(_)
            | Why::Step(_)
            | Why::NeverSent
            | Why::Key(_)
            | Why::Work(_)
            | Why::WorkLeft
            | Why::TooDeep
            | Why::TooFar
            | Why::Clock(_) => None,
        }
    }
}

impl From<NoPlace> for GaveUp {
    fn from(why: NoPlace) -> Self {
        Self(Why::NoPlace(why))
    }
}

impl From<Unanswered> for GaveUp {
    fn from(why: Unanswered) -> Self {
        Self(Why::Unanswered(why))
    }
}

impl From<StepFailed> for GaveUp {
    fn from(why: StepFailed) -> Self {
        Self(Why::Step(why))
    }
}

impl From<NotRead> for GaveUp {
    fn from(why: NotRead) -> Self {
        match why {
            NotRead::Unanswered(why) => why.into(),
            NotRead::Step(why) => why.into(),
        }
    }
}

impl From<NeverSent> for GaveUp {
    fn from(_why: NeverSent) -> Self {
        Self(Why::NeverSent)
    }
}

impl From<Backwards> for GaveUp {
    /// The job's clock went back between two of its reads of it.
    fn from(backwards: Backwards) -> Self {
        Self(Why::Clock(backwards))
    }
}

impl From<KeyEffect> for GaveUp {
    fn from(why: KeyEffect) -> Self {
        Self(Why::Key(why))
    }
}

impl From<WorkLeft> for GaveUp {
    fn from(_left: WorkLeft) -> Self {
        Self(Why::WorkLeft)
    }
}

impl From<WorkFailed> for GaveUp {
    fn from(why: WorkFailed) -> Self {
        Self(Why::Work(why))
    }
}
