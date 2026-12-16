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
pub mod matcher;
pub mod message;
pub mod plan;
pub mod position;
mod program;
pub mod properties;
mod read;
pub mod set;
pub mod step;
pub mod subject;
pub mod tell;
pub mod window;

#[cfg(test)]
mod tests;

pub use failure::{Failure, NoAnswer, NotRead, StepFailed, Unanswered};
pub use identity::Identity;
pub use ids::{
    ActionNodeRef, AnchorRef, BaselineRef, Ia2NodeRef, Id, Keeper, MsaaNodeRef, NamesIds, NodeRef,
    Object, PeerGeneration, PlainMsaaNodeRef, Reference, SeenRef, Sent, TextNodeRef, TokenRef,
    UiaNodeRef, WindowNodeRef, WorkerId,
};
pub use matcher::Matcher;
pub use message::{
    Answer, Ask, Assignment, Backwards, Cancel, CancelReason, Follow, FromListener, FromOutpost,
    Handled, HeldView, ListenerAsk, ListenerResult, Outcome, OutpostAsk, OutpostResult,
    RequestNumber, Spent, Time, ToAssignedOutpost, ToListener, ToUnassignedOutpost, Worked,
    WorkedOverflows,
};
pub use plan::{Answers, Asks, Handle, Misread, NoPlace, Plan};
pub use position::{Counted, Position, WINDOW};
pub use program::{
    AppName, Executable, NodeWindow, NonEmpty, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy,
};
pub use properties::{
    CachedId, CommonProperty, Ia2Property, MsaaProperty, NodeApi, NotOfApi, ReadSet, UiaProperty,
};
pub use read::{PropertyRead, PropertyReads, Reading, SetMismatch};
pub use set::{PropertySet, property_set, props};
pub use subject::{Earlier, Named, Slot, Subject, SubjectSeal};
pub use tell::{
    Checked, EventKind, EventThread, HungTell, Kept, ListenerTell, Merge, MergeKey, Merged,
    OutpostTell, PropertyChange, Teller, TerminalTell, Told, UiaEvent, UiaFocusTell, UiaTell,
    WinEvent, WinEventTell,
};
pub use verbatim_windows_calls::failure::{AppFailure, FailureCode, NAMED, NotAFailure};
