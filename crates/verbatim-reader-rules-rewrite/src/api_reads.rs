//! How each API reads each property: the readers' half of the property
//! table (`verbatim_model::property`), declared as exhaustive matches over
//! [`PropertyId`], so a new property names its reads here or does not
//! compile, and held by a check made as the crate compiles to agree with
//! each entry's `apis`: a property an API reads has that API's read here,
//! and one it does not has none.
//!
//! A typed property ([`UiaProperty`], [`MsaaProperty`]) is made only from
//! an id whose entry names its API, so its read here is always there; the
//! lookup by one ([`uia_read`], [`msaa_read`]) is still an `Option`, and its
//! `None`, which the compile-time check rules out, is the one defect arm of
//! each API.

use verbatim_log::{self as log, Category};
use verbatim_model::property::{PROPERTIES, PropertyId, ValueKind};
use verbatim_protocol::peer::{CachedId, Ia2Property, MsaaProperty, UiaProperty};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::values::uia;

/// How UI Automation reads a property: from the element's cache and the
/// windows' own facts alone, or by a read of its own that calls into the
/// application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiaRead {
    /// From the cache, as [`cached`] says.
    Cached(CachedId),
    /// The `Value` pattern's value, else the range value as text: from the
    /// cache, but for a combo box or a looping selector's list with no
    /// `Value` pattern, whose value is the live name of its first selected
    /// element.
    Value,
    /// The runtime id, by `GetRuntimeId`.
    RuntimeId,
    /// Absent unless the text pattern is available or the automation id
    /// is `SearchTextBox` or `TextBox`; then whether the controller-for
    /// relation names any element.
    Suggestions,
    /// The runtime id, by `GetRuntimeId`, of the grid the cache names, with no
    /// call into the application.
    ContainingGrid,
    /// How many are selected in the selection container the cache names, by one
    /// call on it.
    SelectedInContainer,
    /// Whether its text can be selected, by a call for its text pattern and one
    /// on it, of an element whose cache says it has one and no navigable role.
    TextCanBeSelected,
    /// The lines its window says it has, of an element that is a window whose
    /// caret blinks and that nothing else makes one that edits text.
    WindowLineCount,
    /// The runtime id of each element the controller-for relation names in the cache,
    /// absent when it names none.
    ControllerFor,
    /// The text of each header of its row the cache names but itself, by calls
    /// on each header.
    RowHeaderText,
    /// The same of its column's headers.
    ColumnHeaderText,
}

impl UiaRead {
    /// The UI Automation property ids its entry caches: none for the
    /// runtime id, which is a call of its own.
    #[must_use]
    pub const fn ids(self) -> &'static [UiaPropertyId] {
        match self {
            Self::Cached(id) => cached(id).ids,
            Self::Value => &[uia::VALUE],
            Self::RuntimeId => &[],
            Self::Suggestions => &[uia::HAS_TEXT, uia::AUTOMATION_ID, uia::CONTROLLER_FOR],
            Self::ContainingGrid => &[uia::CONTAINING_GRID],
            Self::SelectedInContainer => &[uia::SELECTION_CONTAINER],
            Self::TextCanBeSelected | Self::WindowLineCount => &[uia::HAS_TEXT],
            Self::ControllerFor => &[uia::CONTROLLER_FOR],
            Self::RowHeaderText => &[uia::ROW_HEADER_ITEMS],
            Self::ColumnHeaderText => &[uia::COLUMN_HEADER_ITEMS],
        }
    }

    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Cached(id) => cached(id).conversion.gives(),
            Self::Value | Self::RowHeaderText | Self::ColumnHeaderText => ValueKind::Text,
            Self::RuntimeId | Self::ContainingGrid => ValueKind::RuntimeId,
            Self::ControllerFor => ValueKind::RuntimeIds,
            Self::SelectedInContainer | Self::WindowLineCount => ValueKind::Count,
            Self::Suggestions | Self::TextCanBeSelected => ValueKind::Flag,
        }
    }

    /// Whether an element that is there can have none, which a text but the
    /// value answers as an empty one:
    /// false for a read of the nearest window's facts from Windows, absent
    /// only when that window is gone, but for its parent's class; for whether
    /// it is content, which it is unless it says not; for whether it is off
    /// screen, which it is not unless it says so; and for the description of
    /// its provider, its process and its legacy state, which UI Automation makes
    /// for every element.
    #[must_use]
    pub const fn can_miss(self) -> bool {
        !matches!(
            self,
            Self::Cached(
                CachedId::WindowClass
                    | CachedId::WindowShown
                    | CachedId::WindowControlId
                    | CachedId::TopLevelWindowClass
                    | CachedId::IsContent
                    | CachedId::ProviderDescription
                    | CachedId::Process
                    | CachedId::LegacyState
                    | CachedId::Offscreen
            )
        )
    }
}

