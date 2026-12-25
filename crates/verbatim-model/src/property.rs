//! The property table: every property a reader reads for Core, declared
//! once with its name, its type and which APIs can read it (ADR 0003,
//! "Properties, event kinds and requests"). How each API reads a property
//! is the readers' (`verbatim-reader-rules-rewrite`'s `api_reads`), which
//! the compiler holds to agree with this table's `apis`.
//!
//! A read names a set of properties fixed at compile time: a struct that
//! [`property_set!`](crate::property_set) declares, with one typed field
//! per property of the set. The reader is sent the set's
//! [`PropertySet::PROPERTIES`], builds its cache request from them, and
//! answers [`PropertyValues`], which Core parses once, at the boundary,
//! into the set's struct ([`PropertySet::parse`]), so a rule reads only the
//! fields its read asked for and the compiler checks it. Extensions name
//! entries of the same table at run time ([`PropertyId::named`]) and read
//! [`PropertyValues`] as they are.

pub mod props;
mod table;
mod value;

use serde::{Deserialize, Serialize};

use crate::objects::Probe;

pub use crate::objects::RuntimeId;

pub use table::PROPERTIES;
use table::{
    ARIA_PROPERTIES, ARIA_ROLE, AUTOMATION_ID, CELL, CHILD_COUNT, CLASS_NAME, CLIENT_CHILD_COUNT,
    COLUMN_HEADER_TEXT, COLUMN_SPAN, COMBO_BOX_LIST, CONTAINING_GRID, CONTROL_TYPE, CONTROLLER_FOR,
    DESCRIPTION, FOCUS_INSIDE, FRAMEWORK_ID, HAS_INVOKE_PATTERN, HAS_KEYBOARD_FOCUS,
    HAS_TABLE_PATTERN, HAS_TEXT_PATTERN, HAS_VALUE_PATTERN, IA2_ATTRIBUTES, IA2_UNIQUE_ID,
    IS_CONTENT, ITEM_STATUS, KEYBOARD_SHORTCUT, LANDMARK_TYPE, LEGACY_DESCRIPTION, LEGACY_STATE,
    LEVEL, LIST_SHORTCUT, LIVE_SETTING, LOCALIZED_CONTROL_TYPE, MSAA_ADDRESS, NAME, NATIVE_WINDOW,
    OFFSCREEN, PARENT_WINDOW_CLASS, POSITION_IN_SET, PROCESS, PROVIDER_DESCRIPTION, RANGE_VALUE,
    RECT, ROLE, ROW_HEADER_TEXT, ROW_SPAN, RUNTIME_ID, SELECTED_IN_CONTAINER, SET_SIZE, STATES,
    SUGGESTIONS, SYSTEM_MENU, TABLE_COUNTS, TEXT_CAN_BE_SELECTED, TOP_LEVEL_WINDOW_CLASS,
    UIA_PROVIDER, VALUE, VALUE_FROM_SELECTION, VALUE_IS_READ_ONLY, WINDOW_CLASS, WINDOW_CONTROL_ID,
    WINDOW_FOCUSED, WINDOW_LINE_COUNT, WINDOW_SHOWN,
};
pub use value::{
    Attribute, Attributes, Number, PropertyAnswer, PropertyValue, PropertyValues, SetMismatch,
};

