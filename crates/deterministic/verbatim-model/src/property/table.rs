//! The one list of properties: `properties!` makes of each line its
//! [`PropertyId`], its entry in [`PROPERTIES`] and its type in [`props`], so
//! that none can have one and lack another. A property travels by its id's name
//! and is ordered by its place, so a recording holds both: neither changes, and a
//! new property goes at the end.

use serde::{Deserialize, Serialize};

use crate::speech::SegmentContent;

use super::{PropertyApis, PropertyEntry, ValueKind};

/// The type of the values of a [`ValueKind`], [`PropertyValue`](super::PropertyValue)'s
/// of that name.
macro_rules! value_type {
    (Text) => { String };
    (Role) => { crate::Role };
    (States) => { crate::StateSet };
    (Count) => { u32 };
    (Integer) => { i32 };
    (Flag) => { bool };
    (Rect) => { crate::Rect };
    (Window) => { crate::WindowHandle };
    (Process) => { crate::Pid };
    (RuntimeId) => { crate::objects::RuntimeId };
    (RuntimeIds) => { Vec<crate::objects::RuntimeId> };
    (LiveSetting) => { crate::LiveSetting };
    (Number) => { crate::property::Number };
    (Cell) => { crate::CellPosition };
    (TableCounts) => { crate::TableCounts };
    (MsaaAddress) => { crate::objects::HeldIds };
    (Probe) => { crate::objects::Probe };
    (Attributes) => { crate::property::Attributes };
    (RawWindow) => { crate::window::RawWindow };
    (HeaderTexts) => { Vec<crate::property::HeaderText> };
}

/// Marks a property whose reader the table says is UI Automation's cache.
macro_rules! cached {
    (UIA, $id:ident) => {
        impl crate::property::CachedProperty for $id {}
    };
    (UIA_AND_MSAA, $id:ident) => {
        impl crate::property::CachedProperty for $id {}
    };
    ($apis:ident, $id:ident) => {};
}