/// How a property is read from the cache: the UI Automation property ids
/// cached for it, and how their values become the property's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CachedRead {
    /// The ids, in the order the conversion reads them.
    pub ids: &'static [UiaPropertyId],
    /// How their values become the property's value.
    pub conversion: UiaConversion,
}

/// How cached UI Automation values become a property's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiaConversion {
    /// The one string, empty for an element that gives none.
    Text,
    /// The first of the strings that is not empty, else an empty one.
    FirstText,
    /// The access key and the accelerator key, without one that is empty.
    Shortcut,
    /// As [`Self::Shortcut`], of an element whose role is a list; absent
    /// for any other.
    ListShortcut,
    /// The control type mapped to a [`verbatim_model::Role`].
    ControlTypeToRole,
    /// The state properties and pattern availabilities mapped to a
    /// [`verbatim_model::StateSet`].
    States,
    /// The one integer, absent when zero, as a count.
    Count,
    /// The one boolean.
    Flag,
    /// The bounding rectangle.
    Rect,
    /// The native window handle, absent when zero.
    Window,
    /// The process id.
    Process,
    /// The one double.
    Number,
    /// The grid item's row and column, made one-based.
    Cell,
    /// The grid's row and column counts.
    TableCounts,
    /// A combo box's control type with no `Value` pattern, or a list whose
    /// class name holds `LoopingSelector`.
    ValueFromSelection,
    /// The class name of the native window handle's window, else of the
    /// nearest ancestor's window the reader knows, by `GetClassName`.
    NearestWindowClass,
    /// NVDA's test for a classic .NET Framework Windows Forms combo box:
    /// a combo box's control type, framework `WinForm`, its window's class
    /// normalized to `COMBOBOX`, a provider description naming
    /// `System.Windows.Forms, Version=4.0.0.0`, the `Value` pattern and no
    /// `Selection` pattern; then its window's `GetComboBoxInfo` list.
    WinFormsComboBoxList,
    /// Whether the native window handle's window, else the nearest
    /// ancestor's window the reader knows, is visible, by
    /// `IsWindowVisible`.
    NearestWindowShown,
    /// Whether both booleans, the control and the content element's, are
    /// true.
    ControlAndContent,
    /// The control type's own number, a custom control's for an element whose
    /// provider gives none: UI Automation's default, which NVDA's
    /// `cachedControlType` answers.
    ControlType,
    /// The landmark's own number, absent when zero.
    LandmarkType,
    /// The control id of the native window handle's window, else of the
    /// nearest ancestor's window the reader knows, by `GetDlgCtrlID`.
    NearestWindowControlId,
    /// The class name of that window's parent, by `GetAncestor` and
    /// `GetClassName`, absent for a window with no parent.
    NearestWindowParentClass,
    /// The class name of its top-level window, by `GetAncestor` and
    /// `GetClassName`.
    NearestWindowTopLevelClass,
    /// The one integer, absent when the provider gives none.
    Integer,
    /// The live setting's number, absent when the provider gives none.
    LiveSetting,
}

impl UiaConversion {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Text
            | Self::FirstText
            | Self::Shortcut
            | Self::ListShortcut
            | Self::NearestWindowClass
            | Self::NearestWindowParentClass
            | Self::NearestWindowTopLevelClass => ValueKind::Text,
            Self::ControlType
            | Self::LandmarkType
            | Self::NearestWindowControlId
            | Self::Integer => ValueKind::Integer,
            Self::LiveSetting => ValueKind::LiveSetting,
            Self::ControlTypeToRole => ValueKind::Role,
            Self::States => ValueKind::States,
            Self::Count => ValueKind::Count,
            Self::Flag
            | Self::ValueFromSelection
            | Self::NearestWindowShown
            | Self::ControlAndContent => ValueKind::Flag,
            Self::Rect => ValueKind::Rect,
            Self::Window | Self::WinFormsComboBoxList => ValueKind::Window,
            Self::Process => ValueKind::Process,
            Self::Number => ValueKind::Number,
            Self::Cell => ValueKind::Cell,
            Self::TableCounts => ValueKind::TableCounts,
        }
    }
}

