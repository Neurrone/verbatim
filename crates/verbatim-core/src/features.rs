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
pub mod speech_commands;
pub mod synth_settings_ring;

use std::collections::BTreeMap;

use verbatim_model::FocusTextKind;
use verbatim_model::class::Class;
use verbatim_model::property::{Plain, PropertyValue};
use verbatim_protocol::peer::set::{PropertyId, PropertyReads, SetMismatch};
use verbatim_protocol::peer::{
    AppFailure, Failure, Identity, NodeApi, PropertySet, StepFailed, property_set, props,
};

use crate::core::Core;
use crate::machinery::commands::{self, Command};
use crate::machinery::cx::Cx;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::rules::ProgramRules;
use crate::machinery::started::About;
use crate::machinery::{applications, desktop, drain, events as handling, message, peers, rules};
use crate::objects::{behaviours, uia};
use crate::settings::{dialog, speech};

/// Whether `set` names `property`.
const fn holds(mut set: &[PropertyId], property: PropertyId) -> bool {
    while let [id, others @ ..] = set {
        if id.is(property) {
            return true;
        }
        set = others;
    }
    false
}

// A property said plainly that Core does not keep would never be said.
const _: () = {
    let mut rest = Plain::ALL;
    while let [plain, after @ ..] = rest {
        assert!(
            holds(FocusRead::PROPERTIES, plain.property()),
            "`control_reads!` keeps no property that `said_plainly!` lists"
        );
        rest = after;
    }
};

