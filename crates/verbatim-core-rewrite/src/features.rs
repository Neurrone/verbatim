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
pub mod say_all;

use verbatim_model::FocusTextKind;
use verbatim_protocol::peer::set::{PropertyId, PropertyReads, SetMismatch};
use verbatim_protocol::peer::{
    AppFailure, EventKind, Failure, Identity, NodeApi, PropertySet, StepFailed, property_set, props,
};

use crate::core::Core;
use crate::machinery::commands::{self, Command};
use crate::machinery::cx::Cx;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::started::StartedPlace;
use crate::machinery::{applications, desktop, drain, events as handling, message, peers};
use crate::objects::{behaviours, uia};

property_set! {
    /// What Core keeps of the focus and of each ancestor it enters, in the
    /// focus ancestry, whatever its place; [`Placed`] holds what one place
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
        automation_id: props::AutomationId,
        ia2_attributes: props::Ia2Attributes,
    }
}

impl FocusRead {
    /// A copy of what was read, to change.
    pub(crate) fn copied(&self) -> FocusReadFields {
        FocusReadFields {
            name: self.name().map(<Option<&_>>::cloned),
            role: self.role().map(<Option<&_>>::copied),
            value: self.value().map(<Option<&_>>::cloned),
            states: self.states().map(<Option<&_>>::copied),
            description: self.description().map(<Option<&_>>::cloned),
            position_in_set: self.position_in_set().map(<Option<&_>>::copied),
            set_size: self.set_size().map(<Option<&_>>::copied),
            is_content: self.is_content().map(<Option<&_>>::copied),
            system_menu: self.system_menu().map(<Option<&_>>::copied),
            automation_id: self.automation_id().map(<Option<&_>>::cloned),
            ia2_attributes: self.ia2_attributes().map(<Option<&_>>::cloned),
        }
    }

    /// The same read, described as `description`: a dialog's text, which
    /// is its description (`features::announcement::dialog`).
    #[must_use]
    pub fn described(&self, description: String) -> Self {
        Self::new(FocusReadFields {
            description: Ok(Some(description)),
            ..self.copied()
        })
    }
}

/// What the focus ancestry keeps of a control beside its [`FocusRead`], by its
/// place: what that place's speech alone says. Made by an ancestry read's
/// split, or [`Placed::TOLD`].
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Placed(Place);

impl std::fmt::Debug for Placed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// A [`Placed`]'s value, by its place.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    /// another role's, and no level.
    Entered {
        /// Its keyboard shortcut when it is a list, else none.
        list_shortcut: Result<Option<String>, AppFailure>,
    },
    /// A control off the ancestry that a tell is about: only what the tell
    /// carries is known of it, neither a shortcut nor a level.
    Told,
}

impl Placed {
    /// A control off the ancestry that a tell is about.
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

/// A read a control of the focus ancestry is made from: [`FocusedRead`] for the
/// focus, [`ControlRead`] for an event's object, [`EnteredRead`] for an ancestor.
pub trait AncestryRead: verbatim_protocol::peer::PropertySet {
    /// What is kept of it, by its place, and what its behaviours are chosen
    /// from, with the `identity` it was read with and the `api` its node was
    /// read through.
    fn split(
        &self,
        identity: Option<&Identity>,
        api: NodeApi,
    ) -> (FocusRead, Placed, behaviours::ClassRead);

    /// How many rows and columns the control spans as a table's cell: one for
    /// a cell that gives none, as NVDA says it
    /// (`NVDAObjects/UIA/__init__.py` 2252 to 2256 and 2289 to 2293).
    fn cell_span(&self) -> CellSpan;

    /// Whether the control is a table's cell, with a row and a column.
    fn is_cell(&self) -> bool;
}

/// How many rows and columns a table's cell spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSpan {
    rows: u32,
    columns: u32,
}

impl CellSpan {
    /// How many rows.
    #[must_use]
    pub const fn rows(self) -> u32 {
        self.rows
    }

    /// How many columns.
    #[must_use]
    pub const fn columns(self) -> u32 {
        self.columns
    }
}

