//! The properties as types, one marker per entry of the table.

use super::{Number, Probe, Property, PropertyId, PropertyValue};
use crate::{CellPosition, Pid, StateSet, WindowHandle};

macro_rules! marker {
    ($(#[$doc:meta])* $marker:ident, $value:ty, $variant:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $marker;

        impl Property for $marker {
            const ID: PropertyId = PropertyId::$marker;
            type Value = $value;

            fn take(value: PropertyValue) -> Option<$value> {
                match value {
                    PropertyValue::$variant(value) => Some(value),
                    _ => None,
                }
            }

            fn give(value: $value) -> PropertyValue {
                PropertyValue::$variant(value)
            }
        }
    };
}

marker!(
    /// [`PropertyId::Name`].
    Name,
    String,
    Text
);
marker!(
    /// [`PropertyId::Role`].
    Role,
    crate::Role,
    Role
);
marker!(
    /// [`PropertyId::Value`].
    Value,
    String,
    Text
);
marker!(
    /// [`PropertyId::States`].
    States,
    StateSet,
    States
);
marker!(
    /// [`PropertyId::Description`].
    Description,
    String,
    Text
);
marker!(
    /// [`PropertyId::KeyboardShortcut`].
    KeyboardShortcut,
    String,
    Text
);
marker!(
    /// [`PropertyId::PositionInSet`].
    PositionInSet,
    u32,
    Count
);
marker!(
    /// [`PropertyId::SetSize`].
    SetSize,
    u32,
    Count
);
marker!(
    /// [`PropertyId::Level`].
    Level,
    u32,
    Count
);
marker!(
    /// [`PropertyId::Rect`].
    Rect,
    crate::Rect,
    Rect
);
marker!(
    /// [`PropertyId::ClassName`].
    ClassName,
    String,
    Text
);
marker!(
    /// [`PropertyId::AutomationId`].
    AutomationId,
    String,
    Text
);
marker!(
    /// [`PropertyId::NativeWindow`].
    NativeWindow,
    WindowHandle,
    Window
);
marker!(
    /// [`PropertyId::Process`].
    Process,
    Pid,
    Process
);
marker!(
    /// [`PropertyId::HasKeyboardFocus`].
    HasKeyboardFocus,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::HasTextPattern`].
    HasTextPattern,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::HasValuePattern`].
    HasValuePattern,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::ValueIsReadOnly`].
    ValueIsReadOnly,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::RangeValue`].
    RangeValue,
    Number,
    Number
);
marker!(
    /// [`PropertyId::Cell`].
    Cell,
    CellPosition,
    Cell
);
marker!(
    /// [`PropertyId::TableCounts`].
    TableCounts,
    crate::TableCounts,
    TableCounts
);
marker!(
    /// [`PropertyId::WindowClass`].
    WindowClass,
    String,
    Text
);
marker!(
    /// [`PropertyId::ChildCount`].
    ChildCount,
    u32,
    Count
);
marker!(
    /// [`PropertyId::ValueFromSelection`].
    ValueFromSelection,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::WindowShown`].
    WindowShown,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::IsContent`].
    IsContent,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::SystemMenu`].
    SystemMenu,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::UiaProvider`].
    UiaProvider,
    Probe,
    Probe
);
marker!(
    /// [`PropertyId::ListShortcut`].
    ListShortcut,
    String,
    Text
);
marker!(
    /// [`PropertyId::ClientChildCount`].
    ClientChildCount,
    u32,
    Count
);
marker!(
    /// [`PropertyId::FrameworkId`].
    FrameworkId,
    String,
    Text
);
marker!(
    /// [`PropertyId::ProviderDescription`].
    ProviderDescription,
    String,
    Text
);
marker!(
    /// [`PropertyId::Offscreen`].
    Offscreen,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::ItemStatus`].
    ItemStatus,
    String,
    Text
);
marker!(
    /// [`PropertyId::ControlType`].
    ControlType,
    i32,
    Integer
);
marker!(
    /// [`PropertyId::RowSpan`].
    RowSpan,
    u32,
    Count
);
marker!(
    /// [`PropertyId::ColumnSpan`].
    ColumnSpan,
    u32,
    Count
);
marker!(
    /// [`PropertyId::LocalizedControlType`].
    LocalizedControlType,
    String,
    Text
);
marker!(
    /// [`PropertyId::AriaRole`].
    AriaRole,
    String,
    Text
);
marker!(
    /// [`PropertyId::AriaProperties`].
    AriaProperties,
    String,
    Text
);
marker!(
    /// [`PropertyId::LandmarkType`].
    LandmarkType,
    i32,
    Integer
);
marker!(
    /// [`PropertyId::HasTablePattern`].
    HasTablePattern,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::HasInvokePattern`].
    HasInvokePattern,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::SelectedInContainer`].
    SelectedInContainer,
    u32,
    Count
);
marker!(
    /// [`PropertyId::TextCanBeSelected`].
    TextCanBeSelected,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::WindowLineCount`].
    WindowLineCount,
    u32,
    Count
);
marker!(
    /// [`PropertyId::ContainingGrid`].
    ContainingGrid,
    crate::objects::RuntimeId,
    RuntimeId
);
marker!(
    /// [`PropertyId::RowHeaderText`].
    RowHeaderText,
    String,
    Text
);
marker!(
    /// [`PropertyId::ColumnHeaderText`].
    ColumnHeaderText,
    String,
    Text
);
marker!(
    /// [`PropertyId::WindowControlId`].
    WindowControlId,
    i32,
    Integer
);
marker!(
    /// [`PropertyId::ParentWindowClass`].
    ParentWindowClass,
    String,
    Text
);
marker!(
    /// [`PropertyId::TopLevelWindowClass`].
    TopLevelWindowClass,
    String,
    Text
);
marker!(
    /// [`PropertyId::ControllerFor`].
    ControllerFor,
    Vec<crate::objects::RuntimeId>,
    RuntimeIds
);
marker!(
    /// [`PropertyId::LiveSetting`].
    LiveSetting,
    crate::LiveSetting,
    LiveSetting
);
marker!(
    /// [`PropertyId::LegacyState`].
    LegacyState,
    i32,
    Integer
);
marker!(
    /// [`PropertyId::LegacyDescription`].
    LegacyDescription,
    String,
    Text
);
marker!(
    /// [`PropertyId::Ia2Attributes`].
    Ia2Attributes,
    super::Attributes,
    Attributes
);
marker!(
    /// [`PropertyId::Ia2UniqueId`].
    Ia2UniqueId,
    i32,
    Integer
);
marker!(
    /// [`PropertyId::FocusInside`].
    FocusInside,
    bool,
    Flag
);
marker!(
    /// [`PropertyId::WindowFocused`].
    WindowFocused,
    bool,
    Flag
);
