//! The one list of what features add to Core
//! (ADR 0007, "The rewrite", "How the source is organized"). The probe,
//! compiled only for the tests and the replay, is their stand-in for a
//! feature beside the built ones.

pub mod announcement;
pub mod editable_text;
pub mod events;
pub mod gui;
pub mod own_program;
#[cfg(any(test, feature = "sim"))]
pub mod probe;
pub mod progress_bar;
mod reads;
pub mod review;
pub mod say_all;
pub mod speech_commands;
pub mod synth_settings_ring;

use verbatim_model::FocusTextKind;

use crate::core::Core;
use crate::machinery::commands_and_events::commands::{self, Command};
use crate::machinery::commands_and_events::{events as handling, message, msaa_events};
use crate::machinery::cx::Cx;
use crate::machinery::focus;
use crate::machinery::focus::desktop;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::reducer::peers;
use crate::machinery::reducer::started::About;
use crate::machinery::settings_apps_and_rules::{applications, rules};
use crate::settings::{dialog, speech};

pub(crate) use reads::{AncestryRead, FailedReads, role_kept};
pub use reads::{
    CandidateRead, CandidateReadFields, CellRead, CellReadFields, CellSpan, ControlRead,
    ControlReadFields, DescriptionRead, DescriptionReadFields, EnteredRead, EnteredReadFields,
    FocusAloneRead, FocusAloneReadFields, FocusRead, FocusReadFields, FocusedRead, NameRead,
    NameReadFields, ParentRead, ParentReadFields, Placed, SelectionRead, SelectionReadFields,
    StatesRead, StatesReadFields, TextControl, TextControlFields, ValueRead, ValueReadFields,
};

/// The place of each late result about the focus, one per purpose, which the
/// next commit of another control drops (`Cx::call_focus`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum FocusSlot {
    /// The probe's.
    #[cfg(any(test, feature = "sim"))]
    Probe,
    /// The fake focus's read of the object with the focus, which any commit
    /// makes needless, as NVDA's `_fakeFocus` returns when the focus object
    /// is another (`IAccessibleHandler/__init__.py` 992 to 994).
    FakeFocus,
}

impl FocusSlot {
    /// Whether a commit of the same control keeps it.
    #[must_use]
    pub const fn outlives_a_repeat(self) -> bool {
        match self {
            #[cfg(any(test, feature = "sim"))]
            Self::Probe => true,
            Self::FakeFocus => false,
        }
    }
}

/// A job to queue.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[must_use]
pub enum Job {
    /// What becomes of a peer.
    Peers(peers::Job),
    /// What the listener told of a process.
    Applications(applications::Job),
    /// What a UI Automation focus becomes.
    Focus(focus::Job),
    /// What any other event a reader tells becomes.
    Event(handling::Job),
    /// A probe's, which runs a closure, so has no saved form.
    #[cfg(any(test, feature = "sim"))]
    #[serde(skip)]
    Probe(probe::Job),
    /// What a press comes to that runs no command bound to a control.
    Commands(commands::Job),
    /// An edit field's.
    EditableText(editable_text::Job),
    /// The pump job.
    Pump(msaa_events::Job),
    /// A desktop switch's, and the return's.
    Desktop(desktop::Job),
    /// A message Core's shell has said.
    Message(message::Job),
    /// The files of the rules as a reload read them, which have no saved form:
    /// Core is not quiet while a reload is under way.
    #[serde(skip)]
    Rules(rules::reload::Job),
    /// Speech's answer to a changed setting.
    SpeechAnswered(speech::Job),
    /// What the settings dialog says.
    Dialog(dialog::Job),
}

impl Job {
    /// Whether it is Core's own bookkeeping of its peers and their programs,
    /// or a focus's, which asks at once as any focus does.
    pub(crate) const fn is_bookkeeping(&self) -> bool {
        match self {
            Self::Peers(_) | Self::Applications(_) | Self::Focus(_) | Self::Rules(_) => true,
            #[cfg(any(test, feature = "sim"))]
            Self::Probe(_) => false,
            Self::Event(_)
            | Self::Commands(_)
            | Self::EditableText(_)
            | Self::Pump(_)
            | Self::Desktop(_)
            | Self::Message(_)
            | Self::SpeechAnswered(_)
            | Self::Dialog(_) => false,
        }
    }