/// One property of the table, as a request names it and an answer carries
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PropertyId {
    /// The accessible name.
    Name,
    /// The normalized role.
    Role,
    /// The value: a field's text, a slider's position, a combo box's
    /// selection.
    Value,
    /// The normalized states.
    States,
    /// The description, when it adds to the name.
    Description,
    /// The keyboard shortcut the object advertises.
    KeyboardShortcut,
    /// The one-based position in the containing set.
    PositionInSet,
    /// The size of the containing set.
    SetSize,
    /// The one-based nesting level.
    Level,
    /// The bounding rectangle in screen coordinates.
    Rect,
    /// The object's own class name: UI Automation's `ClassName`.
    ClassName,
    /// UI Automation's `AutomationId`.
    AutomationId,
    /// The window the object is, when it is one.
    NativeWindow,
    /// The process that serves the object.
    Process,
    /// UI Automation's runtime id.
    RuntimeId,
    /// Whether the object has the keyboard focus.
    HasKeyboardFocus,
    /// Whether the object has a text pattern.
    HasTextPattern,
    /// A range value's current value.
    RangeValue,
    /// Where the object is in a grid, when it is a grid's cell.
    Cell,
    /// A table's row and column counts.
    TableCounts,
    /// Whether the object's value is its first selected item's name: a
    /// combo box without the `Value` pattern, or a looping selector, as
    /// NVDA's `ComboBoxWithoutValuePattern` reads it.
    ValueFromSelection,
    /// Whether the object reports suggestions opening and closing and they
    /// are open: absent when it reports none (neither editable text nor a
    /// search field); else whether its controller-for relation names any
    /// element, read live, as NVDA's `EditableTextWithSuggestions` reads
    /// `controllerFor` when it handles the change.
    Suggestions,
    /// Whether the object has UI Automation's `Value` pattern.
    HasValuePattern,
    /// Whether the object's `Value` pattern says that its value cannot be
    /// changed: absent when it does not say, for which NVDA asks the object's
    /// document (`nvda/source/NVDAObjects/UIA/__init__.py` 2105 to 2119).
    ValueIsReadOnly,
    /// The class name of the object's own window, or of its nearest
    /// ancestor's, as NVDA's `windowClassName` is: read from Windows with
    /// no call into the application.
    WindowClass,
    /// For a classic .NET Framework Windows Forms combo box (NVDA's
    /// `_NetFrameworkWinFormsComboBox`), the window of its drop-down list,
    /// by `GetComboBoxInfo`; absent for any other object.
    ComboBoxList,
    /// How many children an expanded tree view item holds, which Core says
    /// as the focus newly expands, as NVDA's `SysTreeView32` item counts
    /// its children with the control's messages
    /// (`nvda/source/NVDAObjects/IAccessible/sysTreeView32.py` 171 to 187,
    /// `TreeViewItem._get_childCount`, and 216 to 226, `event_stateChange`).
    ChildCount,
    /// The MSAA ids an object was reached at after NVDA's focus redirect,
    /// with the child id the reader holds it by; read with no call. This
    /// and the two after it are read for a batch's operations alone,
    /// declared with the request list's contract before the readers read
    /// them (Claude, 2026-11-21).
    MsaaAddress,
    /// Whether the object's own window, or its nearest ancestor's, is
    /// visible, read from Windows with no call into the application.
    WindowShown,
    /// Whether UI Automation counts the object both a control and a
    /// content element.
    IsContent,
    /// Whether the object's own window, or its nearest ancestor's, has a
    /// system menu (`WS_SYSMENU`), read from Windows with no call into the
    /// application; absent for a UI Automation object. NVDA's MSAA
    /// top-level client is presentable by it.
    SystemMenu,
    /// The provider probe of the object's window, timed from its start:
    /// whether the window has a UI Automation provider NVDA uses
    /// (`docs/parity/backends.md`, "The UIA provider probe"); absent for a
    /// UI Automation object. Read for the focus job alone, which writes
    /// Core's verdict from it as it writes a walk's probes (Claude,
    /// 2026-12-06).
    UiaProvider,
    /// The keyboard shortcut of an object whose role is a list, and none for
    /// any other: what an entered ancestor's speech says of a shortcut
    /// (`speech/speech.py` 969 to 976), read without a call for any other role.
    ListShortcut,
    /// The child count of a generic client: an MSAA client object at child 0
    /// whose MSAA role is client, which NVDA classes by its child count;
    /// absent for any other object, and for a UI Automation element.
    ClientChildCount,
    /// The UI framework the object is made with, as UI Automation's
    /// `FrameworkId` names it.
    FrameworkId,
    /// UI Automation's description of the providers that serve the object.
    ProviderDescription,
    /// Whether UI Automation says that the object is off screen: cached with an
    /// event whose states are not, as NVDA says nothing of a progress bar that
    /// is (`nvda/source/NVDAObjects/behaviors.py` 44 to 52).
    Offscreen,
    /// What the application says of the state of an object's item, as UI
    /// Automation's `ItemStatus` gives it (`nvda/source/UIAHandler/__init__.py`
    /// 236): told as the focus's changes, and read in no read set.
    ItemStatus,
    /// UI Automation's own number for the control's type, before it is a role:
    /// a custom control's when the provider gives none, so never missing.
    ControlType,
    /// How many rows a grid's cell spans: none when the cell gives none, which
    /// NVDA takes as one (`nvda/source/NVDAObjects/UIA/__init__.py` 2252).
    RowSpan,
    /// How many columns a grid's cell spans, as [`Self::RowSpan`] (2289).
    ColumnSpan,
    /// The control type's name in the application's own words, as UI
    /// Automation's `LocalizedControlType` gives it: empty when none.
    LocalizedControlType,
    /// The ARIA roles of an element of a web page, as UI Automation's
    /// `AriaRole` gives them, several with spaces between: empty when none
    /// (`nvda/source/NVDAObjects/UIA/web.py` 361 and 427).
    AriaRole,
    /// The ARIA properties of an element of a web page, as UI Automation's
    /// `AriaProperties` gives them, `name=value` with semicolons between: empty
    /// when none (`nvda/source/NVDAObjects/UIA/web.py` 385 to 418).
    AriaProperties,
    /// UI Automation's number for the landmark an element is: none for one that
    /// is none, its number then 0 (`nvda/source/NVDAObjects/UIA/web.py` 421 to
    /// 423).
    LandmarkType,
    /// Whether UI Automation's table pattern is available, by which NVDA tells
    /// a table from a grid used for layout
    /// (`nvda/source/NVDAObjects/UIA/chromium.py` 55).
    HasTablePattern,
    /// Whether UI Automation's invoke pattern is available, by which NVDA says
    /// "clickable" of a static text, a grouping, a section or a graphic of a web
    /// page (`nvda/source/NVDAObjects/UIA/web.py` 370 to 383).
    HasInvokePattern,
    /// How many items are selected in what manages the selection of an item, as UI
    /// Automation's second selection pattern counts them: none for one that names no
    /// such container, or whose container has no such pattern. NVDA leaves "selected"
    /// out of a focus that is the only one (`nvda/source/speech/speech.py` 797 to 816).
    SelectedInContainer,
    /// Whether the text of a control can be selected, as its UI Automation text
    /// pattern says (`SupportedTextSelection`): none for one whose role alone
    /// makes its text navigable ([`Role::has_navigable_text`]) or that has no
    /// text pattern, which are not asked. NVDA gives the caret keys to one whose
    /// text can be (`nvda/source/NVDAObjects/UIA/__init__.py` 1481 to 1491).
    ///
    /// [`Role::has_navigable_text`]: crate::Role::has_navigable_text
    TextCanBeSelected,
    /// How many lines a control's window says it has (`EM_GETLINECOUNT`), read
    /// only where NVDA reads it: the window's caret is in it and blinks, and
    /// nothing else makes the control one that edits text. None anywhere else, and
    /// of a window read plain, as a hung one is, which is not asked.
    /// NVDA takes a window with lines as an edit field it does not know, and one
    /// with none as drawn text (`nvda/source/NVDAObjects/window/__init__.py` 138
    /// to 148).
    WindowLineCount,
    /// The runtime id of the grid a cell is in, which tells which table it is:
    /// NVDA's `tableID` (`nvda/source/NVDAObjects/UIA/__init__.py` 2322 to
    /// 2334). None for what is no cell.
    ContainingGrid,
    /// The texts of a cell's row headers but itself, with spaces between, those
    /// with none left out: NVDA's `rowHeaderText`
    /// (`nvda/source/NVDAObjects/UIA/__init__.py` 2266 to 2281). None for what
    /// is no cell of a table. Reading it calls the application for each header.
    RowHeaderText,
    /// The texts of a cell's column headers, as [`Self::RowHeaderText`] (2294 to
    /// 2309).
    ColumnHeaderText,
    /// The control id of the object's own window, or of its nearest
    /// ancestor's, 0 for a window with none: NVDA's `windowControlID`, read
    /// from Windows with no call into the application.
    WindowControlId,
    /// The class name of the parent of the object's own window, or of its
    /// nearest ancestor's, none for a window with no parent: read from
    /// Windows with no call into the application.
    ParentWindowClass,
    /// The class name of the top-level window of the object's own window, or of
    /// its nearest ancestor's: read from Windows with no call into the
    /// application.
    TopLevelWindowClass,
    /// The runtime ids of the elements it controls (`ControllerFor`), as a
    /// search box controls its suggestions (`nvda/source/NVDAObjects/__init__.py`
    /// 1314). None for one that names none.
    ControllerFor,
    /// How urgent the changes of a live region are, none for an element that
    /// does not say.
    LiveSetting,
    /// The state its legacy MSAA pattern gives, as MSAA's own bits: what NVDA
    /// reads the checked state of a Windows Forms menu item from
    /// (`nvda/source/NVDAObjects/UIA/__init__.py` 2627 to 2643). UI Automation
    /// makes one itself for an element with no such pattern.
    LegacyState,
    /// The description its legacy MSAA pattern gives (2645 to 2663).
    LegacyDescription,
    /// The attributes an `IAccessible2` object gives of itself, NVDA's
    /// `IA2Attributes` (`NVDAObjects/IAccessible/__init__.py` 1447 to 1457).
    Ia2Attributes,
    /// An `IAccessible2` object's number in its window, NVDA's `IA2UniqueID`
    /// (825).
    Ia2UniqueId,
    /// Whether an MSAA object says that something inside it has the keyboard
    /// focus (`accFocus`), and not only itself: what NVDA's Acrobat support
    /// asks of a document (`nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py`
    /// 259 to 270).
    FocusInside,
    /// Whether an MSAA object's window has the keyboard focus of the thread
    /// that owns it, another program in front or not: what NVDA asks of
    /// Office's dialogs
    /// (`nvda/source/NVDAObjects/IAccessible/msOffice.py` 20 to 25), read from
    /// Windows with no call into the application.
    WindowFocused,
}

