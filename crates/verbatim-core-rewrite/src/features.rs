//! The one list of what features add to Core
//! (`docs/design/rewrite/design.md`, "The features list"). No feature is
//! built yet: [`probe`] stands in their place.

pub mod announcement;
pub mod behaviours;
pub mod editable_text;
pub mod events;
pub mod probe;
pub mod tree_view;

use verbatim_model::FocusTextKind;
use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::{property_set, props};

use crate::core::Core;
use crate::machinery::commands::{self, Command};
use crate::machinery::cx::Cx;
use crate::machinery::focus;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::{events as handling, peers};

property_set! {
    /// What Core keeps of the focus and of each ancestor it enters, in the
    /// focus line. A feature that needs a property of the focus adds it
    /// here and to [`ControlRead`].
    pub struct FocusRead, FocusReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
    }
}

property_set! {
    /// What Core reads of a control as it enters the focus line, or as an
    /// event about it is made from a read: what is kept, [`FocusRead`], and
    /// what its behaviours are chosen from,
    /// [`ClassRead`](behaviours::ClassRead), which is not kept.
    pub struct ControlRead, ControlReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
        window_class: props::WindowClass,
        text_pattern: props::HasTextPattern,
    }
}

impl ControlRead {
    /// What is kept of it, and what its behaviours are chosen from.
    #[must_use]
    pub fn split(&self) -> (FocusRead, behaviours::ClassRead) {
        let kept = FocusRead::new(FocusReadFields {
            name: self.name().cloned(),
            role: self.role().copied(),
            value: self.value().cloned(),
            states: self.states().copied(),
            description: self.description().cloned(),
        });
        let class = behaviours::ClassRead::new(
            self.role().copied(),
            self.window_class().cloned(),
            self.text_pattern().copied(),
        );
        (kept, class)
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
    /// What a press comes to that runs no feature's command.
    Commands(commands::Job),
    /// An edit field's.
    EditableText(editable_text::Job),
}

impl Job {
    /// The command whose press this job is, `None` for a job that is no
    /// feature's command.
    pub(crate) const fn command(&self) -> Option<CommandName> {
        match self {
            Self::EditableText(job) => Some(job.pressed().command()),
            Self::Probe(job) => match job.pressed() {
                Some(pressed) => Some(pressed.command()),
                None => None,
            },
            Self::Peers(_) | Self::Focus(_) | Self::Event(_) | Self::Commands(_) => None,
        }
    }
}

/// A command's name: one variant per feature with commands, holding its own
/// script's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandName {
    /// An edit field's.
    EditableText(editable_text::Script),
    /// A test's or the simulator's.
    #[cfg(any(test, feature = "sim"))]
    Probe(u8),
}

/// Every feature's commands, in the order they are found within a layer:
/// the first in the source that applies wins.
pub const COMMANDS: &[&[Command]] = &[editable_text::COMMANDS];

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

/// What text the focus has, by which the hook holds caret keys: an edit
/// field's, by its behaviours, kept since its commit.
// TODO(port): a terminal's, with the terminal's behaviour.
#[must_use]
pub fn focus_text(core: &Core) -> FocusTextKind {
    match core.focus().composed() {
        Some(composed) if composed.edit().is_some() => FocusTextKind::Field,
        Some(_) | None => FocusTextKind::None,
    }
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

entries!(Peers, Focus, Event, Probe, Commands, EditableText);

/// The jobs that change each fact of each feature's record, by which the
/// simulator finds a value carried across a pump.
#[cfg(feature = "sim")]
pub(crate) fn disturbances() -> [Job; 1] {
    [probe::disturbance().into()]
}
