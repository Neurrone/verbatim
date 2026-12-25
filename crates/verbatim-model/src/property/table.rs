//! The table of properties: one entry each, with the interfaces that read it.

use super::{NodeDetail, PropertyApis, PropertyEntry, PropertyId, ValueKind};

pub(super) const NAME: PropertyEntry = PropertyEntry {
    id: PropertyId::Name,
    name: "name",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const ROLE: PropertyEntry = PropertyEntry {
    id: PropertyId::Role,
    name: "role",
    kind: ValueKind::Role,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const VALUE: PropertyEntry = PropertyEntry {
    id: PropertyId::Value,
    name: "value",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const STATES: PropertyEntry = PropertyEntry {
    id: PropertyId::States,
    name: "states",
    kind: ValueKind::States,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const DESCRIPTION: PropertyEntry = PropertyEntry {
    id: PropertyId::Description,
    name: "description",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Description),
};

pub(super) const KEYBOARD_SHORTCUT: PropertyEntry = PropertyEntry {
    id: PropertyId::KeyboardShortcut,
    name: "keyboard shortcut",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::KeyboardShortcut),
};

pub(super) const POSITION_IN_SET: PropertyEntry = PropertyEntry {
    id: PropertyId::PositionInSet,
    name: "position in set",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Position),
};

pub(super) const SET_SIZE: PropertyEntry = PropertyEntry {
    id: PropertyId::SetSize,
    name: "set size",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Position),
};

pub(super) const LEVEL: PropertyEntry = PropertyEntry {
    id: PropertyId::Level,
    name: "level",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Level),
};

