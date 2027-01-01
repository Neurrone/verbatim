//! The messages between Core and its peers, the processes it asks
//! (ADR 0007, "The rewrite", "How Core asks the readers"): one set for each pair
//! and state, the steps a batch is
//! made of, and the references to the objects they name.

pub mod batch;
pub mod condition;
mod declare;
pub mod end;
mod failure;
pub mod fields;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
mod identity;
pub mod ids;
pub mod matcher;
pub mod message;
mod outcome;
pub mod position;
mod program;
pub mod properties;
/// What Core writes a question with.
mod questions {
    pub mod plan;
    pub mod set;
    pub mod step;
    pub mod walk_steps;
}
mod read;
pub mod recording;
pub mod reference;
mod rules;
pub mod subject;
pub mod tell;
mod text_answers;
pub mod walk;
pub mod walk_answers;
pub mod window;

#[cfg(test)]
mod tests;

pub use failure::*;
pub use identity::*;
pub use ids::*;
pub use message::*;
pub use position::*;
pub use program::*;
pub use properties::*;
pub use questions::{plan, set, step, walk_steps};
pub use reference::*;
pub use tell::*;
pub use verbatim_windows_calls::failure::{AppFailure, FailureCode, NAMED, NotAFailure};

// The rest of these modules is named by its module alone.
pub use matcher::Matcher;
pub use plan::{Answers, Asks, Handle, Misread, NoPlace, Plan};
pub use read::{Cached, PropertyRead, PropertyReads, Reading, SetMismatch};
pub use set::{PropertySet, ReadAs, property_set, props};
pub use subject::{Earlier, Named, Slot, Subject, SubjectSeal};