/// How MSAA reads a property: an `IAccessible` call, or a read of the
/// window the object is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MsaaRead {
    /// `accName`.
    Name,
    /// `accRole`, mapped to a [`verbatim_model::Role`].
    Role,
    /// `accValue`.
    Value,
    /// `accState`, mapped to a [`verbatim_model::StateSet`].
    State,
    /// `accDescription`.
    Description,
    /// `accKeyboardShortcut`.
    KeyboardShortcut,
    /// `accKeyboardShortcut` of an object whose role is a list, its role
    /// read first; absent for any other.
    ListShortcut,
    /// The lines its window says it has, of a window's client object whose
    /// caret blinks in it and whose class does not edit text.
    WindowLineCount,
    /// `accChildCount` of a generic client, its role read first; absent for
    /// any other object.
    ClientChildCount,
    /// Whether `accFocus` names something but the object itself; false for a
    /// simple child, which holds nothing, with no call.
    FocusInside,
    /// `accLocation`.
    Location,
    /// A fact of the window the object is in, read from the window alone,
    /// so that it needs no object.
    OfWindow(WindowRead),
    /// A `SysTreeView32` item's children, counted by the control's
    /// messages from its first child (`TVGN_CHILD`) through each next
    /// sibling (`TVGN_NEXT`); absent for any other object.
    TreeViewChildCount,
    /// The ids the object was reached at, with the child id it is held by:
    /// no call.
    Address,
    /// A part of an item's place among its siblings and its level, for the
    /// classes NVDA gives one: a list view's item and a tree view's item.
    Place(PlacePart),
}

/// A part of an MSAA item's place ([`MsaaRead::Place`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlacePart {
    /// Its place among its siblings, from 1.
    Index,
    /// How many siblings it has, itself included.
    Total,
    /// Its level in a tree, from 1.
    Level,
}

/// A fact of an object's window that MSAA reads ([`MsaaRead::OfWindow`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowRead {
    /// The window the object is in, from `WindowFromAccessibleObject`.
    Handle,
    /// The window's process.
    Process,
    /// The window's class name.
    Class,
    /// Whether the window is visible, by `IsWindowVisible`.
    Shown,
    /// Whether the window has a system menu, by its style's `WS_SYSMENU`.
    SystemMenu,
    /// The window's provider probe, with its start.
    Provider,
    /// The window's control id, by `GetDlgCtrlID`.
    ControlId,
    /// The class name of the window's parent, absent for one with none.
    ParentClass,
    /// The class name of the window's top-level window.
    TopLevelClass,
    /// Whether the window has the keyboard focus of the thread that owns it, by
    /// `GetGUIThreadInfo`.
    Focused,
}

impl MsaaRead {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Name
            | Self::Value
            | Self::Description
            | Self::KeyboardShortcut
            | Self::ListShortcut
            | Self::OfWindow(
                WindowRead::Class | WindowRead::ParentClass | WindowRead::TopLevelClass,
            ) => ValueKind::Text,
            Self::OfWindow(WindowRead::ControlId) => ValueKind::Integer,
            Self::Role => ValueKind::Role,
            Self::State => ValueKind::States,
            Self::Location => ValueKind::Rect,
            Self::OfWindow(WindowRead::Handle) => ValueKind::Window,
            Self::OfWindow(WindowRead::Process) => ValueKind::Process,
            Self::FocusInside
            | Self::OfWindow(WindowRead::Shown | WindowRead::SystemMenu | WindowRead::Focused) => {
                ValueKind::Flag
            }
            Self::OfWindow(WindowRead::Provider) => ValueKind::Probe,
            Self::TreeViewChildCount
            | Self::ClientChildCount
            | Self::WindowLineCount
            | Self::Place(_) => ValueKind::Count,
            Self::Address => ValueKind::MsaaAddress,
        }
    }

    /// Whether the read can find no value while its object is there: false
    /// for a read of the object's window from Windows or of the ids it was
    /// reached at, so that each is absent only when its object or window is
    /// gone. The provider probe can miss, as its window may not answer in
    /// time, and the parent's class, as a window may have no parent.
    #[must_use]
    pub const fn can_miss(self) -> bool {
        !matches!(
            self,
            Self::OfWindow(
                WindowRead::Handle
                    | WindowRead::Class
                    | WindowRead::Shown
                    | WindowRead::SystemMenu
                    | WindowRead::ControlId
                    | WindowRead::TopLevelClass
                    | WindowRead::Focused
            ) | Self::Address
                | Self::FocusInside
        )
    }

    /// Whether the read is a call to the object itself, so that it fails as
    /// every such call does once the object has gone: false for a read of
    /// its window from Windows, of the ids it was reached at, or by its
    /// window's messages.
    #[must_use]
    pub const fn calls_the_object(self) -> bool {
        !matches!(
            self,
            Self::OfWindow(_) | Self::Address | Self::TreeViewChildCount | Self::WindowLineCount
        )
    }
}

