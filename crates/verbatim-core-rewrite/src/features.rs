//! The one list of what features add to Core
//! (`docs/design/rewrite/design.md`, "The features list"). No feature is
//! built yet: [`probe`] stands in their place.

pub mod announcement;
pub mod events;
pub mod probe;

use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::{property_set, props};
use verbatim_model::{FocusTextKind, GestureId};

use crate::core::Core;
use crate::machinery::cx::Cx;
use crate::machinery::focus;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::{events as handling, peers};

property_set! {
    /// What Core reads of the focus and of each ancestor it enters, kept in
    /// the focus line. A feature that needs a property of the focus adds it
    /// here.
    pub struct FocusRead, FocusReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
    }
}

/// The place of each late result about the focus, one per purpose, which the
/// next commit of another control drops (`Cx::call_focus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FocusSlot {
    /// The probe's.
    Probe,
}

/// A job to queue.
#[derive(Debug)]
#[must_use]
pub enum Job {
    /// What becomes of a peer.
    Peers(peers::Job),
    /// What a UI Automation focus becomes.
    Focus(focus::Job),
    /// What any other event a reader tells becomes.
    Event(handling::Job),
    /// A probe's.
    Probe(probe::Job),
}

/// The features' records.
#[derive(Debug, Default)]
pub struct Features {
    /// The probe's record.
    pub probe: probe::Probe,
}

impl Features {
    /// What the listener tells Core of: each kind of event a feature wants,
    /// but for the processes the settings ignore, whose place the probe's take.
    /// It names every record, so that a new one is not forgotten here.
    pub(crate) fn filters(&self) -> Filters {
        let Self { probe } = self;
        probe.filters().clone()
    }
}

/// What text the focus has, by which the hook holds caret keys. A feature with
/// such text adds its line here.
#[must_use]
pub fn focus_text(_core: &Core) -> FocusTextKind {
    FocusTextKind::None
}

/// The job that `gesture` queues. Presses are counted as it runs, so this takes
/// no count. A feature
/// with a command adds its line here.
///
/// It is called as the key is pressed. A caret key's job acts on the control
/// that has the focus then, though the focus may have moved by its turn, so it
/// takes that control's handle from `core.focus()` (Dickson, 2026-11-13). A
/// global command finds its object when it runs.
#[must_use]
pub fn command(_core: &Core, _gesture: &GestureId) -> Option<Job> {
    None
}

/// Implements [`Entry`] for [`Job`] by each variant's own.
macro_rules! entries {
    ($($feature:ident),+ $(,)?) => {
        impl Entry for Job {
            fn name(&self) -> &'static str {
                match self { $( Self::$feature(job) => job.name(), )+ }
            }

            fn run(self, cx: Cx) -> Running {
                match self { $( Self::$feature(job) => job.run(cx), )+ }
            }
        }
    };
}

entries!(Peers, Focus, Event, Probe);

/// The jobs that change each fact of each feature's record, by which the
/// simulator finds a value carried across a pump.
#[cfg(feature = "sim")]
pub(crate) fn disturbances() -> [Job; 1] {
    [probe::disturbance().into()]
}
