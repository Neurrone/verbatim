//! Why a request, or one step of it, has no answer: one small type per
//! question, each holding only what that question can produce
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary").

use super::batch::StepRefusal;

/// Why a request has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// What it names is gone.
    NotThere,
    /// The application did not respond.
    NotResponding,
    /// The user left what it was about, and it held up something newer.
    Left,
    /// Its reader ended.
    ReaderEnded,
    /// The request or its answer broke the protocol: a peer refused it as
    /// malformed or unsupported, its answer did not parse, or Core refused its
    /// own plan unsent. Each is logged as a defect.
    Malformed,
}

/// Why one step has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepFailed {
    /// What it names is gone, or it names the answer of a step that was not
    /// run, or it was read through another plan's handle.
    NotThere,
    /// A call failed.
    Failed,
    /// What was asked cannot do it.
    Refused(StepRefusal),
}

/// Why a lone step, or an event's element, could not be read: its request
/// had no result, or its one step no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRead {
    /// The request had no result.
    Unanswered(Unanswered),
    /// Its step had no answer.
    Step(StepFailed),
}

impl From<Unanswered> for NotRead {
    fn from(why: Unanswered) -> Self {
        Self::Unanswered(why)
    }
}

impl From<StepFailed> for NotRead {
    fn from(why: StepFailed) -> Self {
        Self::Step(why)
    }
}