    /// The command whose press this job is, `None` for a job that is no
    /// feature's command.
    pub(crate) const fn command(&self) -> Option<CommandName> {
        match self {
            Self::EditableText(job) => Some(job.pressed().command()),
            Self::Commands(job) => job.command(),
            #[cfg(any(test, feature = "sim"))]
            Self::Probe(job) => match job.pressed() {
                Some(pressed) => Some(pressed.command()),
                None => None,
            },
            Self::Peers(_)
            | Self::Applications(_)
            | Self::Focus(_)
            | Self::Event(_)
            | Self::Pump(_)
            | Self::Desktop(_)
            | Self::Message(_)
            | Self::Rules(_)
            | Self::SpeechAnswered(_)
            | Self::Dialog(_) => None,
        }
    }
}

/// A command's name: one variant per feature with commands, holding its own
/// script's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CommandName {
    /// An edit field's.
    EditableText(editable_text::Script),
    /// Verbatim's own windows'.
    Gui(gui::Script),
    /// The navigator's.
    Navigator(review::navigator::Script),
    /// Those of speech settings that take effect in Core.
    Speech(speech_commands::Script),
    /// The synthesizer settings ring's.
    SynthSettingsRing(synth_settings_ring::Script),
    /// A test's or a replay's.
    #[cfg(any(test, feature = "sim"))]
    Probe(u8),
}

#[cfg(test)]
impl CommandName {
    /// How its keys stand to NVDA's, which `tests::nvda` checks. A command that
    /// says nothing does not compile.
    pub(crate) const fn nvda(self) -> verbatim_settings::nvda::Against {
        match self {
            Self::EditableText(script) => script.nvda(),
            Self::Gui(script) => script.nvda(),
            Self::Navigator(script) => script.nvda(),
            Self::Speech(script) => script.nvda(),
            Self::SynthSettingsRing(script) => script.nvda(),
            Self::Probe(_) => verbatim_settings::nvda::Against::Own,
        }
    }
}

/// Every feature's commands, in the order they are found within a layer:
/// the first in the source that applies wins.
pub const COMMANDS: &[&[Command]] = &[
    editable_text::COMMANDS,
    gui::COMMANDS,
    review::navigator::COMMANDS,
    speech_commands::COMMANDS,
    synth_settings_ring::COMMANDS,
];

/// The features' records.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Features {
    /// The announcement's record.
    pub announcement: announcement::Announcement,
    /// Say-all's record.
    pub say_all: say_all::SayAll,
    /// The synthesizer settings ring's record.
    pub synth_settings_ring: synth_settings_ring::SynthSettingsRing,
    /// The probe's record.
    #[cfg(any(test, feature = "sim"))]
    pub probe: probe::Probe,
}

/// What text the focus has, by which the hook holds caret keys: an edit
/// field's, by its behaviours, kept since its commit, while its node is
/// watched or is looked for by its caret keys. It is read by
/// [`FocusView::caret_focus`](crate::FocusView::caret_focus), as
/// the caret job's is, so a key is held exactly when a caret press can
/// make a caret job (Claude, 2026-12-18).
// TODO(port): a terminal's, with the terminal's behaviour.
#[must_use]
pub fn focus_text(core: &Core) -> FocusTextKind {
    if core.focus().caret_focus().is_none() {
        return FocusTextKind::None;
    }
    match core.focus().focused() {
        Some(focus) if focus.is_edit_field() => FocusTextKind::Field,
        Some(_) | None => FocusTextKind::None,
    }
}

/// Implements [`Entry`] for [`Job`] by each variant's own.
macro_rules! entries {
    ($($(#[$attr:meta])* $feature:ident),+ $(,)?) => {
        impl Entry for Job {
            fn name(&self) -> &'static str {
                match self { $( $(#[$attr])* Self::$feature(job) => job.name(), )+ }
            }

            fn about(&self) -> About {
                match self { $( $(#[$attr])* Self::$feature(job) => job.about(), )+ }
            }

            fn run(self, cx: Cx) -> Running {
                match self { $( $(#[$attr])* Self::$feature(job) => job.run(cx), )+ }
            }
        }
    };
}

entries!(
    Peers,
    Applications,
    Focus,
    Event,
    #[cfg(any(test, feature = "sim"))]
    Probe,
    Commands,
    EditableText,
    Pump,
    Message,
    Rules,
    SpeechAnswered,
    Dialog,
    Desktop
);
