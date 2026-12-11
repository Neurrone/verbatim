//! The one list of what features add to Core
//! (`docs/design/rewrite/design.md`, "The features list"). The probe,
//! compiled only for the tests and the replay, is their stand-in for a
//! feature beside the built ones.

pub mod announcement;
pub mod behaviours;
pub mod editable_text;
pub mod events;
pub mod gui;
pub mod iaccessible;
pub mod own_program;
#[cfg(any(test, feature = "sim"))]
pub mod probe;
pub mod say_all;
pub mod uia;
pub mod window;

use verbatim_model::FocusTextKind;
use verbatim_protocol::peer::batch::Filters;
use verbatim_protocol::peer::{AppFailure, Identity, property_set, props};

use crate::core::Core;
use crate::machinery::commands::{self, Command};
use crate::machinery::cx::Cx;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::{applications, desktop, drain, events as handling, peers};

property_set! {
    /// What Core keeps of the focus and of each ancestor it enters, in the
    /// focus line, whatever its place; [`Placed`] holds what one place
    /// alone reads. A feature that needs a property of every entry adds it
    /// here, to [`ControlRead`] and to [`EnteredRead`].
    pub struct FocusRead, FocusReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
        position_in_set: props::PositionInSet,
        set_size: props::SetSize,
        is_content: props::IsContent,
        system_menu: props::SystemMenu,
    }
}

impl FocusRead {
    /// The same read, described as `description`: a dialog's text, which
    /// is its description (`features::announcement::dialog`).
    #[must_use]
    pub fn described(&self, description: String) -> Self {
        Self::new(FocusReadFields {
            name: self.name().map(<Option<&_>>::cloned),
            role: self.role().map(<Option<&_>>::copied),
            value: self.value().map(<Option<&_>>::cloned),
            states: self.states().map(<Option<&_>>::copied),
            description: Ok(Some(description)),
            position_in_set: self.position_in_set().map(<Option<&_>>::copied),
            set_size: self.set_size().map(<Option<&_>>::copied),
            is_content: self.is_content().map(<Option<&_>>::copied),
            system_menu: self.system_menu().map(<Option<&_>>::copied),
        })
    }
}

/// What the focus line keeps of a control beside its [`FocusRead`], by its
/// place: what that place's speech alone says. Made by a line read's split,
/// or [`Placed::TOLD`].
#[derive(Clone, PartialEq, Eq)]
pub struct Placed(Place);

impl std::fmt::Debug for Placed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// A [`Placed`]'s value, by its place.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// The focus, or a control read as one: its keyboard shortcut and its
    /// level.
    Focus {
        /// Its keyboard shortcut.
        keyboard_shortcut: Result<Option<String>, AppFailure>,
        /// Its level.
        level: Result<Option<u32>, AppFailure>,
    },
    /// An entered ancestor, whose speech says no level and no shortcut but a
    /// list's (`speech/speech.py` 969 to 976): a list's shortcut, none for
    /// another role's, and no level (`docs/design/live-focus.md`, section
    /// 13.6).
    Entered {
        /// Its keyboard shortcut when it is a list, else none.
        list_shortcut: Result<Option<String>, AppFailure>,
    },
    /// A control off the line that a tell is about: only what the tell
    /// carries is known of it, neither a shortcut nor a level.
    Told,
}

impl Placed {
    /// A control off the line that a tell is about.
    pub const TOLD: Self = Self(Place::Told);

    /// The keyboard shortcut read, none for a place that reads none.
    #[must_use]
    pub fn shortcut(&self) -> Option<&String> {
        match &self.0 {
            Place::Focus {
                keyboard_shortcut: read,
                ..
            }
            | Place::Entered {
                list_shortcut: read,
            } => read.as_ref().ok().and_then(Option::as_ref),
            Place::Told => None,
        }
    }

    /// The level read, none for a place that reads none.
    #[must_use]
    pub fn level(&self) -> Option<u32> {
        match &self.0 {
            Place::Focus { level, .. } => level.as_ref().ok().copied().flatten(),
            Place::Entered { .. } | Place::Told => None,
        }
    }
}

/// A read a control of the focus line is made from: [`ControlRead`] for the
/// focus, [`EnteredRead`] for an ancestor.
pub trait LineRead: verbatim_protocol::peer::PropertySet {
    /// What is kept of it, by its place, and what its behaviours are chosen
    /// from, with the `identity` it was read with.
    fn split(&self, identity: Option<&Identity>) -> (FocusRead, Placed, behaviours::ClassRead);
}

