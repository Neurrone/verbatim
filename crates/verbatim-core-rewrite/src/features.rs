//! The one list of what features add to Core
//! (`docs/design/rewrite/design.md`, "The features list"). No feature is
//! built yet: [`probe`] stands in their place.

pub mod probe;

use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::{property_set, props};
use verbatim_model::{FocusTextKind, GestureId};

use crate::core::Core;
use crate::machinery::cx::Cx;
use crate::machinery::event::Event;
use crate::machinery::failure::GaveUp;
use crate::machinery::focus::{self, Entered, FocusEvent, Gained};
use crate::machinery::peers;
use crate::machinery::queue::{Entry, Running};

property_set! {
    /// What Core reads of the focus and of each ancestor it enters, kept in
    /// the focus line. A feature that needs a property of the focus adds it
    /// here.
    pub struct FocusRead, FocusReadFields { name: props::Name, role: props::Role }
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

/// The reaction to an ancestor the focus entered, NVDA's
/// `event_focusEntered`. Core calls it inside its focus job, for each ancestor
/// entered, outermost first, before [`gained`]. A feature that speaks for an
/// ancestor adds its line here.
///
/// # Errors
///
/// A failure the feature gave up for, which is logged; the next reaction runs.
#[expect(
    clippy::unused_async,
    reason = "a feature's reaction waits; the probe's does not"
)]
pub async fn entered(cx: &mut Cx, ancestor: &Entered) -> Result<(), GaveUp> {
    probe::entered(cx, ancestor);
    Ok(())
}

/// The reaction to the focus committed, NVDA's `event_gainFocus`. Core calls
/// it inside its focus job, after the commit and [`entered`]. A feature that
/// speaks for the focus adds its line here.
///
/// # Errors
///
/// A failure the feature gave up for, which is logged.
#[expect(
    clippy::unused_async,
    reason = "a feature's reaction waits; the probe's does not"
)]
pub async fn gained(cx: &mut Cx, focus: &Gained) -> Result<(), GaveUp> {
    probe::gained(cx, focus);
    Ok(())
}

/// The job of an item of the focus's watch; `None` for one no feature takes.
/// The item is about the commit whose watch told it, and the commit of another
/// focus removes it from the line.
#[must_use]
pub fn focus_told(event: FocusEvent) -> Option<Job> {
    Some(Job::Probe(probe::focus_told(event)))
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

entries!(Peers, Focus, Probe);

/// The jobs that change each fact of each feature's record, by which the
/// simulator finds a value carried across a pump.
#[cfg(feature = "sim")]
pub(crate) fn disturbances() -> [Job; 1] {
    [probe::disturbance().into()]
}

/// The job of an event of the desktop's follow but a UI Automation focus,
/// which is Core's own; `None` for one no feature takes.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a feature that takes no event of a kind gives `None`; the probe takes each"
)]
pub(crate) fn told(event: Event) -> Option<Job> {
    Some(Job::Probe(probe::told(event)))
}