/// Declares the properties. A line is a property's docs, its id, its name as
/// an extension names it, its [`ValueKind`], and which of [`PropertyApis`]'
/// constants says what reads it. How each reads it is the readers'.
macro_rules! properties {
    ($(
        $(#[$doc:meta])*
        $id:ident, $name:literal, $kind:ident, $apis:ident;
    )+) => {
        /// One property of the table, as a request names it and an answer carries
        /// it.
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        pub enum PropertyId {
            $( $(#[$doc])* $id, )+
        }

        impl PropertyId {
            /// This property's entry in the table.
            #[must_use]
            pub const fn entry(self) -> &'static PropertyEntry {
                match self {
                    $( Self::$id => &PropertyEntry {
                        id: Self::$id,
                        name: $name,
                        kind: ValueKind::$kind,
                        apis: PropertyApis::$apis,
                    }, )+
                }
            }
        }

        /// The whole table, in [`PropertyId`] order.
        pub const PROPERTIES: &[PropertyEntry] = &[ $( *PropertyId::$id.entry() ),+ ];

        /// The properties as types, one per entry of the table.
        pub mod props {
            use crate::property::{Property, PropertyId, PropertyValue};

            $(
                #[doc = concat!("[`PropertyId::", stringify!($id), "`].")]
                #[derive(Clone, Copy, Debug)]
                pub struct $id;

                impl Property for $id {
                    const ID: PropertyId = PropertyId::$id;
                    type Value = value_type!($kind);

                    fn take(value: PropertyValue) -> Option<Self::Value> {
                        match value {
                            PropertyValue::$kind(value) => Some(value),
                            _ => None,
                        }
                    }

                    fn give(value: Self::Value) -> PropertyValue {
                        PropertyValue::$kind(value)
                    }
                }

                cached!($apis, $id);
            )+
        }
    };
}

properties! {
    /// The accessible name.
    Name, "name", Text, UIA_AND_MSAA;
    /// The normalized role.
    Role, "role", Role, UIA_AND_MSAA;
    /// The value: a field's text, a slider's position, a combo box's
    /// selection.
    Value, "value", Text, UIA_RULE_AND_MSAA;
    /// The normalized states.
    States, "states", States, UIA_AND_MSAA;
    /// The description, when it adds to the name.
    Description, "description", Text, UIA_AND_MSAA;
    /// The keyboard shortcut the object advertises.
    KeyboardShortcut, "keyboard shortcut", Text, UIA_AND_MSAA;
    /// The one-based position in the containing set.
    PositionInSet, "position in set", Count, UIA_AND_MSAA;
    /// The size of the containing set.
    SetSize, "set size", Count, UIA_AND_MSAA;
    /// The nesting level: from 1 in UI Automation and `IAccessible2`, and from 0
    /// in Windows' tree view, as NVDA reads each.
    Level, "level", Count, UIA_AND_MSAA;
    /// The bounding rectangle in screen coordinates.
    Rect, "rectangle", Rect, UIA_AND_MSAA;
    /// The object's own class name: UI Automation's `ClassName`.
    ClassName, "class name", Text, UIA_AND_MSAA;
    /// UI Automation's `AutomationId`.
    AutomationId, "automation id", Text, UIA;
    /// The window the object is, when it is one.
    NativeWindow, "window", Window, UIA_AND_MSAA;
    /// The process that serves the object.
    Process, "process", Process, UIA_AND_MSAA;
    /// UI Automation's runtime id.
    RuntimeId, "runtime id", RuntimeId, UIA_RULE;
    /// Whether the object has the keyboard focus.
    HasKeyboardFocus, "has keyboard focus", Flag, UIA;
    /// Whether the object has a text pattern.
    HasTextPattern, "has text pattern", Flag, UIA;
    /// A range value's current value.
    RangeValue, "range value", Number, UIA;
    /// Where the object is in a grid, when it is a grid's cell.
    Cell, "cell", Cell, UIA;
    /// A table's row and column counts.
    TableCounts, "table counts", TableCounts, UIA;
    /// Whether the object's value is its first selected item's name: a
    /// combo box without the `Value` pattern, or a looping selector, as
    /// NVDA's `ComboBoxWithoutValuePattern` reads it.
    ValueFromSelection, "value from selection", Flag, UIA;
    /// Whether the object reports suggestions opening and closing and they
    /// are open: absent when it reports none (neither editable text nor a
    /// search field); else whether its controller-for relation names any
    /// element, read live, as NVDA's `EditableTextWithSuggestions` reads
    /// `controllerFor` when it handles the change.
    Suggestions, "suggestions", Flag, UIA_RULE;
    /// Whether the object has UI Automation's `Value` pattern.
    HasValuePattern, "has value pattern", Flag, UIA;
    /// Whether the object's `Value` pattern says that its value cannot be
    /// changed: absent when it does not say, for which NVDA asks the object's
    /// document (`nvda/source/NVDAObjects/UIA/__init__.py` 2105 to 2119).
    ValueIsReadOnly, "value is read-only", Flag, UIA;
    /// What Windows tells of the object's own window, or of its nearest
    /// ancestor's, that a rule can name, NVDA's `windowClassName` and
    /// `windowControlID` among it: read with no call into the application.
    RawWindow, "raw window", RawWindow, UIA_AND_MSAA;
    /// For a classic .NET Framework Windows Forms combo box (NVDA's
    /// `_NetFrameworkWinFormsComboBox`), the window of its drop-down list,
    /// by `GetComboBoxInfo`; absent for any other object.
    ComboBoxList, "combo box list", Window, UIA;
    /// How many children an expanded tree view item holds, which Core says
    /// as the focus newly expands, as NVDA's `SysTreeView32` item counts
    /// its children with the control's messages
    /// (`nvda/source/NVDAObjects/IAccessible/sysTreeView32.py` 171 to 187,
    /// `TreeViewItem._get_childCount`, and 216 to 226, `event_stateChange`).
    ChildCount, "child count", Count, MSAA;
    /// The MSAA ids an object was reached at after NVDA's focus redirect,
    /// with the child id the reader holds it by; read with no call. This
    /// and the two after it are read for a batch's operations alone,
    /// declared with the request list's contract before the readers read
    /// them (Claude, 2026-11-21).
    MsaaAddress, "msaa address", MsaaAddress, MSAA;
    /// Whether the object's own window, or its nearest ancestor's, is
    /// visible, read from Windows with no call into the application.
    WindowShown, "window shown", Flag, UIA_AND_MSAA;
    /// Whether UI Automation counts the object both a control and a
    /// content element.
    IsContent, "is content", Flag, UIA;
    /// Whether the object's own window, or its nearest ancestor's, has a
    /// system menu (`WS_SYSMENU`), read from Windows with no call into the
    /// application; absent for a UI Automation object. NVDA's MSAA
    /// top-level client is presentable by it.
    SystemMenu, "system menu", Flag, MSAA;
    /// The provider probe of the object's window, timed from its start:
    /// whether the window has a UI Automation provider NVDA uses
    /// (`docs/parity/backends.md`, "The UIA provider probe"); absent for a
    /// UI Automation object. Read for the focus job alone, which writes
    /// Core's verdict from it as it writes a walk's probes (Claude,
    /// 2026-12-06).
    UiaProvider, "uia provider", Probe, MSAA;
    /// The keyboard shortcut of an object whose role is a list, and none for
    /// any other: what an entered ancestor's speech says of a shortcut
    /// (`speech/speech.py` 969 to 976), read without a call for any other role.
    ListShortcut, "list shortcut", Text, UIA_AND_MSAA;
    /// The child count of a generic client: an MSAA client object at child 0
    /// whose MSAA role is client, which NVDA classes by its child count;
    /// absent for any other object, and for a UI Automation element.
    ClientChildCount, "client child count", Count, MSAA;
    /// The UI framework the object is made with, as UI Automation's
    /// `FrameworkId` names it.
    FrameworkId, "framework id", Text, UIA;
    /// UI Automation's description of the providers that serve the object.
    ProviderDescription, "provider description", Text, UIA;
    /// Whether UI Automation says that the object is off screen: cached with an
    /// event whose states are not, as NVDA says nothing of a progress bar that
    /// is (`nvda/source/NVDAObjects/behaviors.py` 44 to 52).
    Offscreen, "off screen", Flag, UIA;
    /// What the application says of the state of an object's item, as UI
    /// Automation's `ItemStatus` gives it (`nvda/source/UIAHandler/__init__.py`
    /// 236): told as the focus's changes, and read in no read set.
    ItemStatus, "item status", Text, UIA;
    /// UI Automation's own number for the control's type, before it is a role:
    /// a custom control's when the provider gives none, so never missing.
    ControlType, "control type", Integer, UIA;
    /// How many rows a grid's cell spans: none when the cell gives none, which
    /// NVDA takes as one (`nvda/source/NVDAObjects/UIA/__init__.py` 2252).
    RowSpan, "row span", Count, UIA;
    /// How many columns a grid's cell spans, as [`Self::RowSpan`] (2289).
    ColumnSpan, "column span", Count, UIA;
    /// The control type's name in the application's own words, as UI
    /// Automation's `LocalizedControlType` gives it: empty when none.
    LocalizedControlType, "localized control type", Text, UIA;
    /// The ARIA roles of an element of a web page, as UI Automation's
    /// `AriaRole` gives them, several with spaces between: empty when none
    /// (`nvda/source/NVDAObjects/UIA/web.py` 361 and 427).
    AriaRole, "ARIA role", Text, UIA;
    /// The ARIA properties of an element of a web page, as UI Automation's
    /// `AriaProperties` gives them, `name=value` with semicolons between: empty
    /// when none (`nvda/source/NVDAObjects/UIA/web.py` 385 to 418).
    AriaProperties, "ARIA properties", Text, UIA;
    /// UI Automation's number for the landmark an element is: none for one that
    /// is none, its number then 0 (`nvda/source/NVDAObjects/UIA/web.py` 421 to
    /// 423).
    LandmarkType, "landmark type", Integer, UIA;
    /// Whether UI Automation's table pattern is available, by which NVDA tells
    /// a table from a grid used for layout
    /// (`nvda/source/NVDAObjects/UIA/chromium.py` 55).
    HasTablePattern, "has a table pattern", Flag, UIA;
    /// Whether UI Automation's invoke pattern is available, by which NVDA says
    /// "clickable" of a static text, a grouping, a section or a graphic of a web
    /// page (`nvda/source/NVDAObjects/UIA/web.py` 370 to 383).
    HasInvokePattern, "has an invoke pattern", Flag, UIA;
    /// How many items are selected in what manages the selection of an item, as UI
    /// Automation's second selection pattern counts them: none for one that names no
    /// such container, or whose container has no such pattern. NVDA leaves "selected"
    /// out of a focus that is the only one (`nvda/source/speech/speech.py` 797 to 816).
    SelectedInContainer, "selected in its container", Count, UIA_RULE;
    /// Whether the text of a control can be selected, as its UI Automation text
    /// pattern says (`SupportedTextSelection`): none for one whose role alone
    /// makes its text navigable ([`Role::has_navigable_text`]) or that has no
    /// text pattern, which are not asked. NVDA gives the caret keys to one whose
    /// text can be (`nvda/source/NVDAObjects/UIA/__init__.py` 1481 to 1491).
    ///
    /// [`Role::has_navigable_text`]: crate::Role::has_navigable_text
    TextCanBeSelected, "text can be selected", Flag, UIA_RULE;
    /// How many lines a control's window says it has (`EM_GETLINECOUNT`), read
    /// only where NVDA reads it: the window's caret is in it and blinks, and
    /// nothing else makes the control one that edits text. None anywhere else, and
    /// of a window read plain, as a hung one is, which is not asked.
    /// NVDA takes a window with lines as an edit field it does not know, and one
    /// with none as drawn text (`nvda/source/NVDAObjects/window/__init__.py` 138
    /// to 148).
    WindowLineCount, "window line count", Count, UIA_RULE_AND_MSAA;
    /// The runtime id of the grid a cell is in, which tells which table it is:
    /// NVDA's `tableID` (`nvda/source/NVDAObjects/UIA/__init__.py` 2322 to
    /// 2334). None for what is no cell.
    ContainingGrid, "containing grid", RuntimeId, UIA_RULE;
    /// What each of a cell's row headers but itself has for a text, in the
    /// application's order: what NVDA's `rowHeaderText` joins with spaces, leaving
    /// out those with none (`nvda/source/NVDAObjects/UIA/__init__.py` 2266 to
    /// 2281). None for what is no cell of a table. Reading it calls the application
    /// for each header.
    RowHeaderText, "row header text", HeaderTexts, UIA_RULE;
    /// What each of a cell's column headers has for a text, as
    /// [`Self::RowHeaderText`] (2294 to 2309).
    ColumnHeaderText, "column header text", HeaderTexts, UIA_RULE;
    /// The class name of the parent of the object's own window, or of its
    /// nearest ancestor's, none for a window with no parent: read from
    /// Windows with no call into the application.
    ParentWindowClass, "parent window class", Text, UIA_AND_MSAA;
    /// The class name of the top-level window of the object's own window, or of
    /// its nearest ancestor's: read from Windows with no call into the
    /// application.
    TopLevelWindowClass, "top-level window class", Text, UIA_AND_MSAA;
    /// The runtime ids of the elements it controls (`ControllerFor`), as a
    /// search box controls its suggestions (`nvda/source/NVDAObjects/__init__.py`
    /// 1314). None for one that names none.
    ControllerFor, "controller for", RuntimeIds, UIA_RULE;
    /// How urgent the changes of a live region are, none for an element that
    /// does not say.
    LiveSetting, "live setting", LiveSetting, UIA;
    /// The state its legacy MSAA pattern gives, as MSAA's own bits: what NVDA
    /// reads the checked state of a Windows Forms menu item from
    /// (`nvda/source/NVDAObjects/UIA/__init__.py` 2627 to 2643). UI Automation
    /// makes one itself for an element with no such pattern.
    LegacyState, "legacy state", Integer, UIA;
    /// The description its legacy MSAA pattern gives (2645 to 2663).
    LegacyDescription, "legacy description", Text, UIA;
    /// The attributes an `IAccessible2` object gives of itself, NVDA's
    /// `IA2Attributes` (`NVDAObjects/IAccessible/__init__.py` 1447 to 1457).
    Ia2Attributes, "IAccessible2 attributes", Attributes, IA2;
    /// An `IAccessible2` object's number in its window, NVDA's `IA2UniqueID`
    /// (825).
    Ia2UniqueId, "IAccessible2 unique id", Integer, IA2;
    /// Whether an MSAA object says that something inside it has the keyboard
    /// focus (`accFocus`), and not only itself: what NVDA's Acrobat support
    /// asks of a document (`nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py`
    /// 259 to 270).
    FocusInside, "focus inside", Flag, MSAA;
    /// Whether an MSAA object's window has the keyboard focus of the thread
    /// that owns it, read from Windows with no call into the application. A
    /// thread has no focus while another program is in front, once it has
    /// handled losing its place. NVDA asks this of Outlook's grids
    /// (`nvda/source/appModules/outlook.py` 290 to 295) and Firefox's embedded
    /// objects (`nvda/source/NVDAObjects/IAccessible/mozilla.py` 199 to 205),
    /// and asks the thread in front for Office's dialogs
    /// (`nvda/source/NVDAObjects/IAccessible/msOffice.py` 20 to 25).
    WindowFocused, "window focused", Flag, MSAA;
    /// The version of the program that owns the object's window, as
    /// [`ProgramVersion`](crate::ProgramVersion) writes it, none for a program that
    /// gives none. It is asked of a window, by its handle, for a control of either
    /// interface, and calls no application, but may wait for the disk. NVDA's is of
    /// a control's app module (`nvda/source/appModuleHandler.py` 558 to 600).
    ApplicationVersion, "application version", Text, MSAA;
}

/// Hands to the macro `$then` the properties that are said plainly, each with its
/// words: a text or a count of which nothing is said but its value, in those words.
/// When one is said is Core's (its `features/announcement/speech.rs`), which does not
/// compile without a place for each; a property that needs a rule to say it is said
/// there alone, and is not here.
///
/// `(as Kind)` says it with no words of its own, a span of that kind of
/// [`SegmentContent`], `Text` for one that is no more than
/// words. `(in "text")` says it in a text of `verbatim-i18n`, whose `$value` it is.
#[macro_export]
macro_rules! said_plainly {
    ($then:ident) => {
        $then! {
            Description (as Description),
        }
    };
}

/// What a [`Plain`] is said by.
macro_rules! plain_content {
    ($id:ident, $value:ident, as $kind:ident) => {
        SegmentContent::$kind($value)
    };
    ($id:ident, $value:ident, in $text:literal) => {
        SegmentContent::Phrase(crate::speech::Phrase::Property(Plain::$id, $value))
    };
}

/// Makes [`Plain`] of `said_plainly!`'s list.
macro_rules! plain_properties {
    ($($plain:ident ($($form:tt)+),)+) => {
        /// A property said plainly: a text, or a count's digits, in the words that its
        /// line of [`said_plainly!`](crate::said_plainly) gives.
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        pub enum Plain {
            $(
                #[doc = concat!("[`PropertyId::", stringify!($plain), "`].")]
                $plain,
            )+
        }

        impl Plain {
            /// Each of them, in no order that means anything.
            pub const ALL: &'static [Self] = &[$(Self::$plain,)+];

            /// The property.
            #[must_use]
            pub const fn property(self) -> PropertyId {
                match self {
                    $(Self::$plain => PropertyId::$plain,)+
                }
            }

            /// What says `value` of it.
            #[must_use]
            pub const fn content(self, value: String) -> SegmentContent {
                match self {
                    $(Self::$plain => plain_content!($plain, value, $($form)+),)+
                }
            }
        }

        $(
            const _: () = assert!(
                matches!(PropertyId::$plain.entry().kind, ValueKind::Text | ValueKind::Count),
                concat!("`", stringify!($plain), "` is said plainly, and is neither a text nor a count")
            );
        )+
    };
}

said_plainly!(plain_properties);
