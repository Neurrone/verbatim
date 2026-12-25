//! The messages between Core and its peers, the processes it asks
//! (ADR 0007, "The rewrite", "How Core asks the readers"): one set for each pair
//! and state, the steps a batch is
//! made of, and the references to the objects they name.

pub mod batch;
pub mod condition;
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
pub mod plan;
pub mod position;
mod program;
pub mod properties;
mod read;
pub mod recording;
pub mod reference;
mod rules;
pub mod set;
pub mod step;
pub mod subject;
pub mod tell;
mod text_answers;
pub mod walk;
pub mod walk_answers;
pub mod walk_steps;
pub mod window;

#[cfg(test)]
mod tests;

pub use failure::{Failure, NoAnswer, NotRead, StepFailed, Unanswered};
pub use identity::Identity;
pub use ids::{Id, Keeper, NamesIds, PeerGeneration, SeenRef, UndecodedFrame, WorkerId};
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
pub use read::{Cached, PropertyRead, PropertyReads, Reading, SetMismatch};
pub use reference::{
    ActionNodeRef, Addressed, Anchor, Baseline, CoreRef, FormattedTextNodeRef, HeldObjects,
    Holding, Ia2Node, IntoCore, KeptRef, MsaaNodeRef, NodeRef, Object, PlainMsaaNode, PlainWindow,
    ReaderActionNodeRef, ReaderFormattedTextNodeRef, ReaderMsaaNodeRef, ReaderNodeRef, ReaderRef,
    ReaderTextNodeRef, Reference, RestoredObject, RestoredObjects, Taken, TextNodeRef, Token,
    UiaNode,
};
pub use set::{PropertySet, property_set, props};
pub use subject::{Earlier, Named, Slot, Subject, SubjectSeal};
pub use tell::{
    Changed, Checked, EventKind, EventThread, HungTell, Kept, ListenerTell, Merge, MergeKey,
    Merged, OutpostTell, PropertyChange, ReaderChecked, ReaderKept, ReaderOutpostTell,
    ReaderTerminalTell, ReaderTold, ReaderUiaFocusTell, ReaderUiaTell, StateBy, Teller,
    TerminalTell, Told, UiaEvent, UiaFocusTell, UiaTell, WinEvent, WinEventTell, WrongChange,
};
pub use verbatim_windows_calls::failure::{AppFailure, FailureCode, NAMED, NotAFailure};
