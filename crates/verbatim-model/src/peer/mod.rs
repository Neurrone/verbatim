//! The messages between Core and its peers, the processes it asks
//! (`docs/design/rewrite/design.md`, "The protocol"): three kinds Core
//! sends, one it receives, the steps a batch is made of, and the ids of the
//! objects they name.

pub mod batch;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod ids;
pub mod message;
pub mod plan;
pub mod position;
pub mod set;
pub mod step;
pub mod tell;

#[cfg(test)]
mod tests;

pub use ids::{
    Anchor, Baseline, Id, IdKind, IdName, IdPlace, IdRef, Kind, Minted, NamesIds, NamesPlaces,
    Node, PeerGeneration, SeenId, SeenPlace, Token,
};
pub use message::{
    AbortedBy, Answer, Ask, Asked, Bound, Cancel, CancelReason, EndReason, Handled, HeldView, Item,
    ItemSeq, Outcome, Part, ProcessKey, Refusal, RequestNumber, Role, Time, ToPeer,
};
pub use plan::{Answers, Asks, EndsAt, Handle, Misread, OneShot, Plan, StepMiss, Unanswered};
pub use position::{Counted, Fate, Position, WINDOW};
pub use set::{PropertySet, property_set, props};
pub use tell::{Checked, MergeKey, Merged, Tell, Told};