impl PropertyId {
    /// This property's entry in the table.
    #[must_use]
    pub const fn entry(self) -> &'static PropertyEntry {
        match self {
            Self::Name => &NAME,
            Self::Role => &ROLE,
            Self::Value => &VALUE,
            Self::States => &STATES,
            Self::Description => &DESCRIPTION,
            Self::KeyboardShortcut => &KEYBOARD_SHORTCUT,
            Self::PositionInSet => &POSITION_IN_SET,
            Self::SetSize => &SET_SIZE,
            Self::Level => &LEVEL,
            Self::Rect => &RECT,
            Self::ClassName => &CLASS_NAME,
            Self::AutomationId => &AUTOMATION_ID,
            Self::NativeWindow => &NATIVE_WINDOW,
            Self::Process => &PROCESS,
            Self::RuntimeId => &RUNTIME_ID,
            Self::HasKeyboardFocus => &HAS_KEYBOARD_FOCUS,
            Self::HasTextPattern => &HAS_TEXT_PATTERN,
            Self::RangeValue => &RANGE_VALUE,
            Self::Cell => &CELL,
            Self::TableCounts => &TABLE_COUNTS,
            Self::ValueFromSelection => &VALUE_FROM_SELECTION,
            Self::Suggestions => &SUGGESTIONS,
            Self::HasValuePattern => &HAS_VALUE_PATTERN,
            Self::ValueIsReadOnly => &VALUE_IS_READ_ONLY,
            Self::WindowClass => &WINDOW_CLASS,
            Self::ComboBoxList => &COMBO_BOX_LIST,
            Self::ChildCount => &CHILD_COUNT,
            Self::MsaaAddress => &MSAA_ADDRESS,
            Self::WindowShown => &WINDOW_SHOWN,
            Self::IsContent => &IS_CONTENT,
            Self::SystemMenu => &SYSTEM_MENU,
            Self::UiaProvider => &UIA_PROVIDER,
            Self::ListShortcut => &LIST_SHORTCUT,
            Self::ClientChildCount => &CLIENT_CHILD_COUNT,
            Self::FrameworkId => &FRAMEWORK_ID,
            Self::ProviderDescription => &PROVIDER_DESCRIPTION,
            Self::Offscreen => &OFFSCREEN,
            Self::ItemStatus => &ITEM_STATUS,
            Self::ControlType => &CONTROL_TYPE,
            Self::RowSpan => &ROW_SPAN,
            Self::ColumnSpan => &COLUMN_SPAN,
            Self::LocalizedControlType => &LOCALIZED_CONTROL_TYPE,
            Self::AriaRole => &ARIA_ROLE,
            Self::AriaProperties => &ARIA_PROPERTIES,
            Self::LandmarkType => &LANDMARK_TYPE,
            Self::HasTablePattern => &HAS_TABLE_PATTERN,
            Self::HasInvokePattern => &HAS_INVOKE_PATTERN,
            Self::SelectedInContainer => &SELECTED_IN_CONTAINER,
            Self::TextCanBeSelected => &TEXT_CAN_BE_SELECTED,
            Self::WindowLineCount => &WINDOW_LINE_COUNT,
            Self::ContainingGrid => &CONTAINING_GRID,
            Self::RowHeaderText => &ROW_HEADER_TEXT,
            Self::ColumnHeaderText => &COLUMN_HEADER_TEXT,
            Self::WindowControlId => &WINDOW_CONTROL_ID,
            Self::ParentWindowClass => &PARENT_WINDOW_CLASS,
            Self::TopLevelWindowClass => &TOP_LEVEL_WINDOW_CLASS,
            Self::ControllerFor => &CONTROLLER_FOR,
            Self::LiveSetting => &LIVE_SETTING,
            Self::LegacyState => &LEGACY_STATE,
            Self::LegacyDescription => &LEGACY_DESCRIPTION,
            Self::Ia2Attributes => &IA2_ATTRIBUTES,
            Self::Ia2UniqueId => &IA2_UNIQUE_ID,
            Self::FocusInside => &FOCUS_INSIDE,
            Self::WindowFocused => &WINDOW_FOCUSED,
        }
    }

    /// The property whose entry is named `name`, as an extension names it
    /// at run time; `None` for a name the table does not declare.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        PROPERTIES
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.id)
    }
}