property_set! {
    /// What Core reads of each ancestor a focus's line walks: what an
    /// entered ancestor's speech, its presentation, its behaviours and the
    /// control report read, with a list's shortcut alone of the shortcuts
    /// (`docs/design/live-focus.md`, section 13.6).
    pub struct EnteredRead, EnteredReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
        list_shortcut: props::ListShortcut,
        position_in_set: props::PositionInSet,
        set_size: props::SetSize,
        is_content: props::IsContent,
        system_menu: props::SystemMenu,
        window_class: props::WindowClass,
        text_pattern: props::HasTextPattern,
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
        keyboard_shortcut: props::KeyboardShortcut,
        position_in_set: props::PositionInSet,
        set_size: props::SetSize,
        level: props::Level,
        is_content: props::IsContent,
        system_menu: props::SystemMenu,
        window_class: props::WindowClass,
        text_pattern: props::HasTextPattern,
        class_name: props::ClassName,
        automation_id: props::AutomationId,
        client_children: props::ClientChildCount,
    }
}

property_set! {
    /// What a UI Automation focus's caret target is judged from, which
    /// every path that queues one reads: a focus's tell caches all but the
    /// window's class, which its window's facts give, and the object with
    /// the focus reads them as part of its [`CandidateRead`].
    pub struct CaretRead, CaretReadFields {
        role: props::Role,
        class_name: props::ClassName,
        automation_id: props::AutomationId,
        text_pattern: props::HasTextPattern,
        window_class: props::WindowClass,
    }
}

property_set! {
    /// What a candidate's judgements read before it is queued, its
    /// ancestors read at its job's turn (`docs/design/live-focus.md`,
    /// section 13.2): the role (a menu start's test, the queued focus's
    /// role), the states (`shouldAllowIAccessibleFocusEvent`) and the
    /// caret target's set.
    pub struct CandidateRead, CandidateReadFields {
        role: props::Role,
        states: props::States,
        class_name: props::ClassName,
        automation_id: props::AutomationId,
        text_pattern: props::HasTextPattern,
        window_class: props::WindowClass,
    }
}

impl CandidateRead {
    /// What its caret target is judged from.
    #[must_use]
    pub fn caret(&self) -> CaretRead {
        CaretRead::new(CaretReadFields {
            role: self.role().map(<Option<&_>>::copied),
            class_name: self.class_name().map(<Option<&_>>::cloned),
            automation_id: self.automation_id().map(<Option<&_>>::cloned),
            text_pattern: self.text_pattern().map(<Option<&_>>::copied),
            window_class: self.window_class().map(<Option<&_>>::cloned),
        })
    }
}

/// What is kept of a line read `$read`, as it was read, a failure with it,
/// so that a later rule could tell it from none, then what its behaviours
/// are chosen from, with the `identity` it was read with.
macro_rules! kept {
    ($read:expr, $identity:expr) => {
        (
            FocusRead::new(FocusReadFields {
                name: $read.name().map(<Option<&_>>::cloned),
                role: $read.role().map(<Option<&_>>::copied),
                value: $read.value().map(<Option<&_>>::cloned),
                states: $read.states().map(<Option<&_>>::copied),
                description: $read.description().map(<Option<&_>>::cloned),
                position_in_set: $read.position_in_set().map(<Option<&_>>::copied),
                set_size: $read.set_size().map(<Option<&_>>::copied),
                is_content: $read.is_content().map(<Option<&_>>::copied),
                system_menu: $read.system_menu().map(<Option<&_>>::copied),
            }),
            behaviours::ClassRead::new(
                $read.role().or_empty().copied(),
                $read.window_class().or_empty().cloned(),
                $read.text_pattern().or_empty().copied(),
                $identity.and_then(Identity::msaa_ids),
            ),
        )
    };
}

impl LineRead for ControlRead {
    fn split(&self, identity: Option<&Identity>) -> (FocusRead, Placed, behaviours::ClassRead) {
        let (kept, class) = kept!(self, identity);
        // Only the focus's count is read: a generic client has no children,
        // so it is never an entered ancestor (`docs/design/live-focus.md`,
        // section 13.7).
        let class = class.with_client_children(self.client_children().or_empty().copied());
        let placed = Placed(Place::Focus {
            keyboard_shortcut: self.keyboard_shortcut().map(<Option<&_>>::cloned),
            level: self.level().map(<Option<&_>>::copied),
        });
        (kept, placed, class)
    }
}