property_set! {
    /// What Core reads of each ancestor a focus's ancestry walks: what an
    /// entered ancestor's speech, its presentation, its behaviours and the
    /// control report read, with a list's shortcut alone of the shortcuts, and
    /// what the rules of extensions tell a control apart by, all asked from the
    /// first, since a property added later changes every recorded request
    /// (Claude, 2026-12-25). What a web page's element says of itself is read
    /// too, by which NVDA says a landmark, an author's role, the current item,
    /// a placeholder and "clickable" (`NVDAObjects/UIA/web.py` 361 to 427).
    // TODO(port): these are said once web pages are built.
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
        class_name: props::ClassName,
        automation_id: props::AutomationId,
        cell: props::Cell,
        row_span: props::RowSpan,
        column_span: props::ColumnSpan,
        framework_id: props::FrameworkId,
        provider_description: props::ProviderDescription,
        control_type: props::ControlType,
        control_id: props::WindowControlId,
        parent_window_class: props::ParentWindowClass,
        value_pattern: props::HasValuePattern,
        native_window: props::NativeWindow,
        top_level_window_class: props::TopLevelWindowClass,
        item_status: props::ItemStatus,
        legacy_state: props::LegacyState,
        legacy_description: props::LegacyDescription,
        ia2_attributes: props::Ia2Attributes,
        aria_role: props::AriaRole,
        aria_properties: props::AriaProperties,
        landmark_type: props::LandmarkType,
        invoke_pattern: props::HasInvokePattern,
    }
}

property_set! {
    /// What Core reads of a control as it becomes the focus
    /// ([`FocusedRead`]), or as an event about it is made from a read: what is
    /// kept, [`FocusRead`], and
    /// what its behaviours are chosen from,
    /// [`ClassRead`](behaviours::ClassRead), which is not kept; with the facts
    /// of rules that [`EnteredRead`] has, and what the control controls.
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
        cell: props::Cell,
        row_span: props::RowSpan,
        column_span: props::ColumnSpan,
        framework_id: props::FrameworkId,
        provider_description: props::ProviderDescription,
        control_type: props::ControlType,
        control_id: props::WindowControlId,
        parent_window_class: props::ParentWindowClass,
        value_pattern: props::HasValuePattern,
        native_window: props::NativeWindow,
        top_level_window_class: props::TopLevelWindowClass,
        item_status: props::ItemStatus,
        legacy_state: props::LegacyState,
        legacy_description: props::LegacyDescription,
        controller_for: props::ControllerFor,
        ia2_attributes: props::Ia2Attributes,
        aria_role: props::AriaRole,
        aria_properties: props::AriaProperties,
        landmark_type: props::LandmarkType,
        invoke_pattern: props::HasInvokePattern,
    }
}

property_set! {
    /// What is asked of a control only as the focus is read, never as an
    /// event's object is.
    pub struct FocusAloneRead, FocusAloneReadFields {
        text_can_be_selected: props::TextCanBeSelected,
        window_line_count: props::WindowLineCount,
    }
}

/// What Core reads of the focus as it is read to be committed: [`ControlRead`],
/// and what is asked of no other control ([`FocusAloneRead`]).
#[derive(Debug)]
pub struct FocusedRead {
    control: ControlRead,
    alone: FocusAloneRead,
}

impl FocusedRead {
    /// The properties of both.
    const ALL: [PropertyId; ControlRead::PROPERTIES.len() + FocusAloneRead::PROPERTIES.len()] = {
        let mut all = [PropertyId::Name; _];
        let (control, _) = all.split_at_mut(ControlRead::PROPERTIES.len());
        control.copy_from_slice(ControlRead::PROPERTIES);
        let (_, alone) = all.split_at_mut(ControlRead::PROPERTIES.len());
        alone.copy_from_slice(FocusAloneRead::PROPERTIES);
        all
    };

    /// Why NVDA makes no object of the focus, and so drops it
    /// (`UIAHandler/__init__.py` 931 to 945): a failure it does not catch as it
    /// chooses the object's classes, the text selection's
    /// (`NVDAObjects/UIA/__init__.py` 1484).
    // TODO(port): the class name's, the control type's and the framework's,
    // which are judged as the focus arrives from its tell alone
    // (`machinery::what::told`).
    pub(crate) fn unmade(&self) -> Option<StepFailed> {
        let failed = self.alone.text_can_be_selected().err()?;
        Some(StepFailed::Failed(Failure::Call(failed)))
    }
}

