//! The messages between Core and its peers, the processes it asks
//! (`docs/design/rewrite/design.md`, "The protocol"): one set for each pair
//! and state (`docs/design/protocol.md`, change 3), the steps a batch is
//! made of, and the references to the objects they name.

pub mod batch;
pub mod end;
mod failure;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
mod identity;
pub mod ids;
pub mod message;
pub mod objects;
pub mod plan;
pub mod position;
mod program;
mod read;
pub mod set;
pub mod step;
pub mod tell;
pub mod window;

#[cfg(test)]
mod tests;

pub use failure::{
    AppFailure, Failure, FailureCode, NAMED, NoAnswer, NotAFailure, NotRead, StepFailed, Unanswered,
};
pub use identity::Identity;
pub use ids::{
    Anchor, Baseline, Id, IdRef, Keeper, NamesIds, Node, Object, PeerGeneration, Reference,
    SeenRef, Token, WorkerId,
};
pub use message::{
    Answer, Ask, Assignment, Backwards, Cancel, CancelReason, Follow, FromListener, FromOutpost,
    Handled, HeldView, ListenerAsk, ListenerResult, Outcome, OutpostAsk, OutpostResult,
    RequestNumber, Spent, Time, ToAssignedOutpost, ToListener, ToUnassignedOutpost, Worked,
    WorkedOverflows,
};
pub use objects::{
    FollowGroup, HeldIds, MsaaIds, PROBE_LIFE_US, Probe, ProviderAnswer, Relation, RuntimeId,
    probe_stands,
};
pub use plan::{Answers, Asks, Handle, Misread, NoPlace, Plan};
pub use position::{Counted, Position, WINDOW};
pub use program::{
    AppName, Executable, NodeWindow, NonEmpty, ProcessKey, ProcessRun, Program, ProgramOf,
    ServedBy, ThreadId,
};
pub use read::{PropertyRead, PropertyReads, Reading, SetMismatch};
pub use set::{PropertySet, property_set, props};
pub use tell::{Checked, ElementKey, Kept, MergeKey, Merged, Payload, Tell, Told};
