//! How an API reads a property by no rule of the property's own, which its line of
//! the table says: the ids asked of UI Automation's cache and how their values become
//! the property's, and the one call or fact that answers it through MSAA.

use serde::{Deserialize, Serialize};

use super::{TextField, ValueKind};

/// A UI Automation property id (`PROPERTYID`), written in a line as its
/// number. Any number may be one: UI Automation registers property ids at
/// run time (`IUIAutomationRegistrar::RegisterProperty`), and refuses an id
/// it does not know with `E_INVALIDARG`, which the call's failure carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UiaPropertyId(pub i32);

impl std::fmt::Display for UiaPropertyId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// How a property is read from UI Automation's cache by a row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiaRow {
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
    /// The class name of the native window handle's window, else of the
    /// nearest ancestor's window the reader knows, by `GetClassName`.
    NearestWindowClass,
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
            | Self::NearestWindowClass
            | Self::NearestWindowParentClass
            | Self::NearestWindowTopLevelClass => ValueKind::Text,
            Self::ControlType
            | Self::LandmarkType
            | Self::NearestWindowControlId
            | Self::Integer => ValueKind::Integer,
            Self::LiveSetting => ValueKind::LiveSetting,
            Self::Count => ValueKind::Count,
            Self::Flag | Self::NearestWindowShown | Self::ControlAndContent => ValueKind::Flag,
            Self::Rect => ValueKind::Rect,
            Self::Window => ValueKind::Window,
            Self::Process => ValueKind::Process,
            Self::Number => ValueKind::Number,
            Self::Cell => ValueKind::Cell,
            Self::TableCounts => ValueKind::TableCounts,
        }
    }

    /// Whether it makes nothing of an empty text, a zero, or a true for whether the
    /// element is content, which UI Automation gives for an element that lacks what is
    /// asked: a cache that gives one then need not tell the two apart.
    #[must_use]
    pub const fn takes_a_default_as_none(self) -> bool {
        match self {
            Self::Text
            | Self::FirstText
            | Self::Shortcut
            | Self::Count
            | Self::Window
            | Self::LandmarkType
            | Self::ControlAndContent
            | Self::NearestWindowClass
            | Self::NearestWindowShown
            | Self::NearestWindowControlId
            | Self::NearestWindowParentClass
            | Self::NearestWindowTopLevelClass => true,
            Self::Flag
            | Self::Rect
            | Self::Process
            | Self::Number
            | Self::Cell
            | Self::TableCounts
            | Self::ControlType
            | Self::Integer
            | Self::LiveSetting => false,
        }
    }
}

/// How a property is read through MSAA by a row of the table: an `IAccessible`
/// call, or a read of the window the object is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MsaaRow {
    /// One of its text fields.
    Text(TextField),
    /// `accLocation`.
    Location,
    /// A fact of the window the object is in, read from the window alone,
    /// so that it needs no object.
    OfWindow(WindowRead),
    /// The ids the object was reached at, with the child id it is held by:
    /// no call.
    Address,
}

/// A fact of an object's window that MSAA reads ([`MsaaRow::OfWindow`]).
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

impl MsaaRow {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Text(_)
            | Self::OfWindow(
                WindowRead::Class | WindowRead::ParentClass | WindowRead::TopLevelClass,
            ) => ValueKind::Text,
            Self::OfWindow(WindowRead::ControlId) => ValueKind::Integer,
            Self::Location => ValueKind::Rect,
            Self::OfWindow(WindowRead::Handle) => ValueKind::Window,
            Self::OfWindow(WindowRead::Process) => ValueKind::Process,
            Self::OfWindow(WindowRead::Shown | WindowRead::SystemMenu | WindowRead::Focused) => {
                ValueKind::Flag
            }
            Self::OfWindow(WindowRead::Provider) => ValueKind::Probe,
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
        match self {
            Self::OfWindow(
                WindowRead::Process | WindowRead::Provider | WindowRead::ParentClass,
            )
            | Self::Text(_)
            | Self::Location => true,
            Self::OfWindow(
                WindowRead::Handle
                | WindowRead::Class
                | WindowRead::Shown
                | WindowRead::SystemMenu
                | WindowRead::ControlId
                | WindowRead::TopLevelClass
                | WindowRead::Focused,
            )
            | Self::Address => false,
        }
    }

    /// Whether the read is a call to the object itself, so that it fails as
    /// every such call does once the object has gone: false for a read of
    /// its window from Windows or of the ids it was reached at.
    #[must_use]
    pub const fn calls_the_object(self) -> bool {
        match self {
            Self::Text(_) | Self::Location => true,
            Self::OfWindow(_) | Self::Address => false,
        }
    }
}