impl PropertySet for FocusedRead {
    const PROPERTIES: &'static [PropertyId] = &Self::ALL;

    fn parse(values: PropertyReads) -> Result<Self, SetMismatch> {
        let (alone, control) = values
            .0
            .into_iter()
            .partition(|answer| FocusAloneRead::PROPERTIES.contains(&answer.id));
        Ok(Self {
            control: ControlRead::parse(PropertyReads(control))?,
            alone: FocusAloneRead::parse(PropertyReads(alone))?,
        })
    }
}

property_set! {
    /// What a cell says of its table: which table it is, by which an unchanged
    /// row or column can be left out (NVDA's `tableID`,
    /// `NVDAObjects/UIA/__init__.py` 2331), and its headers' texts (2264 to 2309).
    pub struct CellRead, CellReadFields {
        containing_grid: props::ContainingGrid,
        row_header_text: props::RowHeaderText,
        column_header_text: props::ColumnHeaderText,
    }
}

property_set! {
    /// How many are selected where a selected focus is.
    pub struct SelectionRead, SelectionReadFields { selected: props::SelectedInContainer }
}

property_set! {
    /// What a change of states reads of its control.
    pub struct StatesRead, StatesReadFields { states: props::States }
}

property_set! {
    /// What a change of name reads of its control.
    pub struct NameRead, NameReadFields { name: props::Name }
}

property_set! {
    /// What a change of value reads of its control: the value, and the class
    /// name that an item of File Explorer is known by
    /// ([`uia::value_of`]).
    pub struct ValueRead, ValueReadFields {
        value: props::Value,
        class_name: props::ClassName,
    }
}

property_set! {
    /// What a change of description reads of its control.
    pub struct DescriptionRead, DescriptionReadFields { description: props::Description }
}

property_set! {
    /// What a UI Automation text's step asks of each control in it: the common
    /// set of `docs/design/rewrite/text-with-formatting.md`, "What is asked,
    /// exactly", which is all that speech, braille and an extension's rule may
    /// name, so that loading a rule changes no recorded call. Its window's
    /// class, control id and parent's class are in it, since the control's
    /// reference holds none of them. [`FocusPlan::spoken_text`](crate::machinery::focus) asks it.
    pub struct TextControl, TextControlFields {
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
        control_type: props::ControlType,
        localized_control_type: props::LocalizedControlType,
        aria_role: props::AriaRole,
        aria_properties: props::AriaProperties,
        landmark_type: props::LandmarkType,
        cell: props::Cell,
        row_span: props::RowSpan,
        column_span: props::ColumnSpan,
        containing_grid: props::ContainingGrid,
        row_header_text: props::RowHeaderText,
        column_header_text: props::ColumnHeaderText,
        table_counts: props::TableCounts,
        table_pattern: props::HasTablePattern,
        text_pattern: props::HasTextPattern,
        value_pattern: props::HasValuePattern,
        automation_id: props::AutomationId,
        class_name: props::ClassName,
        framework_id: props::FrameworkId,
        provider_description: props::ProviderDescription,
        process: props::Process,
        native_window: props::NativeWindow,
        window_class: props::WindowClass,
        control_id: props::WindowControlId,
        parent_window_class: props::ParentWindowClass,
        top_level_window_class: props::TopLevelWindowClass,
    }
}

property_set! {
    /// What Core reads of the parent of an event's control outside the focus
    /// ancestry, whose kind is chosen by it.
    pub struct ParentRead, ParentReadFields {
        automation_id: props::AutomationId,
    }
}

property_set! {
    /// What a candidate's judgements read before it is queued, its ancestors
    /// read at its job's turn:
    /// the role (a menu start's test, the queued focus's role), the states
    /// (`shouldAllowIAccessibleFocusEvent`), and what an element is told apart
    /// by, which its caret target is judged from.
    pub struct CandidateRead, CandidateReadFields {
        role: props::Role,
        states: props::States,
        class_name: props::ClassName,
        automation_id: props::AutomationId,
        framework_id: props::FrameworkId,
        text_pattern: props::HasTextPattern,
        window_class: props::WindowClass,
    }
}

