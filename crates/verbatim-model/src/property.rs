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

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::objects::{HeldIds, Probe};
use crate::{CellPosition, Pid, Rect, Role, StateSet, TableCounts, WindowHandle};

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
    /// What an object's text says of it: its selected text, or else the
    /// line at its caret, or its first line when it has no caret, as
    /// NVDA's object speech reads an object's text content.
    TextSummary,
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
    /// The class name of the object's own window, or of its nearest
    /// ancestor's, as NVDA's `windowClassName` is: read from Windows with
    /// no call into the application.
    WindowClass,
    /// For a classic .NET Framework Windows Forms combo box (NVDA's
    /// `_NetFrameworkWinFormsComboBox`), the window of its drop-down list,
    /// by `GetComboBoxInfo`; absent for any other object.
    ComboBoxList,
    /// The automation id of the element's raw-view parent, which a UI
    /// Automation focus tell carries for the task switcher's item alone:
    /// no cache holds a parent's property, so the listener's check thread
    /// reads it with one call, as NVDA's File Explorer module reads the
    /// item's parent when it chooses the item's class
    /// (`docs/nvda/app-modules-mechanism.md`).
    ParentAutomationId,
    /// How many children an expanded tree view item holds, which Core says
    /// as the focus newly expands, as NVDA's `SysTreeView32` item counts
    /// its children with the control's messages
    /// (`docs/nvda/speech.md`, "How many items an expanded tree view item
    /// holds").
    ChildCount,
    /// Whether the object, or an ancestor up to the desktop, has the
    /// focused state, by a walk of MSAA parents; absent for a UI
    /// Automation object, whose focus is read in full. This and the three
    /// after it are read for a batch's operations alone, declared with the
    /// request list's contract before the readers read them (Claude, 2026-11-21).
    FocusedWithin,
    /// The MSAA ids an object was reached at after NVDA's focus redirect,
    /// with the child id the reader holds it by; read with no call.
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
    /// top-level client is presentable by it
    /// (`docs/design/live-focus.md`, section 6.7).
    SystemMenu,
    /// The provider probe of the object's window, timed from its start:
    /// whether the window has a UI Automation provider NVDA uses
    /// (`docs/parity/backends.md`, "The UIA provider probe"); absent for a
    /// UI Automation object. Read for the focus job alone, which writes
    /// Core's verdict from it as it writes a walk's probes (Claude,
    /// 2026-12-06).
    UiaProvider,
    /// The keyboard shortcut of an object whose role is a list, and none
    /// for any other: what an entered ancestor's speech says of a shortcut
    /// (`speech/speech.py` 969 to 976), read without a call for any other
    /// role (`docs/design/live-focus.md`, section 13.6).
    ListShortcut,
    /// The child count of a generic client: an MSAA client object at child
    /// 0 whose MSAA role is client, which NVDA
    /// classes by its child count (`docs/design/live-focus.md`, section
    /// 13.7); absent for any other object, and for a UI Automation element.
    ClientChildCount,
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
            Self::TextSummary => &TEXT_SUMMARY,
            Self::ValueFromSelection => &VALUE_FROM_SELECTION,
            Self::Suggestions => &SUGGESTIONS,
            Self::HasValuePattern => &HAS_VALUE_PATTERN,
            Self::WindowClass => &WINDOW_CLASS,
            Self::ComboBoxList => &COMBO_BOX_LIST,
            Self::ParentAutomationId => &PARENT_AUTOMATION_ID,
            Self::ChildCount => &CHILD_COUNT,
            Self::FocusedWithin => &FOCUSED_WITHIN,
            Self::MsaaAddress => &MSAA_ADDRESS,
            Self::WindowShown => &WINDOW_SHOWN,
            Self::IsContent => &IS_CONTENT,
            Self::SystemMenu => &SYSTEM_MENU,
            Self::UiaProvider => &UIA_PROVIDER,
            Self::ListShortcut => &LIST_SHORTCUT,
            Self::ClientChildCount => &CLIENT_CHILD_COUNT,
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
    /// A [`Role`].
    Role,
    /// A [`StateSet`].
    States,
    /// A count or a one-based position.
    Count,
    /// Yes or no.
    Flag,
    /// A [`Rect`].
    Rect,
    /// A [`WindowHandle`].
    Window,
    /// A [`Pid`].
    Process,
    /// A [`RuntimeId`].
    RuntimeId,
    /// A [`Number`].
    Number,
    /// A [`CellPosition`].
    Cell,
    /// A [`TableCounts`].
    TableCounts,
    /// A [`TextSummary`].
    TextSummary,
    /// A [`HeldIds`].
    MsaaAddress,
    /// A [`Probe`].
    Probe,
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
/// one whose setting is off, so its call is not made
/// (`books/dev/src/reference/crates/verbatim-model.md`, "Themes").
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