/// How `IAccessible2` reads a property that MSAA has none of. Neither can
/// miss: an object that gives no attributes answers an empty set. What both
/// read, the role, the states and the place, is an [`MsaaRead`], which asks an
/// `IAccessible2` object through it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ia2Read {
    /// `attributes`, taken apart as NVDA's `splitIA2Attribs` does.
    Attributes,
    /// `uniqueID`.
    UniqueId,
}

impl Ia2Read {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Attributes => ValueKind::Attributes,
            Self::UniqueId => ValueKind::Integer,
        }
    }
}

/// How the cached property `id` is read: exhaustive, so a new one names its
/// read here.
#[must_use]
pub const fn cached(id: CachedId) -> CachedRead {
    let (ids, conversion): (&'static [UiaPropertyId], UiaConversion) = match id {
        CachedId::Name => (&[uia::NAME], UiaConversion::Text),
        CachedId::Role => (&[uia::CONTROL_TYPE], UiaConversion::ControlTypeToRole),
        CachedId::States => (
            &[
                uia::HAS_KEYBOARD_FOCUS,
                uia::IS_KEYBOARD_FOCUSABLE,
                uia::IS_ENABLED,
                uia::TOGGLE_STATE,
                uia::EXPAND_STATE,
                uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE,
                uia::IS_SELECTED,
                uia::CAN_SELECT_MULTIPLE,
                uia::IS_PASSWORD,
                uia::IS_REQUIRED,
                uia::IS_DATA_VALID,
                uia::VALUE_IS_READ_ONLY,
                uia::ANNOTATION_TYPES,
                uia::IS_GRABBED,
            ],
            UiaConversion::States,
        ),
        CachedId::Description => (
            &[uia::FULL_DESCRIPTION, uia::HELP_TEXT],
            UiaConversion::FirstText,
        ),
        CachedId::KeyboardShortcut => (
            &[uia::ACCESS_KEY, uia::ACCELERATOR_KEY],
            UiaConversion::Shortcut,
        ),
        CachedId::PositionInSet => (&[uia::POSITION_IN_SET], UiaConversion::Count),
        CachedId::SetSize => (&[uia::SIZE_OF_SET], UiaConversion::Count),
        CachedId::Level => (&[uia::LEVEL], UiaConversion::Count),
        CachedId::Rect => (&[uia::BOUNDING_RECTANGLE], UiaConversion::Rect),
        CachedId::ClassName => (&[uia::CLASS_NAME], UiaConversion::Text),
        CachedId::AutomationId => (&[uia::AUTOMATION_ID], UiaConversion::Text),
        CachedId::NativeWindow => (&[uia::NATIVE_WINDOW], UiaConversion::Window),
        CachedId::Process => (&[uia::PROCESS_ID], UiaConversion::Process),
        CachedId::HasKeyboardFocus => (&[uia::HAS_KEYBOARD_FOCUS], UiaConversion::Flag),
        CachedId::HasTextPattern => (&[uia::HAS_TEXT], UiaConversion::Flag),
        CachedId::RangeValue => (&[uia::RANGE_VALUE], UiaConversion::Number),
        CachedId::Cell => (
            &[uia::GRID_ITEM_ROW, uia::GRID_ITEM_COLUMN],
            UiaConversion::Cell,
        ),
        CachedId::TableCounts => (
            &[uia::GRID_ROW_COUNT, uia::GRID_COLUMN_COUNT],
            UiaConversion::TableCounts,
        ),
        CachedId::ValueFromSelection => (
            &[
                uia::CONTROL_TYPE,
                uia::CLASS_NAME,
                uia::IS_VALUE_PATTERN_AVAILABLE,
            ],
            UiaConversion::ValueFromSelection,
        ),
        CachedId::HasValuePattern => (&[uia::IS_VALUE_PATTERN_AVAILABLE], UiaConversion::Flag),
        CachedId::ValueIsReadOnly => (&[uia::VALUE_IS_READ_ONLY], UiaConversion::Flag),
        CachedId::WindowClass => (&[uia::NATIVE_WINDOW], UiaConversion::NearestWindowClass),
        CachedId::ComboBoxList => (
            &[
                uia::CONTROL_TYPE,
                uia::FRAMEWORK_ID,
                uia::NATIVE_WINDOW,
                uia::PROVIDER_DESCRIPTION,
                uia::IS_VALUE_PATTERN_AVAILABLE,
                uia::IS_SELECTION_PATTERN_AVAILABLE,
            ],
            UiaConversion::WinFormsComboBoxList,
        ),
        CachedId::WindowShown => (&[uia::NATIVE_WINDOW], UiaConversion::NearestWindowShown),
        CachedId::IsContent => (
            &[uia::IS_CONTROL_ELEMENT, uia::IS_CONTENT_ELEMENT],
            UiaConversion::ControlAndContent,
        ),
        CachedId::ListShortcut => (
            &[uia::ACCESS_KEY, uia::ACCELERATOR_KEY, uia::CONTROL_TYPE],
            UiaConversion::ListShortcut,
        ),
        CachedId::FrameworkId => (&[uia::FRAMEWORK_ID], UiaConversion::Text),
        CachedId::ProviderDescription => (&[uia::PROVIDER_DESCRIPTION], UiaConversion::Text),
        CachedId::Offscreen => (&[uia::IS_OFFSCREEN], UiaConversion::Flag),
        CachedId::ItemStatus => (&[uia::ITEM_STATUS], UiaConversion::Text),
        CachedId::ControlType => (&[uia::CONTROL_TYPE], UiaConversion::ControlType),
        CachedId::RowSpan => (&[uia::GRID_ITEM_ROW_SPAN], UiaConversion::Count),
        CachedId::ColumnSpan => (&[uia::GRID_ITEM_COLUMN_SPAN], UiaConversion::Count),
        CachedId::LocalizedControlType => (&[uia::LOCALIZED_CONTROL_TYPE], UiaConversion::Text),
        CachedId::AriaRole => (&[uia::ARIA_ROLE], UiaConversion::Text),
        CachedId::AriaProperties => (&[uia::ARIA_PROPERTIES], UiaConversion::Text),
        CachedId::LandmarkType => (&[uia::LANDMARK_TYPE], UiaConversion::LandmarkType),
        CachedId::HasTablePattern => (&[uia::IS_TABLE_PATTERN_AVAILABLE], UiaConversion::Flag),
        CachedId::HasInvokePattern => (&[uia::IS_INVOKE_PATTERN_AVAILABLE], UiaConversion::Flag),
        CachedId::WindowControlId => (&[uia::NATIVE_WINDOW], UiaConversion::NearestWindowControlId),
        CachedId::ParentWindowClass => (
            &[uia::NATIVE_WINDOW],
            UiaConversion::NearestWindowParentClass,
        ),
        CachedId::TopLevelWindowClass => (
            &[uia::NATIVE_WINDOW],
            UiaConversion::NearestWindowTopLevelClass,
        ),
        CachedId::LiveSetting => (&[uia::LIVE_SETTING], UiaConversion::LiveSetting),
        CachedId::LegacyState => (&[uia::LEGACY_STATE], UiaConversion::Integer),
        CachedId::LegacyDescription => (&[uia::LEGACY_DESCRIPTION], UiaConversion::Text),
    };
    CachedRead { ids, conversion }
}