impl LineRead for EnteredRead {
    fn split(&self, identity: Option<&Identity>) -> (FocusRead, Placed, behaviours::ClassRead) {
        let (kept, class) = kept!(self, identity);
        let placed = Placed(Place::Entered {
            list_shortcut: self.list_shortcut().map(<Option<&_>>::cloned),
        });
        (kept, placed, class)
    }
}

/// The place of each late result about the focus, one per purpose, which the
/// next commit of another control drops (`Cx::call_focus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FocusSlot {
    /// The probe's.
    #[cfg(any(test, feature = "sim"))]
    Probe,
    /// The fake focus's read of the object with the focus, which any commit
    /// makes needless, as NVDA's `_fakeFocus` returns when the focus object
    /// is another (`IAccessibleHandler/__init__.py` 992 to 994; Dickson,
    /// 2026-12-10).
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
#[derive(Debug)]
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
    /// A probe's.
    #[cfg(any(test, feature = "sim"))]
    Probe(probe::Job),
    /// What a press comes to that runs no feature's command.
    Commands(commands::Job),
    /// An edit field's.
    EditableText(editable_text::Job),
    /// Verbatim's own windows'.
    Gui(gui::Job),
    /// The pump job.
    Pump(drain::Job),
    /// A desktop switch's, and the return's.
    Desktop(desktop::Job),
}

impl Job {
    /// Whether it is Core's own bookkeeping of its peers and their programs,
    /// or a focus's, which asks at once as any focus does.
    pub(crate) const fn is_bookkeeping(&self) -> bool {
        match self {
            Self::Peers(_) | Self::Applications(_) | Self::Focus(_) => true,
            #[cfg(any(test, feature = "sim"))]
            Self::Probe(_) => false,
            Self::Event(_)
            | Self::Commands(_)
            | Self::EditableText(_)
            | Self::Gui(_)
            | Self::Pump(_)
            | Self::Desktop(_) => false,
        }
    }

    /// The command whose press this job is, `None` for a job that is no
    /// feature's command.
    pub(crate) const fn command(&self) -> Option<CommandName> {
        match self {
            Self::EditableText(job) => Some(job.pressed().command()),
            Self::Gui(job) => Some(job.pressed().command()),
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
            | Self::Commands(_) => None,
        }
    }
}

/// A command's name: one variant per feature with commands, holding its own
/// script's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandName {
    /// An edit field's.
    EditableText(editable_text::Script),
    /// Verbatim's own windows'.
    Gui(gui::Script),
    /// A test's or a replay's.
    #[cfg(any(test, feature = "sim"))]
    Probe(u8),
}

/// Every feature's commands, in the order they are found within a layer:
/// the first in the source that applies wins.
pub const COMMANDS: &[&[Command]] = &[editable_text::COMMANDS, gui::COMMANDS];

/// The features' records.
#[derive(Debug, Default)]
pub struct Features {
    /// The announcement's record.
    pub announcement: announcement::Announcement,
    /// Say-all's record.
    pub say_all: say_all::SayAll,
    /// The probe's record.
    #[cfg(any(test, feature = "sim"))]
    pub probe: probe::Probe,
}

impl Features {
    /// What the listener tells Core of: the probe's filters, in the tests
    /// and the replay; nothing else yet.
    // TODO(port): each kind of event a list has a handler for, but for the
    // processes the settings ignore. Deriving the kinds from the lists makes
    // the listener hear changes across the desktop whose reads the
    // recordings do not hold yet, so it waits for new recordings, which are
    // paused until replay is exact.
    #[cfg_attr(
        not(any(test, feature = "sim")),
        expect(clippy::unused_self, reason = "the probe's record is the only one yet")
    )]
    pub(crate) fn filters(&self) -> Filters {
        #[cfg(any(test, feature = "sim"))]
        {
            self.probe.filters().clone()
        }
        #[cfg(not(any(test, feature = "sim")))]
        {
            Filters::default()
        }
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
    ($($(#[$attr:meta])* $feature:ident),+ $(,)?) => {
        impl Entry for Job {
            fn name(&self) -> &'static str {
                match self { $( $(#[$attr])* Self::$feature(job) => job.name(), )+ }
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
    Gui,
    Pump,
    Desktop
);
