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

pub(super) const TEXT_SUMMARY: PropertyEntry = PropertyEntry {
    id: PropertyId::TextSummary,
    name: "text summary",
    kind: ValueKind::TextSummary,
    apis: PropertyApis::UIA_AND_MSAA,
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

pub(super) const PARENT_AUTOMATION_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::ParentAutomationId,
    name: "parent automation id",
    kind: ValueKind::Text,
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

pub(super) const FOCUSED_WITHIN: PropertyEntry = PropertyEntry {
    id: PropertyId::FocusedWithin,
    name: "focused within",
    kind: ValueKind::Flag,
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

pub(super) const LIST_SHORTCUT: PropertyEntry = PropertyEntry {
    id: PropertyId::ListShortcut,
    name: "list shortcut",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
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
    TEXT_SUMMARY,
    VALUE_FROM_SELECTION,
    SUGGESTIONS,
    HAS_VALUE_PATTERN,
    WINDOW_CLASS,
    COMBO_BOX_LIST,
    PARENT_AUTOMATION_ID,
    CHILD_COUNT,
    FOCUSED_WITHIN,
    MSAA_ADDRESS,
    WINDOW_SHOWN,
    IS_CONTENT,
    SYSTEM_MENU,
    UIA_PROVIDER,
    LIST_SHORTCUT,
    CLIENT_CHILD_COUNT,
];