pub(super) const RECT: PropertyEntry = PropertyEntry {
    id: PropertyId::Rect,
    name: "rectangle",
    kind: ValueKind::Rect,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const CLASS_NAME: PropertyEntry = PropertyEntry {
    id: PropertyId::ClassName,
    name: "class name",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const AUTOMATION_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::AutomationId,
    name: "automation id",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const NATIVE_WINDOW: PropertyEntry = PropertyEntry {
    id: PropertyId::NativeWindow,
    name: "window",
    kind: ValueKind::Window,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const PROCESS: PropertyEntry = PropertyEntry {
    id: PropertyId::Process,
    name: "process",
    kind: ValueKind::Process,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const RUNTIME_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::RuntimeId,
    name: "runtime id",
    kind: ValueKind::RuntimeId,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const HAS_KEYBOARD_FOCUS: PropertyEntry = PropertyEntry {
    id: PropertyId::HasKeyboardFocus,
    name: "has keyboard focus",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const HAS_TEXT_PATTERN: PropertyEntry = PropertyEntry {
    id: PropertyId::HasTextPattern,
    name: "has text pattern",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const RANGE_VALUE: PropertyEntry = PropertyEntry {
    id: PropertyId::RangeValue,
    name: "range value",
    kind: ValueKind::Number,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const CELL: PropertyEntry = PropertyEntry {
    id: PropertyId::Cell,
    name: "cell",
    kind: ValueKind::Cell,
    apis: PropertyApis::UIA,
    detail: Some(NodeDetail::Cell),
};

pub(super) const TABLE_COUNTS: PropertyEntry = PropertyEntry {
    id: PropertyId::TableCounts,
    name: "table counts",
    kind: ValueKind::TableCounts,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const VALUE_FROM_SELECTION: PropertyEntry = PropertyEntry {
    id: PropertyId::ValueFromSelection,
    name: "value from selection",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const SUGGESTIONS: PropertyEntry = PropertyEntry {
    id: PropertyId::Suggestions,
    name: "suggestions",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const HAS_VALUE_PATTERN: PropertyEntry = PropertyEntry {
    id: PropertyId::HasValuePattern,
    name: "has value pattern",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const VALUE_IS_READ_ONLY: PropertyEntry = PropertyEntry {
    id: PropertyId::ValueIsReadOnly,
    name: "value is read-only",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const WINDOW_CLASS: PropertyEntry = PropertyEntry {
    id: PropertyId::WindowClass,
    name: "window class",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const COMBO_BOX_LIST: PropertyEntry = PropertyEntry {
    id: PropertyId::ComboBoxList,
    name: "combo box list",
    kind: ValueKind::Window,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const CHILD_COUNT: PropertyEntry = PropertyEntry {
    id: PropertyId::ChildCount,
    name: "child count",
    kind: ValueKind::Count,
    apis: PropertyApis::MSAA,
    detail: None,
};

pub(super) const MSAA_ADDRESS: PropertyEntry = PropertyEntry {
    id: PropertyId::MsaaAddress,
    name: "msaa address",
    kind: ValueKind::MsaaAddress,
    apis: PropertyApis::MSAA,
    detail: None,
};

pub(super) const WINDOW_SHOWN: PropertyEntry = PropertyEntry {
    id: PropertyId::WindowShown,
    name: "window shown",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const SYSTEM_MENU: PropertyEntry = PropertyEntry {
    id: PropertyId::SystemMenu,
    name: "system menu",
    kind: ValueKind::Flag,
    apis: PropertyApis::MSAA,
    detail: None,
};

pub(super) const IS_CONTENT: PropertyEntry = PropertyEntry {
    id: PropertyId::IsContent,
    name: "is content",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const UIA_PROVIDER: PropertyEntry = PropertyEntry {
    id: PropertyId::UiaProvider,
    name: "uia provider",
    kind: ValueKind::Probe,
    apis: PropertyApis::MSAA,
    detail: None,
};

pub(super) const CLIENT_CHILD_COUNT: PropertyEntry = PropertyEntry {
    id: PropertyId::ClientChildCount,
    name: "client child count",
    kind: ValueKind::Count,
    apis: PropertyApis::MSAA,
    detail: None,
};

pub(super) const FOCUS_INSIDE: PropertyEntry = PropertyEntry {
    id: PropertyId::FocusInside,
    name: "focus inside",
    kind: ValueKind::Flag,
    apis: PropertyApis::MSAA,
    detail: None,
};

pub(super) const WINDOW_FOCUSED: PropertyEntry = PropertyEntry {
    id: PropertyId::WindowFocused,
    name: "window focused",
    kind: ValueKind::Flag,
    apis: PropertyApis::MSAA,
    detail: None,
};

pub(super) const LIST_SHORTCUT: PropertyEntry = PropertyEntry {
    id: PropertyId::ListShortcut,
    name: "list shortcut",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const FRAMEWORK_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::FrameworkId,
    name: "framework id",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const PROVIDER_DESCRIPTION: PropertyEntry = PropertyEntry {
    id: PropertyId::ProviderDescription,
    name: "provider description",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const OFFSCREEN: PropertyEntry = PropertyEntry {
    id: PropertyId::Offscreen,
    name: "off screen",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const ITEM_STATUS: PropertyEntry = PropertyEntry {
    id: PropertyId::ItemStatus,
    name: "item status",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const CONTROL_TYPE: PropertyEntry = PropertyEntry {
    id: PropertyId::ControlType,
    name: "control type",
    kind: ValueKind::Integer,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const ROW_SPAN: PropertyEntry = PropertyEntry {
    id: PropertyId::RowSpan,
    name: "row span",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA,
    detail: Some(NodeDetail::Cell),
};

pub(super) const COLUMN_SPAN: PropertyEntry = PropertyEntry {
    id: PropertyId::ColumnSpan,
    name: "column span",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA,
    detail: Some(NodeDetail::Cell),
};

pub(super) const LOCALIZED_CONTROL_TYPE: PropertyEntry = PropertyEntry {
    id: PropertyId::LocalizedControlType,
    name: "localized control type",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const ARIA_ROLE: PropertyEntry = PropertyEntry {
    id: PropertyId::AriaRole,
    name: "ARIA role",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const ARIA_PROPERTIES: PropertyEntry = PropertyEntry {
    id: PropertyId::AriaProperties,
    name: "ARIA properties",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const LANDMARK_TYPE: PropertyEntry = PropertyEntry {
    id: PropertyId::LandmarkType,
    name: "landmark type",
    kind: ValueKind::Integer,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const HAS_INVOKE_PATTERN: PropertyEntry = PropertyEntry {
    id: PropertyId::HasInvokePattern,
    name: "has an invoke pattern",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const HAS_TABLE_PATTERN: PropertyEntry = PropertyEntry {
    id: PropertyId::HasTablePattern,
    name: "has a table pattern",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const SELECTED_IN_CONTAINER: PropertyEntry = PropertyEntry {
    id: PropertyId::SelectedInContainer,
    name: "selected in its container",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const TEXT_CAN_BE_SELECTED: PropertyEntry = PropertyEntry {
    id: PropertyId::TextCanBeSelected,
    name: "text can be selected",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const WINDOW_LINE_COUNT: PropertyEntry = PropertyEntry {
    id: PropertyId::WindowLineCount,
    name: "window line count",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const CONTAINING_GRID: PropertyEntry = PropertyEntry {
    id: PropertyId::ContainingGrid,
    name: "containing grid",
    kind: ValueKind::RuntimeId,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const ROW_HEADER_TEXT: PropertyEntry = PropertyEntry {
    id: PropertyId::RowHeaderText,
    name: "row header text",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const COLUMN_HEADER_TEXT: PropertyEntry = PropertyEntry {
    id: PropertyId::ColumnHeaderText,
    name: "column header text",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const WINDOW_CONTROL_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::WindowControlId,
    name: "window control id",
    kind: ValueKind::Integer,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const PARENT_WINDOW_CLASS: PropertyEntry = PropertyEntry {
    id: PropertyId::ParentWindowClass,
    name: "parent window class",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const TOP_LEVEL_WINDOW_CLASS: PropertyEntry = PropertyEntry {
    id: PropertyId::TopLevelWindowClass,
    name: "top-level window class",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

pub(super) const CONTROLLER_FOR: PropertyEntry = PropertyEntry {
    id: PropertyId::ControllerFor,
    name: "controller for",
    kind: ValueKind::RuntimeIds,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const LIVE_SETTING: PropertyEntry = PropertyEntry {
    id: PropertyId::LiveSetting,
    name: "live setting",
    kind: ValueKind::LiveSetting,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const LEGACY_STATE: PropertyEntry = PropertyEntry {
    id: PropertyId::LegacyState,
    name: "legacy state",
    kind: ValueKind::Integer,
    apis: PropertyApis::UIA,
    detail: None,
};

pub(super) const LEGACY_DESCRIPTION: PropertyEntry = PropertyEntry {
    id: PropertyId::LegacyDescription,
    name: "legacy description",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: Some(NodeDetail::Description),
};

pub(super) const IA2_ATTRIBUTES: PropertyEntry = PropertyEntry {
    id: PropertyId::Ia2Attributes,
    name: "IAccessible2 attributes",
    kind: ValueKind::Attributes,
    apis: PropertyApis::IA2,
    detail: None,
};

pub(super) const IA2_UNIQUE_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::Ia2UniqueId,
    name: "IAccessible2 unique id",
    kind: ValueKind::Integer,
    apis: PropertyApis::IA2,
    detail: None,
};

/// The whole table, in [`PropertyId`] order.
pub const PROPERTIES: &[PropertyEntry] = &[
    NAME,
    ROLE,
    VALUE,
    STATES,
    DESCRIPTION,
    KEYBOARD_SHORTCUT,
    POSITION_IN_SET,
    SET_SIZE,
    LEVEL,
    RECT,
    CLASS_NAME,
    AUTOMATION_ID,
    NATIVE_WINDOW,
    PROCESS,
    RUNTIME_ID,
    HAS_KEYBOARD_FOCUS,
    HAS_TEXT_PATTERN,
    RANGE_VALUE,
    CELL,
    TABLE_COUNTS,
    VALUE_FROM_SELECTION,
    SUGGESTIONS,
    HAS_VALUE_PATTERN,
    VALUE_IS_READ_ONLY,
    WINDOW_CLASS,
    COMBO_BOX_LIST,
    CHILD_COUNT,
    MSAA_ADDRESS,
    WINDOW_SHOWN,
    IS_CONTENT,
    SYSTEM_MENU,
    UIA_PROVIDER,
    LIST_SHORTCUT,
    CLIENT_CHILD_COUNT,
    FRAMEWORK_ID,
    PROVIDER_DESCRIPTION,
    OFFSCREEN,
    ITEM_STATUS,
    CONTROL_TYPE,
    ROW_SPAN,
    COLUMN_SPAN,
    LOCALIZED_CONTROL_TYPE,
    ARIA_ROLE,
    ARIA_PROPERTIES,
    LANDMARK_TYPE,
    HAS_TABLE_PATTERN,
    HAS_INVOKE_PATTERN,
    SELECTED_IN_CONTAINER,
    TEXT_CAN_BE_SELECTED,
    WINDOW_LINE_COUNT,
    CONTAINING_GRID,
    ROW_HEADER_TEXT,
    COLUMN_HEADER_TEXT,
    WINDOW_CONTROL_ID,
    PARENT_WINDOW_CLASS,
    TOP_LEVEL_WINDOW_CLASS,
    CONTROLLER_FOR,
    LIVE_SETTING,
    LEGACY_STATE,
    LEGACY_DESCRIPTION,
    IA2_ATTRIBUTES,
    IA2_UNIQUE_ID,
    FOCUS_INSIDE,
    WINDOW_FOCUSED,
];