/// The type of a property's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValueKind {
    /// A string.
    Text,
    /// A [`Role`](crate::tree::Role).
    Role,
    /// A [`StateSet`](crate::tree::StateSet).
    States,
    /// A count or a one-based position.
    Count,
    /// A whole number that is a name rather than a count, such as a control
    /// type or a control id.
    Integer,
    /// Yes or no.
    Flag,
    /// A [`Rect`](crate::tree::Rect).
    Rect,
    /// A [`WindowHandle`](crate::event::WindowHandle).
    Window,
    /// A [`Pid`](crate::event::Pid).
    Process,
    /// A [`RuntimeId`].
    RuntimeId,
    /// Several of them.
    RuntimeIds,
    /// A [`LiveSetting`](crate::LiveSetting).
    LiveSetting,
    /// A [`Number`].
    Number,
    /// A [`CellPosition`](crate::tree::CellPosition).
    Cell,
    /// A [`TableCounts`](crate::tree::TableCounts).
    TableCounts,
    /// A [`HeldIds`](crate::objects::HeldIds).
    MsaaAddress,
    /// A [`Probe`].
    Probe,
    /// `IAccessible2`'s attributes.
    Attributes,
}

/// Which APIs can read a property: a name-level fact, by which a read is
/// typed by the API of the node it asks ([`PropertyEntry::apis`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropertyApis {
    /// UI Automation reads it.
    pub uia: bool,
    /// MSAA reads it.
    pub msaa: bool,
    /// `IAccessible2` reads it. None does until `IAccessible2` is read
    /// (milestone M7).
    pub ia2: bool,
}

