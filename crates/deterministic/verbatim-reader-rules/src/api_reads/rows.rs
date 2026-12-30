//! How UI Automation's cache and MSAA read each property where that is plain: some of
//! UI Automation's ids and a conversion, or one call or fact of MSAA's. The compiler
//! asks for a line here of each property of the table
//! ([`verbatim_model::property`]).

use verbatim_model::property::{PropertyId, ValueKind};
use verbatim_windows_calls::api::msaa::TextField;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::uia::numbers::property;

/// How the APIs read a property by no rule of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    /// How UI Automation's cache gives it.
    pub uia: Option<UiaRow>,
    /// How MSAA answers it.
    pub msaa: Option<MsaaRow>,
}

/// How a property is read from UI Automation's cache by its row.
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
    /// The one integer, absent when zero, of how many rows or columns a cell takes: a
    /// count whose default is one, which an element that is no cell has not said.
    Span,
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
    /// What a rule can name of the native window handle's window, else of the
    /// nearest ancestor's window the reader knows.
    NearestWindow,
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
    /// The class name of the nearest window's parent, by `GetAncestor` and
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
            | Self::NearestWindowParentClass
            | Self::NearestWindowTopLevelClass => ValueKind::Text,
            Self::NearestWindow => ValueKind::RawWindow,
            Self::ControlType | Self::LandmarkType | Self::Integer => ValueKind::Integer,
            Self::LiveSetting => ValueKind::LiveSetting,
            Self::Count | Self::Span => ValueKind::Count,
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
            | Self::NearestWindow
            | Self::NearestWindowShown
            | Self::NearestWindowParentClass
            | Self::NearestWindowTopLevelClass => true,
            Self::Flag
            | Self::Rect
            | Self::Span
            | Self::Process
            | Self::Number
            | Self::Cell
            | Self::TableCounts
            | Self::ControlType
            | Self::Integer
            | Self::LiveSetting => false,
        }
    }

    /// Whether it asks Windows of the element's nearest window, and so gives the
    /// same for every element in that window.
    #[must_use]
    pub const fn is_of_the_window(self) -> bool {
        match self {
            Self::NearestWindow
            | Self::NearestWindowShown
            | Self::NearestWindowParentClass
            | Self::NearestWindowTopLevelClass => true,
            Self::Text
            | Self::FirstText
            | Self::Shortcut
            | Self::Count
            | Self::Span
            | Self::Flag
            | Self::Rect
            | Self::Window
            | Self::Process
            | Self::Number
            | Self::Cell
            | Self::TableCounts
            | Self::ControlAndContent
            | Self::ControlType
            | Self::LandmarkType
            | Self::Integer
            | Self::LiveSetting => false,
        }
    }
}

