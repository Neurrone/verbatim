//! Why a call of a job's has no answer: one small type per call, each holding
//! only what that call can produce, and [`GaveUp`], which each converts into,
//! so that `?` works in every job and the log carries the reason
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary"). The
//! request's and the step's own types are the model's.

use verbatim_model::peer::{AbortedBy, NoPlace, NotRead, StepFailed, Unanswered};

/// Why [`Cx::send_key`](crate::Cx::send_key) failed: the key will never reach
/// the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeverSent;

/// Why [`Cx::send_key_then_ask`](crate::Cx::send_key_then_ask) has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEffect {
    /// The question had no result.
    Unanswered(Unanswered),
    /// The key was sent before it could be asked what the key does.
    KeySent,
    /// The key will never be sent.
    NeverSent,
    /// A waiting command or focus ended the caret watch.
    Ended(AbortedBy),
}

impl From<Unanswered> for KeyEffect {
    fn from(why: Unanswered) -> Self {
        Self::Unanswered(why)
    }
}

/// Why [`Cx::blocking`](crate::Cx::blocking) has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkFailed {
    /// The work failed.
    Failed,
    /// It had not started in time.
    NotStarted,
    /// The user left what it was about.
    Left,
    /// The shell answered another work's answer.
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
    TooDeep,
    NoPlace(NoPlace),
    Cut,
    Unclassified,
}

impl GaveUp {
    /// A handler ran an event more deeply nested than any but a loop could
    /// (`machinery/events.rs`).
    pub(crate) const TOO_DEEP: Self = Self(Why::TooDeep);

    /// A simple review walk visited its most objects
    /// (`features/navigator/simple.rs`).
    pub(crate) const CUT: Self = Self(Why::Cut);

    /// A simple review walk's object could not be classified, as NVDA's
    /// raised read ends its script (`features/navigator/simple.rs`).
    pub(crate) const UNCLASSIFIED: Self = Self(Why::Unclassified);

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
            | Why::TooDeep
            | Why::Cut
            | Why::Unclassified => None,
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

impl From<KeyEffect> for GaveUp {
    fn from(why: KeyEffect) -> Self {
        Self(Why::Key(why))
    }
}

impl From<WorkFailed> for GaveUp {
    fn from(why: WorkFailed) -> Self {
        Self(Why::Work(why))
    }
}