const NAME: PropertyEntry = PropertyEntry {
    id: PropertyId::Name,
    name: "name",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const ROLE: PropertyEntry = PropertyEntry {
    id: PropertyId::Role,
    name: "role",
    kind: ValueKind::Role,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const VALUE: PropertyEntry = PropertyEntry {
    id: PropertyId::Value,
    name: "value",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const STATES: PropertyEntry = PropertyEntry {
    id: PropertyId::States,
    name: "states",
    kind: ValueKind::States,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const DESCRIPTION: PropertyEntry = PropertyEntry {
    id: PropertyId::Description,
    name: "description",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Description),
};

const KEYBOARD_SHORTCUT: PropertyEntry = PropertyEntry {
    id: PropertyId::KeyboardShortcut,
    name: "keyboard shortcut",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::KeyboardShortcut),
};

const POSITION_IN_SET: PropertyEntry = PropertyEntry {
    id: PropertyId::PositionInSet,
    name: "position in set",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Position),
};

const SET_SIZE: PropertyEntry = PropertyEntry {
    id: PropertyId::SetSize,
    name: "set size",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Position),
};

const LEVEL: PropertyEntry = PropertyEntry {
    id: PropertyId::Level,
    name: "level",
    kind: ValueKind::Count,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: Some(NodeDetail::Level),
};