impl PropertyApis {
    /// UI Automation and MSAA.
    pub const UIA_AND_MSAA: Self = Self {
        uia: true,
        msaa: true,
        ia2: false,
    };
    /// UI Automation alone.
    pub const UIA: Self = Self {
        uia: true,
        msaa: false,
        ia2: false,
    };
    /// `IAccessible2` alone.
    pub const IA2: Self = Self {
        uia: false,
        msaa: false,
        ia2: true,
    };
    /// MSAA alone.
    pub const MSAA: Self = Self {
        uia: false,
        msaa: true,
        ia2: false,
    };
}

/// One property's entry: everything about it, declared in one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyEntry {
    /// The property.
    pub id: PropertyId,
    /// Its name, as an extension names it.
    pub name: &'static str,
    /// The type of its value.
    pub kind: ValueKind,
    /// Which APIs can read it.
    pub apis: PropertyApis,
    /// The setting that switches it, `None` for one every read that names
    /// it takes: a read leaves it out while its setting is off.
    pub detail: Option<NodeDetail>,
}

/// A node detail a setting switches: a read leaves out the properties of
/// one whose setting is off, so its call is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NodeDetail {
    /// The description.
    Description,
    /// The keyboard shortcut.
    KeyboardShortcut,
    /// The position in the set and the set's size.
    Position,
    /// The nesting level.
    Level,
    /// A table cell's row and column.
    Cell,
}