/// How UI Automation reads `id`, `None` when it does not: exhaustive, so
/// a new property names its read here.
#[must_use]
pub const fn uia(id: PropertyId) -> Option<UiaRead> {
    Some(match id {
        PropertyId::Name => UiaRead::Cached(CachedId::Name),
        PropertyId::Role => UiaRead::Cached(CachedId::Role),
        PropertyId::States => UiaRead::Cached(CachedId::States),
        PropertyId::Description => UiaRead::Cached(CachedId::Description),
        PropertyId::KeyboardShortcut => UiaRead::Cached(CachedId::KeyboardShortcut),
        PropertyId::PositionInSet => UiaRead::Cached(CachedId::PositionInSet),
        PropertyId::SetSize => UiaRead::Cached(CachedId::SetSize),
        PropertyId::Level => UiaRead::Cached(CachedId::Level),
        PropertyId::Rect => UiaRead::Cached(CachedId::Rect),
        PropertyId::ClassName => UiaRead::Cached(CachedId::ClassName),
        PropertyId::AutomationId => UiaRead::Cached(CachedId::AutomationId),
        PropertyId::NativeWindow => UiaRead::Cached(CachedId::NativeWindow),
        PropertyId::Process => UiaRead::Cached(CachedId::Process),
        PropertyId::HasKeyboardFocus => UiaRead::Cached(CachedId::HasKeyboardFocus),
        PropertyId::HasTextPattern => UiaRead::Cached(CachedId::HasTextPattern),
        PropertyId::RangeValue => UiaRead::Cached(CachedId::RangeValue),
        PropertyId::Cell => UiaRead::Cached(CachedId::Cell),
        PropertyId::TableCounts => UiaRead::Cached(CachedId::TableCounts),
        PropertyId::ValueFromSelection => UiaRead::Cached(CachedId::ValueFromSelection),
        PropertyId::HasValuePattern => UiaRead::Cached(CachedId::HasValuePattern),
        PropertyId::ValueIsReadOnly => UiaRead::Cached(CachedId::ValueIsReadOnly),
        PropertyId::WindowClass => UiaRead::Cached(CachedId::WindowClass),
        PropertyId::ComboBoxList => UiaRead::Cached(CachedId::ComboBoxList),
        PropertyId::WindowShown => UiaRead::Cached(CachedId::WindowShown),
        PropertyId::IsContent => UiaRead::Cached(CachedId::IsContent),
        PropertyId::ListShortcut => UiaRead::Cached(CachedId::ListShortcut),
        PropertyId::Value => UiaRead::Value,
        PropertyId::RuntimeId => UiaRead::RuntimeId,
        PropertyId::Suggestions => UiaRead::Suggestions,
        PropertyId::FrameworkId => UiaRead::Cached(CachedId::FrameworkId),
        PropertyId::ProviderDescription => UiaRead::Cached(CachedId::ProviderDescription),
        PropertyId::Offscreen => UiaRead::Cached(CachedId::Offscreen),
        PropertyId::ItemStatus => UiaRead::Cached(CachedId::ItemStatus),
        PropertyId::ControlType => UiaRead::Cached(CachedId::ControlType),
        PropertyId::RowSpan => UiaRead::Cached(CachedId::RowSpan),
        PropertyId::ColumnSpan => UiaRead::Cached(CachedId::ColumnSpan),
        PropertyId::LocalizedControlType => UiaRead::Cached(CachedId::LocalizedControlType),
        PropertyId::AriaRole => UiaRead::Cached(CachedId::AriaRole),
        PropertyId::AriaProperties => UiaRead::Cached(CachedId::AriaProperties),
        PropertyId::LandmarkType => UiaRead::Cached(CachedId::LandmarkType),
        PropertyId::HasTablePattern => UiaRead::Cached(CachedId::HasTablePattern),
        PropertyId::HasInvokePattern => UiaRead::Cached(CachedId::HasInvokePattern),
        PropertyId::ContainingGrid => UiaRead::ContainingGrid,
        PropertyId::SelectedInContainer => UiaRead::SelectedInContainer,
        PropertyId::TextCanBeSelected => UiaRead::TextCanBeSelected,
        PropertyId::WindowLineCount => UiaRead::WindowLineCount,
        PropertyId::RowHeaderText => UiaRead::RowHeaderText,
        PropertyId::ColumnHeaderText => UiaRead::ColumnHeaderText,
        PropertyId::WindowControlId => UiaRead::Cached(CachedId::WindowControlId),
        PropertyId::ParentWindowClass => UiaRead::Cached(CachedId::ParentWindowClass),
        PropertyId::TopLevelWindowClass => UiaRead::Cached(CachedId::TopLevelWindowClass),
        PropertyId::ControllerFor => UiaRead::ControllerFor,
        PropertyId::LiveSetting => UiaRead::Cached(CachedId::LiveSetting),
        PropertyId::LegacyState => UiaRead::Cached(CachedId::LegacyState),
        PropertyId::LegacyDescription => UiaRead::Cached(CachedId::LegacyDescription),
        PropertyId::ChildCount
        | PropertyId::MsaaAddress
        | PropertyId::SystemMenu
        | PropertyId::UiaProvider
        | PropertyId::ClientChildCount
        | PropertyId::FocusInside
        | PropertyId::WindowFocused
        | PropertyId::Ia2Attributes
        | PropertyId::Ia2UniqueId => return None,
    })
}