impl FocusRead {
    /// What is said plainly of it: each property's text or digits, but one empty.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "`said_plainly!` takes no other kind of value"
    )]
    pub(crate) fn plain(&self) -> BTreeMap<Plain, String> {
        let said = |plain: &Plain| match self.value_of(plain.property())? {
            PropertyValue::Text(text) if !text.is_empty() => Some((*plain, text)),
            PropertyValue::Count(count) => Some((*plain, count.to_string())),
            _ => None,
        };
        Plain::ALL.iter().filter_map(said).collect()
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
pub(crate) trait AncestryRead: verbatim_protocol::peer::PropertySet {
    /// What is kept of it, by its place, and what its behaviours are chosen
    /// from, with the `identity` it was read with, the `api` its node was read
    /// through, and the `rules` its window's class is seen by.
    fn split(
        &self,
        identity: Option<&Identity>,
        api: NodeApi,
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassRead);

    /// How many rows and columns the control spans as a table's cell: one for
    /// a cell that gives none, as NVDA says it
    /// (`NVDAObjects/UIA/__init__.py` 2252 to 2256 and 2289 to 2293).
    #[cfg_attr(not(test), expect(dead_code, reason = "no table is said by it yet"))]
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

/// Declares what Core reads of a control of the focus ancestry or of an event: each
/// property once, after which of the reads have it:
///
/// - `kept`: [`EnteredRead`] and [`ControlRead`], and it is kept, in [`FocusRead`];
/// - `both`: [`EnteredRead`] and [`ControlRead`];
/// - `entered`: [`EnteredRead`] alone;
/// - `control`: [`ControlRead`] alone.
///
/// Each read asks its properties in the order of the rows.
macro_rules! control_reads {
    // A row joins the fields of each read that has it.
    (@ [$($k:tt)*] [$($e:tt)*] [$($c:tt)*] kept $field:ident: $of:ident, $($rest:tt)*) => {
        control_reads!(@ [$($k)* $field: $of,] [$($e)* $field: $of,] [$($c)* $field: $of,]
            $($rest)*);
    };
    (@ $k:tt [$($e:tt)*] [$($c:tt)*] both $field:ident: $of:ident, $($rest:tt)*) => {
        control_reads!(@ $k [$($e)* $field: $of,] [$($c)* $field: $of,] $($rest)*);
    };
    (@ $k:tt [$($e:tt)*] $c:tt entered $field:ident: $of:ident, $($rest:tt)*) => {
        control_reads!(@ $k [$($e)* $field: $of,] $c $($rest)*);
    };
    (@ $k:tt $e:tt [$($c:tt)*] control $field:ident: $of:ident, $($rest:tt)*) => {
        control_reads!(@ $k $e [$($c)* $field: $of,] $($rest)*);
    };
    // Every row is in its reads.
    (@ [$($kept:ident: $kept_of:ident,)+] [$($entered:ident: $entered_of:ident,)+]
        [$($control:ident: $control_of:ident,)+]) => {
        property_set! {
            /// What Core keeps of the focus and of each ancestor it enters, in the
            /// focus ancestry, whatever its place; [`Placed`] holds what one place
            /// alone reads.
            pub struct FocusRead, FocusReadFields { $($kept: props::$kept_of,)+ }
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
            pub struct EnteredRead, EnteredReadFields { $($entered: props::$entered_of,)+ }
        }

        property_set! {
            /// What Core reads of a control as it becomes the focus
            /// ([`FocusedRead`]), or as an event about it is made from a read: what is
            /// kept, [`FocusRead`], and
            /// what its behaviours are chosen from,
            /// [`ClassRead`](behaviours::ClassRead), which is not kept; with the facts
            /// of rules that [`EnteredRead`] has, and what the control controls.
            pub struct ControlRead, ControlReadFields { $($control: props::$control_of,)+ }
        }

        impl FocusRead {
            /// The same read, with `held` in place of each property whose read failed.
            #[must_use]
            pub(crate) fn or_held(&self, held: &Self) -> Self {
                let (now, held) = (self.copied(), held.copied());
                Self::new(FocusReadFields { $($kept: now.$kept.or(held.$kept),)+ })
            }
        }

        impl EnteredRead {
            /// What is kept of it, as it was read.
            fn kept(&self) -> FocusReadFields {
                FocusReadFields { $($kept: self.$kept().map(<Option<&_>>::cloned),)+ }
            }
        }

        impl ControlRead {
            /// What is kept of it, as it was read.
            fn kept(&self) -> FocusReadFields {
                FocusReadFields { $($kept: self.$kept().map(<Option<&_>>::cloned),)+ }
            }
        }
    };
}

control_reads! { @ [] [] []
    kept name: Name,
    kept role: Role,
    kept value: Value,
    kept states: States,
    kept description: Description,
    control keyboard_shortcut: KeyboardShortcut,
    entered list_shortcut: ListShortcut,
    kept position_in_set: PositionInSet,
    kept set_size: SetSize,
    control level: Level,
    kept is_content: IsContent,
    kept system_menu: SystemMenu,
    both window_class: WindowClass,
    both text_pattern: HasTextPattern,
    both class_name: ClassName,
    kept automation_id: AutomationId,
    control client_children: ClientChildCount,
    both cell: Cell,
    both row_span: RowSpan,
    both column_span: ColumnSpan,
    both framework_id: FrameworkId,
    both provider_description: ProviderDescription,
    both control_type: ControlType,
    both control_id: WindowControlId,
    both parent_window_class: ParentWindowClass,
    both value_pattern: HasValuePattern,
    both native_window: NativeWindow,
    both top_level_window_class: TopLevelWindowClass,
    both item_status: ItemStatus,
    both legacy_state: LegacyState,
    both legacy_description: LegacyDescription,
    control controller_for: ControllerFor,
    kept ia2_attributes: Ia2Attributes,
    both aria_role: AriaRole,
    both aria_properties: AriaProperties,
    both landmark_type: LandmarkType,
    both invoke_pattern: HasInvokePattern,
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
    /// What a change of states reads of its control: the states, and the role,
    /// by which they are said (`speech/speech.py`, `getPropertiesSpeech`) and
    /// which can change with them, as a page's button is a toggle button once
    /// it has a pressed state.
    pub struct StatesRead, StatesReadFields {
        role: props::Role,
        states: props::States,
    }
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
    /// set of `books/dev/src/explanation/design/text-with-formatting.md`, "What is asked,
    /// exactly", which is all that speech, braille and an extension's rule may
    /// name, so that loading a rule changes no recorded call. Its window's
    /// class, control id and parent's class are in it, since the control's
    /// reference holds none of them. [`NodePlan::spoken_text`](crate::machinery::focus) asks it.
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

/// What Core reads of a control and asks of none in a text.
const OF_NO_CONTROL_IN_A_TEXT: &[PropertyId] = &[
    // Answered of an MSAA object or a window alone; these controls are UI
    // Automation's.
    PropertyId::SystemMenu,
    PropertyId::ClientChildCount,
    PropertyId::Ia2Attributes,
    // Named by nothing that speaks a text.
    PropertyId::ItemStatus,
    PropertyId::LegacyState,
    PropertyId::LegacyDescription,
    PropertyId::ControllerFor,
    // Browse mode's, which asks a set of its own.
    PropertyId::HasInvokePattern,
    // A text's control has its shortcut whole.
    PropertyId::ListShortcut,
];

// A property that Core reads of a control and forgets in a text would never be said
// there.
const _: () = {
    const fn each_is_placed(mut read: &[PropertyId]) {
        while let [property, after @ ..] = read {
            assert!(
                holds(TextControl::PROPERTIES, *property)
                    != holds(OF_NO_CONTROL_IN_A_TEXT, *property),
                "a property of `ControlRead` or `EnteredRead` is in neither `TextControl` nor `OF_NO_CONTROL_IN_A_TEXT`, or in both"
            );
            read = after;
        }
    }
    each_is_placed(ControlRead::PROPERTIES);
    each_is_placed(EnteredRead::PROPERTIES);
    let mut rest = OF_NO_CONTROL_IN_A_TEXT;
    while let [property, after @ ..] = rest {
        assert!(
            holds(ControlRead::PROPERTIES, *property) || holds(EnteredRead::PROPERTIES, *property),
            "`OF_NO_CONTROL_IN_A_TEXT` names a property that neither `ControlRead` nor `EnteredRead` has"
        );
        rest = after;
    }
};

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

/// The class that the window of a control read as `$read`, with the control id
/// `$id`, is seen as by `$rules`, `None` where its real one was not read.
macro_rules! seen {
    ($read:expr, $rules:expr, $id:expr) => {
        $read
            .window_class()
            .or_empty()
            .and_then(|class| $rules.seen(&Class::of(class), $id))
    };
}

impl CandidateRead {
    /// What a candidate read by UI Automation is told apart by, which its
    /// caret target is judged from: its window's class seen as `rules` have it,
    /// with the window's control id where Core knows it, since the read asks for
    /// none.
    #[must_use]
    pub(crate) fn of_element(
        &self,
        rules: ProgramRules<'_>,
        control_id: Option<i32>,
    ) -> behaviours::ClassRead {
        behaviours::ClassRead::new(
            NodeApi::Uia,
            self.role().or_empty().copied(),
            seen!(self, rules, control_id),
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
/// node was read through, the `rules` of its program and its
/// `client_children` read.
macro_rules! kept {
    ($read:expr, $identity:expr, $api:expr, $rules:expr, $client_children:expr) => {
        (
            FocusRead::new(FocusReadFields {
                value: uia::value_of(
                    $api,
                    $read.class_name().or_empty().map(String::as_str),
                    $read.value().map(<Option<&_>>::cloned),
                ),
                ..$read.kept()
            }),
            behaviours::ClassRead::new(
                $api,
                $read.role().or_empty().copied(),
                seen!($read, $rules, $read.control_id().or_empty().copied()),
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
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassRead) {
        let client_children = self.client_children().or_empty().copied();
        let (kept, class) = kept!(self, identity, api, rules, client_children);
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
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassRead) {
        let (kept, placed, class) = self.control.split(identity, api, rules);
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
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassRead) {
        // A generic client has no children, so it is never an entered ancestor,
        // whose count is not read.
        let (kept, class) = kept!(self, identity, api, rules, None);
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
    /// What a press comes to that runs no command bound to a control.
    Commands(commands::Job),
    /// An edit field's.
    EditableText(editable_text::Job),
    /// The pump job.
    Pump(drain::Job),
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
/// [`Focus::caret_focus`](crate::Focus::caret_focus), as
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

#[cfg(test)]
mod tests;