/// What UI Automation alone answers of a control read as `$read` through the
/// API `$api`: none of an MSAA object, whose class name is its window's.
macro_rules! uia_facts {
    ($read:expr, $api:expr) => {
        match $api {
            NodeApi::Uia => behaviours::UiaFacts::new(
                $read.text_pattern().or_empty().copied(),
                $read.class_name().or_empty().cloned(),
                $read.automation_id().or_empty().cloned(),
                $read.framework_id().or_empty().cloned(),
                // Known once its ancestors are (`ClassRead::under`).
                None,
            ),
            NodeApi::Msaa | NodeApi::Ia2 | NodeApi::Window => behaviours::UiaFacts::NONE,
        }
    };
}

impl CandidateRead {
    /// What a candidate read by UI Automation is told apart by, which its
    /// caret target is judged from.
    #[must_use]
    pub fn of_element(&self) -> behaviours::ClassRead {
        behaviours::ClassRead::new(
            NodeApi::Uia,
            self.role().or_empty().copied(),
            self.window_class().or_empty().cloned(),
            uia_facts!(self, NodeApi::Uia),
            None,
            None,
            None,
        )
    }
}

/// What is kept of an ancestry read `$read`, as it was read but for the value
/// of an item of File Explorer ([`uia::value_of`]), a failure with it,
/// so that a later rule could tell it from none, then what its behaviours
/// are chosen from, with the `identity` it was read with, the `api` its
/// node was read through and its `client_children` read.
macro_rules! kept {
    ($read:expr, $identity:expr, $api:expr, $client_children:expr) => {
        (
            FocusRead::new(FocusReadFields {
                name: $read.name().map(<Option<&_>>::cloned),
                role: $read.role().map(<Option<&_>>::copied),
                value: uia::value_of(
                    $api,
                    $read.class_name().or_empty().map(String::as_str),
                    $read.value().map(<Option<&_>>::cloned),
                ),
                states: $read.states().map(<Option<&_>>::copied),
                description: $read.description().map(<Option<&_>>::cloned),
                position_in_set: $read.position_in_set().map(<Option<&_>>::copied),
                set_size: $read.set_size().map(<Option<&_>>::copied),
                is_content: $read.is_content().map(<Option<&_>>::copied),
                system_menu: $read.system_menu().map(<Option<&_>>::copied),
                automation_id: $read.automation_id().map(<Option<&_>>::cloned),
                ia2_attributes: $read.ia2_attributes().map(<Option<&_>>::cloned),
            }),
            behaviours::ClassRead::new(
                $api,
                $read.role().or_empty().copied(),
                $read.window_class().or_empty().cloned(),
                uia_facts!($read, $api),
                $identity.and_then(Identity::event_ids),
                $client_children,
                $read
                    .ia2_attributes()
                    .or_empty()
                    .and_then(|it| it.text("xml-roles")?.split(' ').next())
                    .map(str::to_owned),
            ),
        )
    };
}

/// The span an ancestry read `$read` gives, one row or column where it gives
/// none.
macro_rules! cell_span {
    ($read:expr) => {
        CellSpan {
            rows: $read.row_span().or_empty().copied().unwrap_or(1),
            columns: $read.column_span().or_empty().copied().unwrap_or(1),
        }
    };
}

impl AncestryRead for ControlRead {
    fn split(
        &self,
        identity: Option<&Identity>,
        api: NodeApi,
    ) -> (FocusRead, Placed, behaviours::ClassRead) {
        let client_children = self.client_children().or_empty().copied();
        let (kept, class) = kept!(self, identity, api, client_children);
        let placed = Placed(Place::Focus {
            keyboard_shortcut: self.keyboard_shortcut().map(<Option<&_>>::cloned),
            level: self.level().map(<Option<&_>>::copied),
        });
        (kept, placed, class)
    }

