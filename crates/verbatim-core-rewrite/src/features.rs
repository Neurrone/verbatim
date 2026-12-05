//! The one list of what features add to Core
//! (`docs/design/rewrite/design.md`, "The features list"). No feature is
//! built yet: [`probe`] stands in their place.

pub mod probe;

use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::{IdRef, Item, Node};
use verbatim_model::{FocusTextKind, GestureId};

use crate::core::Core;
use crate::machinery::cx::Cx;
use crate::machinery::peers;
use crate::machinery::queue::{Entry, Running};

/// A job to queue.
#[derive(Debug)]
#[must_use]
pub enum Job {
    /// What becomes of a peer.
    Peers(peers::Job),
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
    /// The announced focus.
    pub(crate) fn focus(&self) -> Option<&IdRef<Node>> {
        self.probe.node()
    }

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
/// takes that control from `core` (Dickson, 2026-11-13). A global command finds
/// its object when it runs.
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

entries!(Peers, Probe);

/// The jobs that change each fact of each feature's record, by which the
/// simulator finds a value carried across a pump.
#[cfg(feature = "sim")]
pub(crate) fn disturbances() -> [Job; 1] {
    [probe::disturbance().into()]
}

/// The job of an item of the desktop's watch; `None` for one no feature takes.
pub(crate) fn told(item: Item) -> Option<Job> {
    match item {
        Item::Event(tell) => Some(Job::Probe(probe::told(*tell))),
        _ => None,
    }
}