/// How MSAA reads `id`, `None` when it does not: exhaustive, so a new
/// property names its read here.
#[must_use]
pub const fn msaa(id: PropertyId) -> Option<MsaaRead> {
    Some(match id {
        PropertyId::Name => MsaaRead::Name,
        PropertyId::Role => MsaaRead::Role,
        PropertyId::Value => MsaaRead::Value,
        PropertyId::States => MsaaRead::State,
        PropertyId::Description => MsaaRead::Description,
        PropertyId::KeyboardShortcut => MsaaRead::KeyboardShortcut,
        PropertyId::PositionInSet => MsaaRead::Place(PlacePart::Index),
        PropertyId::SetSize => MsaaRead::Place(PlacePart::Total),
        PropertyId::Level => MsaaRead::Place(PlacePart::Level),
        PropertyId::Rect => MsaaRead::Location,
        PropertyId::ClassName | PropertyId::WindowClass => MsaaRead::OfWindow(WindowRead::Class),
        PropertyId::NativeWindow => MsaaRead::OfWindow(WindowRead::Handle),
        PropertyId::Process => MsaaRead::OfWindow(WindowRead::Process),
        PropertyId::ChildCount => MsaaRead::TreeViewChildCount,
        PropertyId::MsaaAddress => MsaaRead::Address,
        PropertyId::WindowShown => MsaaRead::OfWindow(WindowRead::Shown),
        PropertyId::SystemMenu => MsaaRead::OfWindow(WindowRead::SystemMenu),
        PropertyId::UiaProvider => MsaaRead::OfWindow(WindowRead::Provider),
        PropertyId::ClientChildCount => MsaaRead::ClientChildCount,
        PropertyId::WindowLineCount => MsaaRead::WindowLineCount,
        PropertyId::FocusInside => MsaaRead::FocusInside,
        PropertyId::WindowFocused => MsaaRead::OfWindow(WindowRead::Focused),
        PropertyId::ListShortcut => MsaaRead::ListShortcut,
        PropertyId::WindowControlId => MsaaRead::OfWindow(WindowRead::ControlId),
        PropertyId::ParentWindowClass => MsaaRead::OfWindow(WindowRead::ParentClass),
        PropertyId::TopLevelWindowClass => MsaaRead::OfWindow(WindowRead::TopLevelClass),
        PropertyId::AutomationId
        | PropertyId::RuntimeId
        | PropertyId::HasKeyboardFocus
        | PropertyId::HasTextPattern
        | PropertyId::RangeValue
        | PropertyId::Cell
        | PropertyId::TableCounts
        | PropertyId::ValueFromSelection
        | PropertyId::Suggestions
        | PropertyId::HasValuePattern
        | PropertyId::ValueIsReadOnly
        | PropertyId::ComboBoxList
        | PropertyId::IsContent
        | PropertyId::FrameworkId
        | PropertyId::ProviderDescription
        | PropertyId::Offscreen
        | PropertyId::ItemStatus
        | PropertyId::ControlType
        | PropertyId::RowSpan
        | PropertyId::ColumnSpan
        | PropertyId::LocalizedControlType
        | PropertyId::AriaRole
        | PropertyId::AriaProperties
        | PropertyId::LandmarkType
        | PropertyId::HasTablePattern
        | PropertyId::HasInvokePattern
        | PropertyId::SelectedInContainer
        | PropertyId::TextCanBeSelected
        | PropertyId::ContainingGrid
        | PropertyId::RowHeaderText
        | PropertyId::ColumnHeaderText
        | PropertyId::ControllerFor
        | PropertyId::LiveSetting
        | PropertyId::LegacyState
        | PropertyId::LegacyDescription
        | PropertyId::Ia2Attributes
        | PropertyId::Ia2UniqueId => return None,
    })
}