    fn cell_span(&self) -> CellSpan {
        cell_span!(self)
    }

    fn is_cell(&self) -> bool {
        self.cell().or_empty().is_some()
    }
}

impl AncestryRead for FocusedRead {
    fn split(
        &self,
        identity: Option<&Identity>,
        api: NodeApi,
    ) -> (FocusRead, Placed, behaviours::ClassRead) {
        let (kept, placed, class) = self.control.split(identity, api);
        // A failure drops the focus before this ([`FocusedRead::unmade`]).
        let can_be = self.alone.text_can_be_selected().or_empty().copied();
        (kept, placed, class.with_text_selection(can_be))
    }

    fn cell_span(&self) -> CellSpan {
        self.control.cell_span()
    }

    fn is_cell(&self) -> bool {
        self.control.is_cell()
    }
}

impl AncestryRead for EnteredRead {
    fn split(
        &self,
        identity: Option<&Identity>,
        api: NodeApi,
    ) -> (FocusRead, Placed, behaviours::ClassRead) {
        // A generic client has no children, so it is never an entered ancestor,
        // whose count is not read.
        let (kept, class) = kept!(self, identity, api, None);
        let placed = Placed(Place::Entered {
            list_shortcut: self.list_shortcut().map(<Option<&_>>::cloned),
        });
        (kept, placed, class)
    }

    fn cell_span(&self) -> CellSpan {
        cell_span!(self)
    }

    fn is_cell(&self) -> bool {
        self.cell().or_empty().is_some()
    }
}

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
    /// A message Core's shell has said.
    Message(message::Job),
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
            | Self::Desktop(_)
            | Self::Message(_) => false,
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
            | Self::Message(_)
            | Self::Commands(_) => None,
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
    /// A test's or a replay's.
    #[cfg(any(test, feature = "sim"))]
    Probe(u8),
}

/// Every feature's commands, in the order they are found within a layer:
/// the first in the source that applies wins.
pub const COMMANDS: &[&[Command]] = &[editable_text::COMMANDS, gui::COMMANDS];

/// The features' records.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Features {
    /// The announcement's record.
    pub announcement: announcement::Announcement,
    /// Say-all's record.
    pub say_all: say_all::SayAll,
    /// The probe's record.
    #[cfg(any(test, feature = "sim"))]
    pub probe: probe::Probe,
}