/// How a property is read through MSAA by its row: an `IAccessible`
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
    /// What a rule can name of the window.
    Raw,
    /// The class name of the window's parent, absent for one with none.
    ParentClass,
    /// The class name of the window's top-level window.
    TopLevelClass,
    /// Whether the window has the keyboard focus of the thread that owns it, by
    /// `GetGUIThreadInfo`.
    Focused,
    /// The version of the program that owns the window, absent for one that gives
    /// none.
    ProgramVersion,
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
            Self::OfWindow(WindowRead::ProgramVersion) => ValueKind::Version,
            Self::OfWindow(WindowRead::Raw) => ValueKind::RawWindow,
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
    /// time, the parent's class, as a window may have no parent, and a program's
    /// version, as a program may give none.
    #[must_use]
    pub const fn can_miss(self) -> bool {
        match self {
            Self::OfWindow(
                WindowRead::Process
                | WindowRead::Provider
                | WindowRead::ParentClass
                | WindowRead::ProgramVersion,
            )
            | Self::Text(_)
            | Self::Location => true,
            Self::OfWindow(
                WindowRead::Handle
                | WindowRead::Class
                | WindowRead::Shown
                | WindowRead::SystemMenu
                | WindowRead::Raw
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

/// The [`UiaRow`] of a line, if it has one.
macro_rules! uia_row {
    ($id:ident) => {
        None
    };
    ($id:ident, $($uia:ident),+ => $conversion:ident) => {{
        assert!(
            UiaConversion::$conversion.gives().is(PropertyId::$id.entry().kind),
            concat!("the `uia` row of `", stringify!($id), "` gives another kind of value")
        );
        Some(UiaRow {
            ids: &[$(property::$uia),+],
            conversion: UiaConversion::$conversion,
        })
    }};
}

/// The [`MsaaRow`] of a line, if it has one.
macro_rules! msaa_row {
    ($id:ident) => {
        None
    };
    ($id:ident, Text($field:ident)) => {
        msaa_row!(@ $id, MsaaRow::Text(TextField::$field))
    };
    ($id:ident, OfWindow($fact:ident)) => {
        msaa_row!(@ $id, MsaaRow::OfWindow(WindowRead::$fact))
    };
    ($id:ident, $read:ident) => {
        msaa_row!(@ $id, MsaaRow::$read)
    };
    (@ $id:ident, $row:expr) => {{
        assert!(
            $row.gives().is(PropertyId::$id.entry().kind),
            concat!("the `msaa` row of `", stringify!($id), "` gives another kind of value")
        );
        Some($row)
    }};
}

/// Declares [`rows`]. A property is among those that no API reads plainly, or has a
/// line with a row for each API that does: `uia` is the ids asked of the cache, by
/// their names in [`property`], and the [`UiaConversion`] that makes its value of
/// theirs, and `msaa` the one call or fact that answers it, an [`MsaaRow`].
macro_rules! rows {
    (
        none: $($ruled:ident),+;
        $($id:ident $(, uia [$($uia:tt)+])? $(, msaa [$($msaa:tt)+])?;)+
    ) => {
        /// How the APIs read `id` by no rule of its own.
        #[must_use]
        pub const fn rows(id: PropertyId) -> Rows {
            match id {
                $(PropertyId::$ruled)|+ => Rows { uia: None, msaa: None },
                $(PropertyId::$id => Rows {
                    uia: const { uia_row!($id $(, $($uia)+)?) },
                    msaa: const { msaa_row!($id $(, $($msaa)+)?) },
                },)+
            }
        }

        // What a node's window answers UI Automation, it answers MSAA too: the two
        // share what one window was asked.
        const _: () = {
            $(assert!(
                match rows(PropertyId::$id) {
                    Rows { uia: Some(row), msaa } if row.conversion.is_of_the_window() => {
                        matches!(msaa, Some(MsaaRow::OfWindow(_)))
                    }
                    Rows { .. } => true,
                },
                concat!(stringify!($id), " is of the window by UI Automation and not by MSAA"),
            );)+
        };
    };
}

rows! {
    none: Role, Value, States, RuntimeId, ValueFromSelection, Suggestions, ComboBoxList, ChildCount, ListShortcut, ClientChildCount, SelectedInContainer, TextCanBeSelected, WindowLineCount, ContainingGrid, RowHeaderText, ColumnHeaderText, ControllerFor, Ia2Attributes, Ia2UniqueId, FocusInside;
    Name, uia [NAME => Text];
    Description, uia [FULL_DESCRIPTION, HELP_TEXT => FirstText], msaa [Text(Description)];
    KeyboardShortcut, uia [ACCESS_KEY, ACCELERATOR_KEY => Shortcut], msaa [Text(Shortcut)];
    PositionInSet, uia [POSITION_IN_SET => Count];
    SetSize, uia [SIZE_OF_SET => Count];
    Level, uia [LEVEL => Count];
    Rect, uia [BOUNDING_RECTANGLE => Rect], msaa [Location];
    ClassName, uia [CLASS_NAME => Text], msaa [OfWindow(Class)];
    AutomationId, uia [AUTOMATION_ID => Text];
    NativeWindow, uia [NATIVE_WINDOW => Window], msaa [OfWindow(Handle)];
    Process, uia [PROCESS_ID => Process], msaa [OfWindow(Process)];
    HasKeyboardFocus, uia [HAS_KEYBOARD_FOCUS => Flag];
    HasTextPattern, uia [HAS_TEXT => Flag];
    RangeValue, uia [RANGE_VALUE => Number];
    Cell, uia [GRID_ITEM_ROW, GRID_ITEM_COLUMN => Cell];
    TableCounts, uia [GRID_ROW_COUNT, GRID_COLUMN_COUNT => TableCounts];
    HasValuePattern, uia [IS_VALUE_PATTERN_AVAILABLE => Flag];
    ValueIsReadOnly, uia [VALUE_IS_READ_ONLY => Flag];
    RawWindow, uia [NATIVE_WINDOW => NearestWindow], msaa [OfWindow(Raw)];
    MsaaAddress, msaa [Address];
    WindowShown, uia [NATIVE_WINDOW => NearestWindowShown], msaa [OfWindow(Shown)];
    IsContent, uia [IS_CONTROL_ELEMENT, IS_CONTENT_ELEMENT => ControlAndContent];
    SystemMenu, msaa [OfWindow(SystemMenu)];
    UiaProvider, msaa [OfWindow(Provider)];
    FrameworkId, uia [FRAMEWORK_ID => Text];
    ProviderDescription, uia [PROVIDER_DESCRIPTION => Text];
    Offscreen, uia [IS_OFFSCREEN => Flag];
    ItemStatus, uia [ITEM_STATUS => Text];
    ControlType, uia [CONTROL_TYPE => ControlType];
    RowSpan, uia [GRID_ITEM_ROW_SPAN => Span];
    ColumnSpan, uia [GRID_ITEM_COLUMN_SPAN => Span];
    LocalizedControlType, uia [LOCALIZED_CONTROL_TYPE => Text];
    AriaRole, uia [ARIA_ROLE => Text];
    AriaProperties, uia [ARIA_PROPERTIES => Text];
    LandmarkType, uia [LANDMARK_TYPE => LandmarkType];
    HasTablePattern, uia [IS_TABLE_PATTERN_AVAILABLE => Flag];
    HasInvokePattern, uia [IS_INVOKE_PATTERN_AVAILABLE => Flag];
    ParentWindowClass, uia [NATIVE_WINDOW => NearestWindowParentClass], msaa [OfWindow(ParentClass)];
    TopLevelWindowClass, uia [NATIVE_WINDOW => NearestWindowTopLevelClass], msaa [OfWindow(TopLevelClass)];
    LiveSetting, uia [LIVE_SETTING => LiveSetting];
    LegacyState, uia [LEGACY_STATE => Integer];
    LegacyDescription, uia [LEGACY_DESCRIPTION => Text];
    WindowFocused, msaa [OfWindow(Focused)];
    ApplicationVersion, msaa [OfWindow(ProgramVersion)];
}
