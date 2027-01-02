//! What Core reads of a control: the set of properties each read asks for, and
//! what is kept of a read. That each property has its place is checked as it
//! compiles.

use std::collections::BTreeMap;

use verbatim_model::property::{Plain, PropertyValue};
use verbatim_model::window::RawWindow;
use verbatim_model::{Role, StateSet};
use verbatim_protocol::peer::set::{PropertyId, PropertyReads, SetMismatch};
use verbatim_protocol::peer::{
    AppFailure, Failure, NodeApi, PropertySet, StepFailed, property_set, props,
};
use verbatim_rule_matcher::{KnownWindow, SeenClass};

use super::announcement::dialog::ChildRead;
use crate::control_behaviours::behaviours;
use crate::control_behaviours::behaviours::Through;
use crate::machinery::jobs::failure::OrEmpty as _;
use crate::machinery::settings_apps_and_rules::rules::ProgramRules;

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
            } => read
                .as_ref()
                .map(Option::as_ref)
                .map_err(|why| *why)
                .or_empty(),
            Place::Told => None,
        }
    }

    /// The level read, none for a place that reads none.
    #[must_use]
    pub fn level(&self) -> Option<u32> {
        self.level_read()?.or_empty()
    }

    /// The level's read, `None` for a place that reads none.
    pub(crate) const fn level_read(&self) -> Option<Result<Option<u32>, AppFailure>> {
        match self.0 {
            Place::Focus { level, .. } => Some(level),
            Place::Entered { .. } | Place::Told => None,
        }
    }
}