/// What text the focus has, by which the hook holds caret keys: an edit
/// field's, by its behaviours, kept since its commit, while its node is
/// watched or is looked for by its caret keys. It is read by
/// [`Focus::caret_focus`](crate::Focus::caret_focus), as
/// the caret job's is, so a key is held exactly when a caret press can
/// make a caret job (Claude, 2026-12-18).
// TODO(port): a terminal's, with the terminal's behaviour.
#[must_use]
pub fn focus_text(core: &Core) -> FocusTextKind {
    if core.focus().caret_focus().is_none() {
        return FocusTextKind::None;
    }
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

            fn about(&self) -> (Option<EventKind>, StartedPlace) {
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
    Gui,
    Pump,
    Message,
    Desktop
);

#[cfg(test)]
mod tests {
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_protocol::peer::{PropertyRead, PropertyReads};

    use super::*;

    /// A cell that gives no span spans one row and one column
    /// (`NVDAObjects/UIA/__init__.py` 2252 to 2256 and 2289 to 2293).
    #[test]
    fn a_cells_missing_span_is_one() {
        fn span<R: AncestryRead>(rows: Option<u32>, columns: Option<u32>) -> CellSpan {
            let reads = R::PROPERTIES.iter().map(|id| PropertyRead {
                id: *id,
                value: Ok(if *id == PropertyId::RowSpan {
                    rows.map(PropertyValue::Count)
                } else if *id == PropertyId::ColumnSpan {
                    columns.map(PropertyValue::Count)
                } else {
                    None
                }),
            });
            R::parse(PropertyReads(reads.collect()))
                .expect("every property is answered")
                .cell_span()
        }
        for (rows, columns, span_rows, span_columns) in [
            (None, None, 1, 1),
            (Some(2), None, 2, 1),
            (None, Some(3), 1, 3),
        ] {
            let expected = CellSpan {
                rows: span_rows,
                columns: span_columns,
            };
            assert_eq!(span::<ControlRead>(rows, columns), expected);
            assert_eq!(span::<EnteredRead>(rows, columns), expected);
        }
    }

    /// The focus, its ancestors and what is inside a dialog are each asked the
    /// facts the rules of extensions tell a control apart by, and Core is told
    /// what each answered; the focus alone is asked what it controls.
    #[test]
    fn a_control_is_asked_what_rules_name_and_core_is_told_it() {
        use announcement::dialog::ChildRead;
        use verbatim_model::WindowHandle;
        use verbatim_model::property::RuntimeId;
        use verbatim_protocol::peer::PropertySet;
        fn told<S: PropertySet>(given: &[(PropertyId, PropertyValue)]) -> S {
            for (id, _) in given {
                assert!(S::PROPERTIES.contains(id), "{id:?} is not asked");
            }
            let reads = S::PROPERTIES.iter().map(|id| PropertyRead {
                id: *id,
                value: Ok(given
                    .iter()
                    .find(|(of, _)| of == id)
                    .map(|(_, it)| it.clone())),
            });
            S::parse(PropertyReads(reads.collect())).expect("every property is answered")
        }
        let text = |text: &str| PropertyValue::Text(text.to_owned());
        let window = WindowHandle::of::<34>();
        let ids = vec![RuntimeId(vec![42, 7])];
        let of_all = [
            (PropertyId::HasValuePattern, PropertyValue::Flag(true)),
            (PropertyId::NativeWindow, PropertyValue::Window(window)),
        ];
        let of_ancestry = [
            (PropertyId::TopLevelWindowClass, text("Notepad")),
            (PropertyId::ItemStatus, text("sorted ascending")),
            (PropertyId::LegacyState, PropertyValue::Integer(0x10)),
            (PropertyId::LegacyDescription, text("Copies the text")),
        ];
        let both = [&of_all[..], &of_ancestry].concat();
        macro_rules! ancestry_told {
            ($read:expr) => {
                let read = $read;
                assert_eq!(read.value_pattern(), Ok(Some(&true)));
                assert_eq!(read.native_window(), Ok(Some(&window)));
                let class = read.top_level_window_class().expect("read");
                assert_eq!(class.map(String::as_str), Some("Notepad"));
                let status = read.item_status().expect("read");
                assert_eq!(status.map(String::as_str), Some("sorted ascending"));
                assert_eq!(read.legacy_state(), Ok(Some(&0x10)));
                let described = read.legacy_description().expect("read");
                assert_eq!(described.map(String::as_str), Some("Copies the text"));
            };
        }
        ancestry_told!(told::<EnteredRead>(&both));
        let controls = (
            PropertyId::ControllerFor,
            PropertyValue::RuntimeIds(ids.clone()),
        );
        let focus = told::<ControlRead>(&[&both[..], &[controls]].concat());
        assert_eq!(focus.controller_for(), Ok(Some(&ids)));
        ancestry_told!(focus);
        assert!(!EnteredRead::PROPERTIES.contains(&PropertyId::ControllerFor));

        let of_windows = [
            (PropertyId::ClassName, text("Button")),
            (PropertyId::WindowClass, text("Edit")),
            (PropertyId::ParentWindowClass, text("#32770")),
            (PropertyId::WindowControlId, PropertyValue::Integer(1148)),
            (PropertyId::FrameworkId, text("Win32")),
            (PropertyId::ProviderDescription, text("described")),
            (PropertyId::ControlType, PropertyValue::Integer(50000)),
            (PropertyId::HasTextPattern, PropertyValue::Flag(true)),
        ];
        let child = told::<ChildRead>(&[&of_all[..], &of_windows].concat());
        assert_eq!(child.control_id(), Ok(Some(&1148)));
        assert_eq!(child.control_type(), Ok(Some(&50000)));
        assert_eq!(child.native_window(), Ok(Some(&window)));
        assert_eq!(child.value_pattern(), Ok(Some(&true)));
        assert_eq!(child.text_pattern(), Ok(Some(&true)));
        let texts = [
            (child.class_name(), "Button"),
            (child.window_class(), "Edit"),
            (child.parent_window_class(), "#32770"),
            (child.framework_id(), "Win32"),
            (child.provider_description(), "described"),
        ];
        for (read, given) in texts {
            assert_eq!(read.expect("read").map(String::as_str), Some(given));
        }
    }

    /// An item of File Explorer is kept with no value, which the reader answers
    /// (`items-view-value-uia`); a window of that class read through MSAA, and
    /// any other element, with its own.
    #[test]
    fn an_items_view_item_is_kept_with_no_value() {
        fn kept<R: AncestryRead>(class: &str, api: NodeApi) -> Option<String> {
            let reads = R::PROPERTIES.iter().map(|id| PropertyRead {
                id: *id,
                value: Ok(if *id == PropertyId::ClassName {
                    Some(PropertyValue::Text(class.to_owned()))
                } else {
                    (*id == PropertyId::Value).then(|| PropertyValue::Text("readme.txt".to_owned()))
                }),
            });
            let read = R::parse(PropertyReads(reads.collect())).expect("every property");
            let (kept, _, _) = read.split(None, api);
            kept.value().expect("read").cloned()
        }
        let value = Some("readme.txt".to_owned());
        for (class, api, expected) in [
            ("UIItem", NodeApi::Uia, None),
            ("UIItem", NodeApi::Msaa, value.clone()),
            ("Button", NodeApi::Uia, value),
        ] {
            assert_eq!(kept::<ControlRead>(class, api), expected, "{class} {api:?}");
            assert_eq!(kept::<EnteredRead>(class, api), expected, "{class} {api:?}");
        }
    }

    /// What a web page's element says of itself is asked of the focus and of
    /// each entered ancestor, so that a recording holds it before anything is
    /// said by it.
    #[test]
    fn a_focus_and_its_ancestors_are_asked_what_a_web_page_says() {
        use verbatim_protocol::peer::PropertySet as _;
        for set in [ControlRead::PROPERTIES, EnteredRead::PROPERTIES] {
            for id in [
                PropertyId::AriaRole,
                PropertyId::AriaProperties,
                PropertyId::LandmarkType,
                PropertyId::HasInvokePattern,
            ] {
                assert!(set.contains(&id), "{id:?}");
            }
        }
    }

    /// A text's controls are asked this list and no other, each one that UI
    /// Automation has, its window's three facts that rules match on among them:
    /// one more or less changes the recorded request of every caret key.
    #[test]
    fn a_texts_controls_are_asked_the_designs_list() {
        use verbatim_protocol::peer::PropertySet as _;
        let listed = [
            PropertyId::Name,
            PropertyId::Role,
            PropertyId::Value,
            PropertyId::States,
            PropertyId::Description,
            PropertyId::KeyboardShortcut,
            PropertyId::PositionInSet,
            PropertyId::SetSize,
            PropertyId::Level,
            PropertyId::IsContent,
            PropertyId::ControlType,
            PropertyId::LocalizedControlType,
            PropertyId::AriaRole,
            PropertyId::AriaProperties,
            PropertyId::LandmarkType,
            PropertyId::Cell,
            PropertyId::RowSpan,
            PropertyId::ColumnSpan,
            PropertyId::ContainingGrid,
            PropertyId::RowHeaderText,
            PropertyId::ColumnHeaderText,
            PropertyId::TableCounts,
            PropertyId::HasTablePattern,
            PropertyId::HasTextPattern,
            PropertyId::HasValuePattern,
            PropertyId::AutomationId,
            PropertyId::ClassName,
            PropertyId::FrameworkId,
            PropertyId::ProviderDescription,
            PropertyId::Process,
            PropertyId::NativeWindow,
            PropertyId::WindowClass,
            PropertyId::WindowControlId,
            PropertyId::ParentWindowClass,
            PropertyId::TopLevelWindowClass,
        ];
        assert_eq!(TextControl::PROPERTIES, listed);
        for id in listed {
            assert!(id.entry().apis.uia, "{id:?} is not UI Automation's");
        }
    }
}
