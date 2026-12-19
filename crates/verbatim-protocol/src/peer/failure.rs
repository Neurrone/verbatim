//! Why a request, or one step of it, has no answer: one small type per
//! question, each holding only what that question can produce
//! (`books/dev/src/reference/adr/0007-the-rewrite.md`, "How Core asks the readers"). Why a call
//! into an application failed is `verbatim_windows_calls::failure`'s, where
//! the calls are.

use serde::{Deserialize, Serialize};
use verbatim_windows_calls::failure::AppFailure;

use super::batch::StepRefusal;

/// Why a call has no answer, as a message carries it: a refusal of
/// Verbatim's own never crosses, since the reader that refused it stops
/// the run there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoAnswer {
    /// What it was made on is no longer there.
    Gone,
    /// It failed, so.
    Failed(AppFailure),
    /// The reader broke its own rule, logged as a defect where it
    /// was found.
    Defect,
}

/// Why a step failed: what [`StepFailed::Failed`] and a step's failed
/// outcome carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    /// A call failed, so.
    Call(AppFailure),
    /// An act was not made: its request's deadline had passed.
    PastDue,
    /// A text read the application answered with no unit
    /// (`docs/design/protocol.md`, the text read's units).
    NoUnit,
    /// Verbatim broke its own rule, logged as a defect where it
    /// was found.
    Defect,
}

/// Why a request has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepFailed {
    /// What it names is gone, or it names the answer of a step that was not
    /// run.
    NotThere,
    /// It failed, so.
    Failed(Failure),
    /// What was asked cannot do it.
    Refused(StepRefusal),
}

/// Why a lone step, or an event's element, could not be read: its request
/// had no result, or its one step no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