/// A read a control of the focus ancestry is made from: [`FocusedRead`] for the
/// focus, [`ControlRead`] for an event's object, [`EnteredRead`] for an ancestor.
pub(crate) trait AncestryRead: verbatim_protocol::peer::PropertySet {
    /// What is kept of it, by its place, and what else its behaviours are chosen
    /// from, with the `api` its node was read through, and the `rules` its
    /// window's class is seen by.
    fn split(
        &self,
        api: NodeApi,
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassFacts);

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
            /// ([`FocusedRead`]), or as an event about it is made from a read: what it
            /// reads as, [`FocusRead`], and what else its behaviours are chosen from,
            /// [`ClassFacts`](behaviours::ClassFacts); with the facts of rules that
            /// [`EnteredRead`] has, and what the control controls.
            pub struct ControlRead, ControlReadFields { $($control: props::$control_of,)+ }
        }

        /// Each property of a control whose read failed, with why, of those that
        /// [`FocusRead`] keeps: all else of the control stands as it is held.
        #[derive(Debug)]
        pub(crate) struct FailedReads { $($kept: Option<AppFailure>,)+ }

        impl FocusRead {
            /// The same read, with `held` in place of each property whose read failed,
            /// and which those are.
            #[must_use]
            pub(crate) fn or_held(&self, held: &Self) -> (Self, FailedReads) {
                let failed = FailedReads { $($kept: self.$kept().err(),)+ };
                let (now, held) = (self.copied(), held.copied());
                let now = Self::new(FocusReadFields { $($kept: now.$kept.or(held.$kept),)+ });
                (now, failed)
            }

            /// The same read, with each of `failed` as one that failed.
            #[must_use]
            pub(crate) fn failing(&self, failed: &FailedReads) -> Self {
                let read = self.copied();
                Self::new(FocusReadFields { $($kept: failed.$kept.map_or(read.$kept, Err),)+ })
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
    kept raw_window: RawWindow,
    both text_pattern: HasTextPattern,
    both class_name: ClassName,
    both automation_id: AutomationId,
    control client_children: ClientChildCount,
    both cell: Cell,
    both row_span: RowSpan,
    both column_span: ColumnSpan,
    both framework_id: FrameworkId,
    both provider_description: ProviderDescription,
    kept control_type: ControlType,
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
    /// The same read, as if the application had answered so for the name and shortcut.
    pub(crate) fn called(
        self,
        name: Result<Option<String>, AppFailure>,
        shortcut: Result<Option<String>, AppFailure>,
    ) -> Self {
        let mut control = self.control.into_fields();
        (control.name, control.keyboard_shortcut) = (name, shortcut);
        Self {
            control: ControlRead::new(control),
            ..self
        }
    }

    /// The same read, as if the application had answered so for its role and its control
    /// type.
    pub(crate) fn typed(
        self,
        role: Result<Option<Role>, AppFailure>,
        control_type: Result<Option<i32>, AppFailure>,
    ) -> Self {
        let mut control = self.control.into_fields();
        (control.role, control.control_type) = (role, control_type);
        Self {
            control: ControlRead::new(control),
            ..self
        }
    }

    /// What is read of any control, as the focus or an event's.
    pub(crate) const fn control(&self) -> &ControlRead {
        &self.control
    }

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
    /// chooses the object's classes, the control type's or the text selection's
    /// (`NVDAObjects/UIA/__init__.py` 1222 and 1484). A focus that an event told has the
    /// type that came with it
    /// ([`with_type_told`](crate::machinery::commands_and_events::event_data::with_type_told)).
    // TODO(port): the class name's and the framework's, which are judged as the focus
    // arrives from its tell alone (`commands_and_events::event_data::class_told`).
    pub(crate) fn unmade(&self) -> Option<StepFailed> {
        let of_type = self.control.control_type().err();
        let failed = of_type.or_else(|| self.alone.text_can_be_selected().err())?;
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
    /// What a change of value reads of its control.
    pub struct ValueRead, ValueReadFields { value: props::Value }
}

property_set! {
    /// What a change of description reads of its control.
    pub struct DescriptionRead, DescriptionReadFields { description: props::Description }
}

property_set! {
    /// What a UI Automation text's step asks of each control in it: the common
    /// set of `books/dev/src/explanation/design/text-with-formatting.md`, "What is asked,
    /// exactly", which is all that speech, braille and an extension's rule may
    /// name, so that loading a rule changes no recorded call. The facts of its
    /// window and the classes of those above it are in it, since the control's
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
        raw_window: props::RawWindow,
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

// A dialog's descendant would be read without a fact of its window that a rule can
// name and nothing would say so, since no rule is judged there yet.
const _: () = assert!(
    holds(ChildRead::PROPERTIES, PropertyId::RawWindow)
        && holds(ChildRead::PROPERTIES, PropertyId::ParentWindowClass)
        && holds(ChildRead::PROPERTIES, PropertyId::TopLevelWindowClass),
    "`ChildRead` leaves out a descendant's window, or the class of its parent or top-level window"
);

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
        raw_window: props::RawWindow,
    }
}

/// What UI Automation alone answers of a control read as `$read`, whose read of whether it
/// has a window of its own is `$has_window`, `None` where that was not asked.
macro_rules! uia_facts {
    ($read:expr, $has_window:expr) => {
        behaviours::UiaFacts::new(
            $read.text_pattern().or_empty().copied(),
            $has_window,
            $read.class_name().map(<Option<&_>>::cloned),
            $read.automation_id().map(<Option<&_>>::cloned),
            $read.framework_id().map(<Option<&_>>::cloned),
        )
    };
}

/// The class that a control's `window` is seen as by `rules`, `None` where the
/// window was not read.
fn seen(rules: ProgramRules<'_>, window: Option<&RawWindow>) -> Option<SeenClass> {
    rules.seen(KnownWindow::Read(window?))
}

impl CandidateRead {
    /// What a candidate read by UI Automation is told apart by, which its
    /// caret target is judged from: its window's class seen as `rules` have it.
    #[must_use]
    pub(crate) fn of_element(&self, rules: ProgramRules<'_>) -> behaviours::ClassRead {
        behaviours::ClassRead::of_element(
            self.role().or_empty().copied(),
            seen(rules, self.raw_window().or_empty()),
            uia_facts!(self, None),
        )
    }
}

/// What is kept of an ancestry read `$read`, as it was read, then what else its
/// behaviours are chosen from, with the `api` its node was read through, the `rules` of
/// its program and its `client_children` read.
macro_rules! kept {
    ($read:expr, $api:expr, $rules:expr, $client_children:expr) => {
        (
            FocusRead::new($read.kept()),
            behaviours::ClassFacts::new(
                match $api {
                    NodeApi::Uia => {
                        let window = $read.native_window();
                        let has_window = behaviours::UiaFacts::has_own_window(window);
                        Through::Uia(uia_facts!($read, Some(has_window)))
                    }
                    NodeApi::Msaa => Through::Msaa {
                        client_children: $client_children,
                    },
                    NodeApi::Ia2 => Through::Ia2,
                    NodeApi::Window => Through::Window,
                },
                seen($rules, $read.raw_window().or_empty()),
            ),
        )
    };
}

/// The role of a control of `api` read as `now` beside its `states`, which has the type it
/// was `made_with` where that read failed: NVDA keeps the control type that an element was
/// made with (`NVDAObjects/UIA/__init__.py` 1898 to 1902). An MSAA object has none to keep.
///
/// It stands in only where the states were read. The reader makes the states of a control
/// with a toggle state, or that can be selected, by its type, so they fail with it, and the
/// role said without them would be false: a check box that is checked would be "not
/// checked".
pub(crate) fn role_kept<E>(
    api: NodeApi,
    now: Result<Option<Role>, AppFailure>,
    states: Result<Option<&StateSet>, E>,
    made_with: Option<Role>,
) -> Result<Option<Role>, AppFailure> {
    match (api, states, made_with) {
        (NodeApi::Uia, Ok(_), Some(role)) => now.or(Ok(Some(role))),
        _ => now,
    }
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
        api: NodeApi,
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassFacts) {
        let client_children = self.client_children().or_empty().copied();
        let (kept, class) = kept!(self, api, rules, client_children);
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
        api: NodeApi,
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassFacts) {
        let (kept, placed, class) = self.control.split(api, rules);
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
        api: NodeApi,
        rules: ProgramRules<'_>,
    ) -> (FocusRead, Placed, behaviours::ClassFacts) {
        // A generic client has no children, so it is never an entered ancestor,
        // whose count is not read.
        let (kept, class) = kept!(self, api, rules, None);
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

#[cfg(test)]
mod tests;