/// How `IAccessible2` reads `id`, `None` when it adds nothing to MSAA's read,
/// if there is one: exhaustive, so a new
/// property names its read here.
#[must_use]
pub const fn ia2(id: PropertyId) -> Option<Ia2Read> {
    match id {
        PropertyId::Ia2Attributes => Some(Ia2Read::Attributes),
        PropertyId::Ia2UniqueId => Some(Ia2Read::UniqueId),
        PropertyId::Name
        | PropertyId::Role
        | PropertyId::Value
        | PropertyId::States
        | PropertyId::Description
        | PropertyId::KeyboardShortcut
        | PropertyId::PositionInSet
        | PropertyId::SetSize
        | PropertyId::Level
        | PropertyId::Rect
        | PropertyId::ClassName
        | PropertyId::AutomationId
        | PropertyId::NativeWindow
        | PropertyId::Process
        | PropertyId::RuntimeId
        | PropertyId::HasKeyboardFocus
        | PropertyId::HasTextPattern
        | PropertyId::RangeValue
        | PropertyId::Cell
        | PropertyId::TableCounts
        | PropertyId::ValueFromSelection
        | PropertyId::Suggestions
        | PropertyId::HasValuePattern
        | PropertyId::ValueIsReadOnly
        | PropertyId::WindowClass
        | PropertyId::ComboBoxList
        | PropertyId::ChildCount
        | PropertyId::MsaaAddress
        | PropertyId::WindowShown
        | PropertyId::IsContent
        | PropertyId::SystemMenu
        | PropertyId::UiaProvider
        | PropertyId::ListShortcut
        | PropertyId::ClientChildCount
        | PropertyId::WindowLineCount
        | PropertyId::FocusInside
        | PropertyId::WindowFocused
        | PropertyId::FrameworkId
        | PropertyId::ProviderDescription
        | PropertyId::Offscreen
        | PropertyId::ItemStatus
        | PropertyId::ControlType
        | PropertyId::RowSpan
        | PropertyId::ColumnSpan
        | PropertyId::LocalizedControlType
        | PropertyId::AriaRole
        | PropertyId::AriaProperties
        | PropertyId::LandmarkType
        | PropertyId::HasTablePattern
        | PropertyId::HasInvokePattern
        | PropertyId::SelectedInContainer
        | PropertyId::TextCanBeSelected
        | PropertyId::ContainingGrid
        | PropertyId::RowHeaderText
        | PropertyId::ColumnHeaderText
        | PropertyId::WindowControlId
        | PropertyId::ParentWindowClass
        | PropertyId::TopLevelWindowClass
        | PropertyId::ControllerFor
        | PropertyId::LiveSetting
        | PropertyId::LegacyState
        | PropertyId::LegacyDescription => None,
    }
}

