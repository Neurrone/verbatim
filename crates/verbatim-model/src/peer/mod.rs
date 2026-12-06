//! The messages between Core and its peers, the processes it asks
//! (`docs/design/rewrite/design.md`, "The protocol"): three kinds Core
//! sends, one it receives, the steps a batch is made of, and the references
//! to the objects they name.

pub mod batch;
mod failure;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
mod identity;
pub mod ids;
pub mod message;
pub mod plan;
pub mod position;
pub mod set;
pub mod step;
pub mod tell;

#[cfg(test)]
mod tests;

pub use failure::{NotRead, StepFailed, Unanswered};
pub use identity::Identity;
pub use ids::{
    Anchor, Baseline, Id, IdRef, Keeper, NamesIds, Node, Object, PeerGeneration, Reference,
    SeenRef, Token,
};
pub use message::{
    AbortedBy, Answer, Ask, Asked, Bound, Cancel, CancelReason, EndReason, Handled, HeldView, Item,
    ItemSeq, Outcome, Part, ProcessKey, Program, Refusal, RequestNumber, Role, Running, Time,
    ToPeer,
};
pub use plan::{AfterKey, Answers, Asks, Handle, Misread, Plan};
pub use position::{Counted, Fate, Position, WINDOW};
pub use set::{PropertySet, property_set, props};
pub use tell::{Checked, Kept, MergeKey, Merged, Tell, Told};