impl NodeDetail {
    /// Every detail, in declaration order.
    pub const ALL: [Self; 5] = [
        Self::Description,
        Self::KeyboardShortcut,
        Self::Position,
        Self::Level,
        Self::Cell,
    ];

    const fn bit(self) -> u8 {
        match self {
            Self::Description => 1 << 0,
            Self::KeyboardShortcut => 1 << 1,
            Self::Position => 1 << 2,
            Self::Level => 1 << 3,
            Self::Cell => 1 << 4,
        }
    }
}

/// A set of [`NodeDetail`]s, stored as a bitmask: the details the settings
/// ask for, from which Core builds a read's property set
/// ([`NodeDetailSet::choose`]), and the details a read's property set
/// names ([`NodeDetailSet::named_by`]), which the reader fetches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeDetailSet(u8);

impl NodeDetailSet {
    /// No detail.
    pub const NONE: Self = Self(0);
    /// Every detail.
    pub const ALL: Self = Self::of(&NodeDetail::ALL);

    /// The set of `details`.
    #[must_use]
    pub const fn of(mut details: &[NodeDetail]) -> Self {
        let mut bits = 0;
        while let [first, rest @ ..] = details {
            bits |= first.bit();
            details = rest;
        }
        Self(bits)
    }

    /// Whether `detail` is in the set.
    #[must_use]
    pub const fn contains(self, detail: NodeDetail) -> bool {
        self.0 & detail.bit() != 0
    }

    /// This set without `detail`.
    #[must_use]
    pub const fn without(self, detail: NodeDetail) -> Self {
        Self(self.0 & !detail.bit())
    }

    /// The details `set` names: each whose properties it holds one of.
    #[must_use]
    pub fn named_by(set: &[PropertyId]) -> Self {
        Self(
            set.iter()
                .filter_map(|id| id.entry().detail)
                .fold(0, |bits, detail| bits | detail.bit()),
        )
    }

    /// `base` less the properties of the details not in this set: the
    /// property set a read takes under the settings this set holds.
    #[must_use]
    pub fn choose(self, base: &[PropertyId]) -> Vec<PropertyId> {
        base.iter()
            .copied()
            .filter(|id| id.entry().detail.is_none_or(|detail| self.contains(detail)))
            .collect()
    }
}

/// One property as a type, so that a set's field has the property's value
/// type. Implemented by the markers in [`props`].
pub trait Property {
    /// The property.
    const ID: PropertyId;
    /// The type of its value.
    type Value;
    /// `value` as this property's value, `None` when it is of another
    /// type.
    fn take(value: PropertyValue) -> Option<Self::Value>;
    /// This property's value as it travels.
    fn give(value: Self::Value) -> PropertyValue;
}

/// A set of properties fixed at compile time, declared with
/// [`property_set!`](crate::property_set): a struct with one field per
/// property, each `None` when the object has no value for it.
pub trait PropertySet: Sized {
    /// The set's properties, in the order of its fields.
    const PROPERTIES: &'static [PropertyId];