// Each API's reads agree with the table's `apis`: an API reads a property
// exactly when its entry names it.
const _: () = {
    let mut rest = PROPERTIES;
    while let [entry, after @ ..] = rest {
        assert!(uia(entry.id).is_some() == entry.apis.uia);
        assert!(msaa(entry.id).is_some() == entry.apis.msaa);
        assert!(ia2(entry.id).is_some() == entry.apis.ia2);
        rest = after;
    }
};

/// How UI Automation reads `property`. Its `None` is a defect arm: a
/// [`UiaProperty`] is made only from an id whose entry names UI
/// Automation, and the check above holds [`uia`] to agree, so it is logged
/// as a defect and the property is not read.
#[must_use]
pub fn uia_read(property: UiaProperty) -> Option<UiaRead> {
    let read = uia(property.id());
    if read.is_none() {
        log::defect!(Category::Uia, id = ?property.id(),
            "a UI Automation property has no UI Automation read");
    }
    read
}

/// How MSAA reads `property`. Its `None` is a defect arm, as
/// [`uia_read`]'s is.
#[must_use]
pub fn msaa_read(property: MsaaProperty) -> Option<MsaaRead> {
    let read = msaa(property.id());
    if read.is_none() {
        log::defect!(Category::Msaa, id = ?property.id(),
            "an MSAA property has no MSAA read");
    }
    read
}

/// How `IAccessible2` reads `property`. Its `None` is a defect arm, as
/// [`uia_read`]'s is.
#[must_use]
pub fn ia2_read(property: Ia2Property) -> Option<Ia2Read> {
    let read = ia2(property.id());
    if read.is_none() {
        log::defect!(Category::Msaa, id = ?property.id(),
            "an IAccessible2 property has no IAccessible2 read");
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each entry's kind is the kind each of its reads gives, so that no
    /// answer for it is malformed by the table itself.
    #[test]
    fn every_entry_is_of_the_kind_its_reads_give() {
        let mismatched: Vec<_> = PROPERTIES
            .iter()
            .filter(|entry| {
                let of_uia = uia(entry.id).is_some_and(|read| read.gives() != entry.kind);
                let of_msaa = msaa(entry.id).is_some_and(|read| read.gives() != entry.kind);
                let of_ia2 = ia2(entry.id).is_some_and(|read| read.gives() != entry.kind);
                of_uia || of_msaa || of_ia2
            })
            .map(|entry| entry.name)
            .collect();
        assert_eq!(mismatched, [""; 0]);
    }

    /// Each property read from the cache is read as its own.
    #[test]
    fn a_cached_property_is_read_as_itself() {
        for entry in PROPERTIES {
            if let Some(UiaRead::Cached(id)) = uia(entry.id) {
                assert_eq!(id.id(), entry.id);
            }
        }
    }

    /// Only the runtime id, a call of its own, caches nothing.
    #[test]
    fn only_the_runtime_id_caches_nothing() {
        for entry in PROPERTIES {
            if let Some(read) = uia(entry.id) {
                let live = read == UiaRead::RuntimeId;
                assert_eq!(read.ids().is_empty(), live, "{}", entry.name);
            }
        }
    }
}