const RECT: PropertyEntry = PropertyEntry {
    id: PropertyId::Rect,
    name: "rectangle",
    kind: ValueKind::Rect,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const CLASS_NAME: PropertyEntry = PropertyEntry {
    id: PropertyId::ClassName,
    name: "class name",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const AUTOMATION_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::AutomationId,
    name: "automation id",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

const NATIVE_WINDOW: PropertyEntry = PropertyEntry {
    id: PropertyId::NativeWindow,
    name: "window",
    kind: ValueKind::Window,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const PROCESS: PropertyEntry = PropertyEntry {
    id: PropertyId::Process,
    name: "process",
    kind: ValueKind::Process,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const RUNTIME_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::RuntimeId,
    name: "runtime id",
    kind: ValueKind::RuntimeId,
    apis: PropertyApis::UIA,
    detail: None,
};

const HAS_KEYBOARD_FOCUS: PropertyEntry = PropertyEntry {
    id: PropertyId::HasKeyboardFocus,
    name: "has keyboard focus",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

const HAS_TEXT_PATTERN: PropertyEntry = PropertyEntry {
    id: PropertyId::HasTextPattern,
    name: "has text pattern",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

const RANGE_VALUE: PropertyEntry = PropertyEntry {
    id: PropertyId::RangeValue,
    name: "range value",
    kind: ValueKind::Number,
    apis: PropertyApis::UIA,
    detail: None,
};

const CELL: PropertyEntry = PropertyEntry {
    id: PropertyId::Cell,
    name: "cell",
    kind: ValueKind::Cell,
    apis: PropertyApis::UIA,
    detail: Some(NodeDetail::Cell),
};

const TABLE_COUNTS: PropertyEntry = PropertyEntry {
    id: PropertyId::TableCounts,
    name: "table counts",
    kind: ValueKind::TableCounts,
    apis: PropertyApis::UIA,
    detail: None,
};

const TEXT_SUMMARY: PropertyEntry = PropertyEntry {
    id: PropertyId::TextSummary,
    name: "text summary",
    kind: ValueKind::TextSummary,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const VALUE_FROM_SELECTION: PropertyEntry = PropertyEntry {
    id: PropertyId::ValueFromSelection,
    name: "value from selection",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

const SUGGESTIONS: PropertyEntry = PropertyEntry {
    id: PropertyId::Suggestions,
    name: "suggestions",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

const HAS_VALUE_PATTERN: PropertyEntry = PropertyEntry {
    id: PropertyId::HasValuePattern,
    name: "has value pattern",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

const WINDOW_CLASS: PropertyEntry = PropertyEntry {
    id: PropertyId::WindowClass,
    name: "window class",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const COMBO_BOX_LIST: PropertyEntry = PropertyEntry {
    id: PropertyId::ComboBoxList,
    name: "combo box list",
    kind: ValueKind::Window,
    apis: PropertyApis::UIA,
    detail: None,
};

const PARENT_AUTOMATION_ID: PropertyEntry = PropertyEntry {
    id: PropertyId::ParentAutomationId,
    name: "parent automation id",
    kind: ValueKind::Text,
    apis: PropertyApis::UIA,
    detail: None,
};

const CHILD_COUNT: PropertyEntry = PropertyEntry {
    id: PropertyId::ChildCount,
    name: "child count",
    kind: ValueKind::Count,
    apis: PropertyApis::MSAA,
    detail: None,
};

const FOCUSED_WITHIN: PropertyEntry = PropertyEntry {
    id: PropertyId::FocusedWithin,
    name: "focused within",
    kind: ValueKind::Flag,
    apis: PropertyApis::MSAA,
    detail: None,
};

const MSAA_ADDRESS: PropertyEntry = PropertyEntry {
    id: PropertyId::MsaaAddress,
    name: "msaa address",
    kind: ValueKind::MsaaAddress,
    apis: PropertyApis::MSAA,
    detail: None,
};

const WINDOW_SHOWN: PropertyEntry = PropertyEntry {
    id: PropertyId::WindowShown,
    name: "window shown",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA_AND_MSAA,
    detail: None,
};

const SYSTEM_MENU: PropertyEntry = PropertyEntry {
    id: PropertyId::SystemMenu,
    name: "system menu",
    kind: ValueKind::Flag,
    apis: PropertyApis::MSAA,
    detail: None,
};

const IS_CONTENT: PropertyEntry = PropertyEntry {
    id: PropertyId::IsContent,
    name: "is content",
    kind: ValueKind::Flag,
    apis: PropertyApis::UIA,
    detail: None,
};

const UIA_PROVIDER: PropertyEntry = PropertyEntry {
    id: PropertyId::UiaProvider,
    name: "uia provider",
    kind: ValueKind::Probe,
    apis: PropertyApis::MSAA,
    detail: None,
};

const CLIENT_CHILD_COUNT: PropertyEntry = PropertyEntry {
    id: PropertyId::ClientChildCount,
    name: "client child count",
    kind: ValueKind::Count,
    apis: PropertyApis::MSAA,
    detail: None,
};

const LIST_SHORTCUT: PropertyEntry = PropertyEntry {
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

pub use crate::objects::RuntimeId;

/// A number a property reads as a double, such as a range value. Two
/// numbers are equal when their bits are, so that a value compares with
/// itself.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Number(pub f64);

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Number {}

/// One property's value, as an answer carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropertyValue {
    /// A string.
    Text(String),
    /// A role.
    Role(Role),
    /// States.
    States(StateSet),
    /// A count or one-based position.
    Count(u32),
    /// Yes or no.
    Flag(bool),
    /// A rectangle.
    Rect(Rect),
    /// A window.
    Window(WindowHandle),
    /// A process.
    Process(Pid),
    /// A runtime id.
    RuntimeId(RuntimeId),
    /// A number.
    Number(Number),
    /// A grid cell's place.
    Cell(CellPosition),
    /// A table's counts.
    TableCounts(TableCounts),
    /// What an object's text says of it.
    TextSummary(TextSummary),
    /// The MSAA ids an object was reached at, and the child id it is held
    /// by.
    MsaaAddress(HeldIds),
    /// A window's provider probe.
    Probe(Probe),
}

/// What an object's text says of it, as NVDA's object speech reads it
/// (`docs/parity/focus-announcement.md`): its selected text when the
/// selection is not empty, else one line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSummary {
    /// The selected text.
    Selected(String),
    /// The line at the caret, or the first line when the text has no
    /// caret.
    Line(String),
}

impl PropertyValue {
    /// The type of this value.
    #[must_use]
    pub const fn kind(&self) -> ValueKind {
        match self {
            Self::Text(_) => ValueKind::Text,
            Self::Role(_) => ValueKind::Role,
            Self::States(_) => ValueKind::States,
            Self::Count(_) => ValueKind::Count,
            Self::Flag(_) => ValueKind::Flag,
            Self::Rect(_) => ValueKind::Rect,
            Self::Window(_) => ValueKind::Window,
            Self::Process(_) => ValueKind::Process,
            Self::RuntimeId(_) => ValueKind::RuntimeId,
            Self::Number(_) => ValueKind::Number,
            Self::Cell(_) => ValueKind::Cell,
            Self::TableCounts(_) => ValueKind::TableCounts,
            Self::TextSummary(_) => ValueKind::TextSummary,
            Self::MsaaAddress(_) => ValueKind::MsaaAddress,
            Self::Probe(_) => ValueKind::Probe,
        }
    }
}

/// One property as an answer gives it: its value, or `None` when the
/// object has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyAnswer {
    /// The property.
    pub id: PropertyId,
    /// Its value, `None` when the object has none.
    pub value: Option<PropertyValue>,
}

/// The properties a reader read, as they travel: each property the read
/// named, once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PropertyValues(pub Vec<PropertyAnswer>);

impl PropertyValues {
    /// The answer for `id`, `None` when the read did not name it.
    #[must_use]
    pub fn answer(&self, id: PropertyId) -> Option<&PropertyAnswer> {
        self.0.iter().find(|answer| answer.id == id)
    }
}

/// Why [`PropertyValues`] are not the answer to a set's read: the reader
/// broke the protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetMismatch {
    /// A property of the set has no answer.
    Missing(PropertyId),
    /// A property has more than one answer.
    Repeated(PropertyId),
    /// A property the set does not name was answered.
    Unasked(PropertyId),
    /// A property's value is not of its declared type.
    WrongKind {
        /// The property.
        id: PropertyId,
        /// The type its value had.
        found: ValueKind,
    },
}

impl fmt::Display for SetMismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(id) => write!(formatter, "no answer for {}", id.entry().name),
            Self::Repeated(id) => write!(formatter, "two answers for {}", id.entry().name),
            Self::Unasked(id) => write!(formatter, "an answer for {}, not asked", id.entry().name),
            Self::WrongKind { id, found } => write!(
                formatter,
                "{} answered as {found:?}, declared {:?}",
                id.entry().name,
                id.entry().kind
            ),
        }
    }
}

impl std::error::Error for SetMismatch {}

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

/// The properties as types, one marker per entry of the table.
pub mod props {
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
        /// [`PropertyId::TextSummary`].
        TextSummary,
        super::TextSummary,
        TextSummary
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
        /// [`PropertyId::FocusedWithin`].
        FocusedWithin,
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
mod tests {
    use super::*;

    crate::property_set! {
        /// A set for the tests.
        struct Focus {
            name: props::Name,
            role: props::Role,
            states: props::States,
            window: props::NativeWindow,
        }
    }

    fn answer(id: PropertyId, value: Option<PropertyValue>) -> PropertyAnswer {
        PropertyAnswer { id, value }
    }

    #[test]
    fn every_property_has_one_entry_in_the_table_in_order() {
        for (place, entry) in PROPERTIES.iter().enumerate() {
            assert_eq!(entry.id.entry(), entry);
            assert_eq!(
                PROPERTIES.iter().position(|other| other.id == entry.id),
                Some(place)
            );
            assert_eq!(
                PROPERTIES
                    .iter()
                    .filter(|other| other.name == entry.name)
                    .count(),
                1
            );
        }
        assert_eq!(PROPERTIES.len(), 36);
    }

    #[test]
    fn every_property_is_read_by_some_interface() {
        for entry in PROPERTIES {
            assert!(
                entry.apis.uia || entry.apis.msaa,
                "{} is read by no interface",
                entry.name
            );
        }
    }

    #[test]
    fn an_extension_names_a_property_by_its_entrys_name() {
        assert_eq!(
            PropertyId::named("automation id"),
            Some(PropertyId::AutomationId)
        );
        assert_eq!(PropertyId::named("colour"), None);
    }

    #[test]
    fn a_set_lists_its_properties_in_field_order() {
        assert_eq!(
            Focus::PROPERTIES,
            [
                PropertyId::Name,
                PropertyId::Role,
                PropertyId::States,
                PropertyId::NativeWindow
            ]
        );
    }

    #[test]
    fn a_sets_answer_parses_into_its_fields_in_any_order() {
        let values = PropertyValues(vec![
            answer(
                PropertyId::States,
                Some(PropertyValue::States(StateSet::new())),
            ),
            answer(
                PropertyId::Name,
                Some(PropertyValue::Text("Save".to_owned())),
            ),
            answer(PropertyId::NativeWindow, None),
            answer(PropertyId::Role, Some(PropertyValue::Role(Role::Button))),
        ]);
        let focus = Focus::parse(values).unwrap();
        assert_eq!(
            focus,
            Focus {
                name: Some("Save".to_owned()),
                role: Some(Role::Button),
                states: Some(StateSet::new()),
                window: None,
            }
        );
    }

    #[test]
    fn a_set_goes_out_and_back_unchanged() {
        let focus = Focus {
            name: None,
            role: Some(Role::Button),
            states: Some(StateSet::new()),
            window: Some(WindowHandle(7)),
        };
        assert_eq!(Focus::parse(focus.clone().into_values()), Ok(focus));
    }

    #[test]
    fn an_answer_missing_a_property_does_not_parse() {
        let values = PropertyValues(vec![
            answer(PropertyId::Name, None),
            answer(PropertyId::Role, None),
            answer(PropertyId::States, None),
        ]);
        assert_eq!(
            Focus::parse(values),
            Err(SetMismatch::Missing(PropertyId::NativeWindow))
        );
    }

    #[test]
    fn an_answer_naming_a_property_twice_does_not_parse() {
        let values = PropertyValues(vec![
            answer(PropertyId::Name, None),
            answer(PropertyId::Name, None),
        ]);
        assert_eq!(
            Focus::parse(values),
            Err(SetMismatch::Repeated(PropertyId::Name))
        );
    }

    #[test]
    fn an_answer_with_a_property_not_asked_does_not_parse() {
        let values = PropertyValues(vec![answer(PropertyId::Level, None)]);
        assert_eq!(
            Focus::parse(values),
            Err(SetMismatch::Unasked(PropertyId::Level))
        );
    }

    #[test]
    fn an_answer_with_a_value_of_another_type_does_not_parse() {
        let values = PropertyValues(vec![
            answer(PropertyId::Name, Some(PropertyValue::Count(3))),
            answer(PropertyId::Role, None),
            answer(PropertyId::States, None),
            answer(PropertyId::NativeWindow, None),
        ]);
        assert_eq!(
            Focus::parse(values),
            Err(SetMismatch::WrongKind {
                id: PropertyId::Name,
                found: ValueKind::Count
            })
        );
    }

    /// A value of another type is refused naming the type it had, whichever
    /// that is.
    #[test]
    fn a_wrong_value_names_its_own_type() {
        let others = [
            (PropertyValue::Flag(true), ValueKind::Flag),
            (
                PropertyValue::Rect(crate::tree::Rect {
                    left: 0,
                    top: 0,
                    width: 4,
                    height: 2,
                }),
                ValueKind::Rect,
            ),
            (PropertyValue::Window(WindowHandle(9)), ValueKind::Window),
            (PropertyValue::Process(crate::Pid(7)), ValueKind::Process),
            (PropertyValue::Number(Number(0.5)), ValueKind::Number),
        ];
        for (value, found) in others {
            let values = PropertyValues(vec![answer(PropertyId::Name, Some(value))]);
            assert_eq!(
                Focus::parse(values),
                Err(SetMismatch::WrongKind {
                    id: PropertyId::Name,
                    found
                })
            );
        }
    }

    /// Each way an answer breaks the protocol, as the log tells it, by the
    /// property's name.
    #[test]
    fn a_mismatch_names_the_property() {
        let mismatches = [
            SetMismatch::Missing(PropertyId::NativeWindow),
            SetMismatch::Repeated(PropertyId::Name),
            SetMismatch::Unasked(PropertyId::Level),
            SetMismatch::WrongKind {
                id: PropertyId::Role,
                found: ValueKind::Count,
            },
        ];
        assert_eq!(
            mismatches.map(|mismatch| mismatch.to_string()),
            [
                "no answer for window",
                "two answers for name",
                "an answer for level, not asked",
                "role answered as Count, declared Role",
            ]
        );
    }

    #[test]
    fn values_travel_as_json_and_back() {
        let values = Focus {
            name: Some("Save".to_owned()),
            role: None,
            states: None,
            window: Some(WindowHandle(9)),
        }
        .into_values();
        let json = serde_json::to_string(&values).unwrap();
        assert_eq!(
            serde_json::from_str::<PropertyValues>(&json).unwrap(),
            values
        );
    }

    #[test]
    fn a_number_equals_itself() {
        assert_eq!(Number(0.5), Number(0.5));
        assert_ne!(Number(0.5), Number(0.25));
    }

    /// A property set names each detail one of whose properties it holds,
    /// and the settings' details choose a set that keeps every property
    /// no setting switches.
    #[test]
    fn node_details_are_named_by_a_set_and_choose_one() {
        assert_eq!(
            NodeDetailSet::named_by(&[PropertyId::Name, PropertyId::SetSize, PropertyId::Cell]),
            NodeDetailSet::of(&[NodeDetail::Position, NodeDetail::Cell])
        );
        assert_eq!(
            NodeDetailSet::named_by(&[PropertyId::Name, PropertyId::Value]),
            NodeDetailSet::NONE
        );
        let base = [
            PropertyId::Name,
            PropertyId::Description,
            PropertyId::PositionInSet,
            PropertyId::SetSize,
            PropertyId::Level,
        ];
        assert_eq!(
            NodeDetailSet::of(&[NodeDetail::Level]).choose(&base),
            [PropertyId::Name, PropertyId::Level]
        );
        assert_eq!(NodeDetailSet::ALL.choose(&base), base);
        assert_eq!(
            NodeDetailSet::named_by(&NodeDetailSet::ALL.choose(&base)),
            NodeDetailSet::of(&[
                NodeDetail::Description,
                NodeDetail::Position,
                NodeDetail::Level
            ])
        );
    }
}