    /// The answer to a read of this set, parsed once: every property of
    /// the set answered exactly once, with a value of its type, and
    /// nothing else.
    ///
    /// # Errors
    ///
    /// [`SetMismatch`] when `values` are not that answer.
    fn parse(values: PropertyValues) -> Result<Self, SetMismatch>;

    /// The set's values as they travel.
    fn into_values(self) -> PropertyValues;
}

/// Checks that `values` answer exactly `properties`, each once and of its
/// declared type, and returns them in the order of `properties`.
///
/// # Errors
///
/// [`SetMismatch`] when they do not.
pub fn answers_in_order(
    properties: &[PropertyId],
    values: PropertyValues,
) -> Result<Vec<Option<PropertyValue>>, SetMismatch> {
    let mut slots: Vec<Option<Option<PropertyValue>>> = vec![None; properties.len()];
    for answer in values.0 {
        let place = properties
            .iter()
            .position(|id| *id == answer.id)
            .ok_or(SetMismatch::Unasked(answer.id))?;
        if let Some(value) = &answer.value {
            let declared = answer.id.entry().kind;
            if value.kind() != declared {
                return Err(SetMismatch::WrongKind {
                    id: answer.id,
                    found: value.kind(),
                });
            }
        }
        let slot = slots
            .get_mut(place)
            .ok_or(SetMismatch::Unasked(answer.id))?;
        if slot.is_some() {
            return Err(SetMismatch::Repeated(answer.id));
        }
        *slot = Some(answer.value);
    }
    properties
        .iter()
        .zip(slots)
        .map(|(id, slot)| slot.ok_or(SetMismatch::Missing(*id)))
        .collect()
}

/// Declares a set of properties fixed at compile time: a struct with one
/// field per property, typed by the property's value, and its
/// [`PropertySet`] implementation.
///
/// ```
/// use verbatim_model::property::{PropertySet, props};
///
/// verbatim_model::property_set! {
///     /// What a rule reads.
///     pub struct Named {
///         name: props::Name,
///         role: props::Role,
///     }
/// }
///
/// assert_eq!(Named::PROPERTIES.len(), 2);
/// ```
#[macro_export]
macro_rules! property_set {
    (
        $(#[$doc:meta])*
        $vis:vis struct $set:ident {
            $( $(#[$field_doc:meta])* $field:ident : $property:ty ),+ $(,)?
        }
    ) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq)]
        $vis struct $set {
            $(
                $(#[$field_doc])*
                pub $field: ::core::option::Option<
                    <$property as $crate::property::Property>::Value
                >,
            )+
        }

        impl $crate::property::PropertySet for $set {
            const PROPERTIES: &'static [$crate::property::PropertyId] = &[
                $( <$property as $crate::property::Property>::ID ),+
            ];

            fn parse(
                values: $crate::property::PropertyValues,
            ) -> ::core::result::Result<Self, $crate::property::SetMismatch> {
                let mut answers =
                    $crate::property::answers_in_order(Self::PROPERTIES, values)?.into_iter();
                ::core::result::Result::Ok(Self {
                    $(
                        $field: match answers.next() {
                            ::core::option::Option::Some(::core::option::Option::Some(value)) => {
                                let found = value.kind();
                                ::core::option::Option::Some(
                                    <$property as $crate::property::Property>::take(value)
                                        .ok_or($crate::property::SetMismatch::WrongKind {
                                            id: <$property as $crate::property::Property>::ID,
                                            found,
                                        })?,
                                )
                            }
                            ::core::option::Option::Some(::core::option::Option::None) => {
                                ::core::option::Option::None
                            }
                            ::core::option::Option::None => {
                                return ::core::result::Result::Err(
                                    $crate::property::SetMismatch::Missing(
                                        <$property as $crate::property::Property>::ID,
                                    ),
                                );
                            }
                        },
                    )+
                })
            }

            fn into_values(self) -> $crate::property::PropertyValues {
                $crate::property::PropertyValues(::std::vec![
                    $(
                        $crate::property::PropertyAnswer {
                            id: <$property as $crate::property::Property>::ID,
                            value: self.$field.map(
                                <$property as $crate::property::Property>::give,
                            ),
                        }
                    ),+
                ])
            }
        }
    };
}

#[cfg(test)]
mod tests;
