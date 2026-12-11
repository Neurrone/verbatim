//! Nodes of the normalized tree: backends, roles, states, and snapshots.

use serde::{Deserialize, Serialize};

/// The value of Core's verdict on the API a window is read through: UI
/// Automation or MSAA, never `IAccessible2`, which is a fact of each object,
/// not of a window (ADR 0001, `books/dev/src/reference/adr/0001-focus.md`;
/// `books/dev/src/explanation/architecture.md`, decision D1). Core branches
/// on it: a window subject is read through the API its verdict names, and a
/// walk is sent Core's standing verdicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Backend {
    /// UI Automation.
    Uia,
    /// MSAA (`IAccessible`); whether an object in such a window is
    /// `IAccessible2` is the object's own fact.
    Msaa,
}

/// Verbatim's role vocabulary, a superset both backends map into.
///
/// M1 carries the roles that appear in Verbatim's own menu and settings
/// dialog plus common shell roles; the set grows with later milestones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Role {
    /// A top-level window.
    Window,
    /// A dialog window.
    Dialog,
    /// A generic pane or container.
    Pane,
    /// A settings-category page inside a dialog.
    PropertyPage,
    /// A grouping of related controls, such as a labeled box.
    Group,
    /// A menu bar.
    MenuBar,
    /// A popup menu.
    Menu,
    /// One item inside a menu.
    MenuItem,
    /// A push button.
    Button,
    /// A button with a pressed state (UIA `ToggleButton`, ARIA
    /// `aria-pressed`).
    ToggleButton,
    /// A check box.
    CheckBox,
    /// A radio button.
    RadioButton,
    /// A combo box or dropdown choice.
    ComboBox,
    /// A list container.
    List,
    /// One item inside a list.
    ListItem,
    /// A slider or trackbar.
    Slider,
    /// A spin button.
    SpinButton,
    /// A tab control.
    TabControl,
    /// One tab inside a tab control.
    Tab,
    /// Static, non-editable text.
    StaticText,
    /// Editable text, single or multi line.
    EditableText,
    /// A hyperlink.
    Link,
    /// A tool bar.
    ToolBar,
    /// A status bar.
    StatusBar,
    /// A tree view control.
    Tree,
    /// One item inside a tree view.
    TreeItem,
    /// A button with a main action and a menu of others (UIA
    /// `SplitButton`, MSAA `ROLE_SYSTEM_SPLITBUTTON`).
    SplitButton,
    /// A button that drops down a list (MSAA `ROLE_SYSTEM_BUTTONDROPDOWN`).
    DropDownButton,
    /// A button that opens a menu (MSAA `ROLE_SYSTEM_BUTTONMENU`).
    MenuButton,
    /// An image.
    Graphic,
    /// A progress bar.
    ProgressBar,
    /// A scroll bar.
    ScrollBar,
    /// A table.
    Table,
    /// One row of a table.
    Row,
    /// One cell of a table.
    Cell,
    /// A table's column header.
    ColumnHeader,
    /// A table's row header.
    RowHeader,
    /// A header, such as the column headings of a list view (UIA `Header`).
    Header,
    /// One item of a header (UIA `HeaderItem`).
    HeaderItem,
    /// A grid of data items (UIA `DataGrid`).
    DataGrid,
    /// One item of a data grid (UIA `DataItem`).
    DataItem,
    /// A calendar.
    Calendar,
    /// A tool tip.
    ToolTip,
    /// A window's title bar.
    TitleBar,
    /// A separator between items.
    Separator,
    /// A document.
    Document,
    /// An application.
    Application,
    /// An alert.
    Alert,
    /// A field that records a key combination.
    HotkeyField,
    /// The movable part of a slider or scroll bar (UIA `Thumb`).
    Thumb,
    /// A terminal: Windows Terminal's text control, the console host, or a
    /// terminal embedded in another application (NVDA's terminal role).
    /// Its text is a grid of cells: the review cursor keeps its column in
    /// cells, and typed characters wait for the terminal to show them
    /// (`docs/parity/review.md`, "Review cursor columns";
    /// `docs/parity/terminals.md`, "Typing").
    Terminal,
    /// A field for an IP address (MSAA `ROLE_SYSTEM_IPADDRESS`).
    IpAddress,
    /// An animation (MSAA `ROLE_SYSTEM_ANIMATION`).
    Animation,
    /// A clock (MSAA `ROLE_SYSTEM_CLOCK`).
    Clock,
    /// A drop-down list (MSAA `ROLE_SYSTEM_DROPLIST`).
    DropList,
    /// A dial or knob (MSAA `ROLE_SYSTEM_DIAL`).
    Dial,
    /// A grip for resizing or moving (MSAA `ROLE_SYSTEM_GRIP`).
    Grip,
    /// An indicator, such as a pointer to the current item (MSAA
    /// `ROLE_SYSTEM_INDICATOR`).
    Indicator,
    /// A window border (MSAA `ROLE_SYSTEM_BORDER`).
    Border,
    /// Blank space between other objects (MSAA `ROLE_SYSTEM_WHITESPACE`).
    Whitespace,
    /// A mathematical equation (MSAA `ROLE_SYSTEM_EQUATION`).
    Math,
    /// A chart (MSAA `ROLE_SYSTEM_CHART`).
    Chart,
    /// A diagram (MSAA `ROLE_SYSTEM_DIAGRAM`).
    Diagram,
    /// A column of a table (MSAA `ROLE_SYSTEM_COLUMN`).
    Column,
    /// A character, such as a cartoon assistant (MSAA
    /// `ROLE_SYSTEM_CHARACTER`).
    Character,
    /// A sound (MSAA `ROLE_SYSTEM_SOUND`).
    Sound,
    /// A button that expands or collapses a tree item (MSAA
    /// `ROLE_SYSTEM_OUTLINEBUTTON`).
    TreeViewButton,
    /// A drop-down button that opens a grid (MSAA
    /// `ROLE_SYSTEM_BUTTONDROPDOWNGRID`).
    DropDownButtonGrid,
    /// A help balloon, a tooltip that explains something (MSAA
    /// `ROLE_SYSTEM_HELPBALLOON`).
    HelpBalloon,
    /// The system caret, the text insertion point, as an object (MSAA
    /// `ROLE_SYSTEM_CARET`).
    Caret,
    /// The mouse pointer, as an object (MSAA `ROLE_SYSTEM_CURSOR`).
    Cursor,
    /// A progress bar that shows activity but not how far it has got, as
    /// NVDA calls a half-checked progress bar.
    BusyIndicator,
    /// Anything not yet mapped into the vocabulary.
    Unknown,
}

impl Role {
    /// Every role, in declaration order: the roles of the indication
    /// catalogue (`crate::Indication`). A role added to the enum is added
    /// here too.
    pub const ALL: [Role; 73] = [
        Role::Window,
        Role::Dialog,
        Role::Pane,
        Role::PropertyPage,
        Role::Group,
        Role::MenuBar,
        Role::Menu,
        Role::MenuItem,
        Role::Button,
        Role::ToggleButton,
        Role::CheckBox,
        Role::RadioButton,
        Role::ComboBox,
        Role::List,
        Role::ListItem,
        Role::Slider,
        Role::SpinButton,
        Role::TabControl,
        Role::Tab,
        Role::StaticText,
        Role::EditableText,
        Role::Link,
        Role::ToolBar,
        Role::StatusBar,
        Role::Tree,
        Role::TreeItem,
        Role::SplitButton,
        Role::DropDownButton,
        Role::MenuButton,
        Role::Graphic,
        Role::ProgressBar,
        Role::ScrollBar,
        Role::Table,
        Role::Row,
        Role::Cell,
        Role::ColumnHeader,
        Role::RowHeader,
        Role::Header,
        Role::HeaderItem,
        Role::DataGrid,
        Role::DataItem,
        Role::Calendar,
        Role::ToolTip,
        Role::TitleBar,
        Role::Separator,
        Role::Document,
        Role::Application,
        Role::Alert,
        Role::HotkeyField,
        Role::Thumb,
        Role::Terminal,
        Role::IpAddress,
        Role::Animation,
        Role::Clock,
        Role::DropList,
        Role::Dial,
        Role::Grip,
        Role::Indicator,
        Role::Border,
        Role::Whitespace,
        Role::Math,
        Role::Chart,
        Role::Diagram,
        Role::Column,
        Role::Character,
        Role::Sound,
        Role::TreeViewButton,
        Role::DropDownButtonGrid,
        Role::HelpBalloon,
        Role::Caret,
        Role::Cursor,
        Role::BusyIndicator,
        Role::Unknown,
    ];
}

/// One state a node can carry; combined in a [`StateSet`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum State {
    /// Has keyboard focus right now.
    Focused,
    /// Can accept keyboard focus.
    Focusable,
    /// Selected within its container.
    Selected,
    /// Can be selected within its container.
    Selectable,
    /// Checked (check box, menu item, toggle).
    Checked,
    /// In the indeterminate, half-checked state.
    Mixed,
    /// Disabled or unavailable.
    Disabled,
    /// Read-only.
    ReadOnly,
    /// Expanded (combo box, tree item, expander).
    Expanded,
    /// Collapsed.
    Collapsed,
    /// Pressed (toggle button).
    Pressed,
    /// Opens a submenu or popup.
    HasPopup,
    /// Scrolled or positioned out of view.
    Offscreen,
    /// Busy loading or updating.
    Busy,
    /// Its contents are hidden, as a password field's are.
    Protected,
    /// Must be filled in before a form is submitted.
    Required,
    /// Its contents are not valid.
    InvalidEntry,
    /// Can be checked, though its role does not say so (a list item or
    /// menu item with a check box).
    Checkable,
    /// Edits more than one line: a standard edit control made multi-line,
    /// spoken "multi line" as NVDA speaks it.
    Multiline,
    /// A link that has been visited (MSAA `STATE_SYSTEM_TRAVERSED`).
    Visited,
    /// Linked to other objects (MSAA `STATE_SYSTEM_LINKED`).
    Linked,
    /// Not visible: MSAA `STATE_SYSTEM_INVISIBLE` on an object read
    /// through MSAA, and the plain window of a ghost destroyed while it
    /// was the focus; a window that exists, read from Windows' own state,
    /// never carries it. Spoken only for a query (Insert+Tab, report
    /// navigator object); an invisible ancestor is not presented as an
    /// entered container (`docs/nvda/events.md`, "What a focus event actually does (doPreGainFocus)"). UI Automation's `IsOffscreen` is [`State::Offscreen`],
    /// not this.
    Invisible,
    /// A toggle button in its indeterminate state, spoken "half pressed"
    /// as NVDA speaks it.
    HalfPressed,
}

impl State {
    /// Every state, in declaration order; the basis for [`StateSet::iter`].
    pub const ALL: [State; 23] = [
        State::Focused,
        State::Focusable,
        State::Selected,
        State::Selectable,
        State::Checked,
        State::Mixed,
        State::Disabled,
        State::ReadOnly,
        State::Expanded,
        State::Collapsed,
        State::Pressed,
        State::HasPopup,
        State::Offscreen,
        State::Busy,
        State::Protected,
        State::Required,
        State::InvalidEntry,
        State::Checkable,
        State::Multiline,
        State::Visited,
        State::Linked,
        State::Invisible,
        State::HalfPressed,
    ];

    /// The state's position in declaration order, which is its bit in a
    /// [`StateSet`]'s serialized mask; spelled out, since a discriminant
    /// has no `From` conversion.
    const fn index(self) -> u32 {
        match self {
            Self::Focused => 0,
            Self::Focusable => 1,
            Self::Selected => 2,
            Self::Selectable => 3,
            Self::Checked => 4,
            Self::Mixed => 5,
            Self::Disabled => 6,
            Self::ReadOnly => 7,
            Self::Expanded => 8,
            Self::Collapsed => 9,
            Self::Pressed => 10,
            Self::HasPopup => 11,
            Self::Offscreen => 12,
            Self::Busy => 13,
            Self::Protected => 14,
            Self::Required => 15,
            Self::InvalidEntry => 16,
            Self::Checkable => 17,
            Self::Multiline => 18,
            Self::Visited => 19,
            Self::Linked => 20,
            Self::Invisible => 21,
            Self::HalfPressed => 22,
        }
    }

    const fn bit(self) -> u32 {
        1 << self.index()
    }
}

/// A set of [`State`]s, stored as a bitmask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StateSet(u32);

impl StateSet {
    /// The empty set.
    #[must_use]
    pub const fn new() -> Self {
        Self(0)
    }

    /// Returns whether `state` is in the set.
    #[must_use]
    pub const fn contains(self, state: State) -> bool {
        self.0 & state.bit() != 0
    }

    /// Adds `state` to the set.
    pub const fn insert(&mut self, state: State) {
        self.0 |= state.bit();
    }

    /// Removes `state` from the set.
    pub const fn remove(&mut self, state: State) {
        self.0 &= !state.bit();
    }

    /// Returns a copy of the set with `state` added.
    #[must_use]
    pub const fn with(mut self, state: State) -> Self {
        self.insert(state);
        self
    }

    /// Returns whether the set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The states in the set, in [`State::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = State> {
        State::ALL.into_iter().filter(move |s| self.contains(*s))
    }
}

impl FromIterator<State> for StateSet {
    fn from_iter<I: IntoIterator<Item = State>>(iter: I) -> Self {
        let mut set = Self::new();
        for state in iter {
            set.insert(state);
        }
        set
    }
}

/// A node's bounding rectangle in screen coordinates, as Windows reports
/// them: origin at the top-left of the primary monitor, y growing downward.
///
/// Carried on snapshots (inside [`NodeDetails`]) and on utterances (inside
/// `UtteranceSource`) so presentation themes can position audio by where a
/// control sits on screen (decision D12; milestone M11 consumes it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    /// Screen x of the left edge, in pixels.
    pub left: i32,
    /// Screen y of the top edge, in pixels.
    pub top: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

/// A table's identity: a hash of its UI Automation runtime id, computed
/// once by the process that reads the cell, because Core needs only equality
/// and a retained node would have to be held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableId(pub u64);

/// Where a node is in a grid, when it is a grid's cell
/// (`docs/parity/focus-announcement.md`, "Table cell coordinates").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellPosition {
    /// The one-based row.
    pub row: u32,
    /// The one-based column.
    pub column: u32,
    /// The table it is in, `None` when none was read: an item selected
    /// anywhere, heard by the focus listener, or a table that could not be
    /// read. Left out of the message when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableId>,
}

impl NodeDetails {
    /// Records the table of the cell the node is. A table is read only of
    /// a node with a cell, so a node without one takes none.
    pub fn set_table(&mut self, table: Option<TableId>) {
        if let Some(cell) = &mut self.cell {
            cell.table = table;
        }
    }
}

/// How many rows and columns a table reports, at least one above zero; a
/// count the table does not report is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableCounts {
    /// How many rows, 0 when not reported.
    pub rows: u32,
    /// How many columns, 0 when not reported.
    pub columns: u32,
}

/// The optional per-node properties beyond name, role, value, and states —
/// grouped so [`NodeSnapshot`] literals name one field and so later
/// milestones grow this struct instead of the snapshot itself.
///
/// Everything here defaults to "not reported": backends fill in what they
/// can (UIA from cached properties, MSAA from its per-property calls), and
/// absence never suppresses an announcement — the reducer simply says less.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a fact of its own that one reader sets, left out of the message when false"
)]
pub struct NodeDetails {
    /// Accessible description, when it adds information beyond the name
    /// (UIA `FullDescription`/`HelpText`, MSAA `accDescription`).
    pub description: Option<String>,
    /// The keyboard shortcut the node advertises (UIA access and
    /// accelerator keys, MSAA `accKeyboardShortcut`).
    pub keyboard_shortcut: Option<String>,
    /// One-based position within the containing set, when the backend
    /// reports it (UIA `PositionInSet`; IA2 `groupPosition` later).
    pub position_in_set: Option<u32>,
    /// Size of the containing set, reported alongside
    /// [`position_in_set`](Self::position_in_set).
    pub set_size: Option<u32>,
    /// One-based nesting level (tree items, headings), when reported.
    pub level: Option<u32>,
    /// Bounding rectangle in screen coordinates, when reported.
    pub rect: Option<Rect>,
    /// Whether the node is the client area of a top-level window that has
    /// a system menu (MSAA: the client object of a window with the
    /// `WS_SYSMENU` style). Such a client reads as a pane, yet it stands
    /// for its window: entered as a focus ancestor, it is presented, by its
    /// title, as the window is (`docs/parity/focus-context.md`, "Top-level windows in
    /// the ancestry").
    pub top_level_client: bool,
    /// The node's own UI Automation class name (`ClassName`), carried only
    /// on the snapshot of a UI Automation focus, a menu opening's or the
    /// outpost's own read of the focus, whose rules for an application's
    /// elements Core matches it with (decision D6), and on each UI
    /// Automation ancestor of a focus, by which Core presents a slider that
    /// focuses its thumb; `None` on every other snapshot, and left out of
    /// the message, so that they carry no string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    /// Where the node is in a grid, when it is a grid's cell (UIA's
    /// `GridItem` pattern), read only for a node read alone, never among
    /// many, and only when the theme reports cell coordinates
    /// (`docs/parity/focus-announcement.md`, "Table cell coordinates"). Left
    /// out of the message when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<CellPosition>,
    /// The row and column counts of a table, read only for Report Current
    /// Object's live read, and from the node's own Grid
    /// pattern (`docs/parity/focus-announcement.md`, "Table cell
    /// coordinates"). Left out of the message when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_counts: Option<TableCounts>,
    /// The UI Automation `AutomationId` of the node's raw-view parent,
    /// carried only on the snapshot of a UI Automation focus, as
    /// [`class_name`](Self::class_name) is, for Core's rules for an
    /// application's elements (decision D6); `None` on every other snapshot,
    /// and when the parent has none or was not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_automation_id: Option<String>,
    /// The window the node is, when it is one: a window read from the
    /// system's own window data, a UI Automation element that is its
    /// window's own, or an MSAA window or client object. `None` on every
    /// other node; never the nearest window of a node inside one. Core
    /// takes two nodes with the same window as one container, whichever
    /// outposts read them (`docs/nvda/events.md`, "What a focus event actually does (doPreGainFocus)"). Left out of the message when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<crate::WindowHandle>,
    /// Whether the node is a window above the process boundary described
    /// from Windows' own state, with no call into the application that
    /// serves it (`books/dev/src/explanation/design/listener-without-connections.md`,
    /// section 4.3): a stand-in for whatever object that application's own
    /// API gives the window, so it is the same object as any node of its
    /// window ([`WindowIdentity::is_same_window`]). Set only by the
    /// outpost's description of such a window; `false` on every other node,
    /// a plain window below the boundary included. Left out of the message
    /// when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub above_boundary: bool,
    /// Whether the node is the desktop window, which Core names itself, as
    /// NVDA's `Desktop` object is named by NVDA and not by its window text.
    /// Set only where a dead
    /// element's Parent reaches the desktop; left out of the message when
    /// `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desktop_window: bool,
    /// Whether UI Automation does not count the node both a control and a
    /// content element, which makes NVDA take a UI Automation object for
    /// layout whatever its role (`presentationType`,
    /// `NVDAObjects/UIA/__init__.py` 2121 to 2128), so Core does not
    /// present it as focus context. Set only on a UI Automation ancestor
    /// of a focus, which the reader reports whatever it is; `false` on
    /// every other node. Left out of the message when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uia_layout: bool,
    /// Whether the node has a description that is not blank, whatever the
    /// theme reports, which NVDA's layout judgment reads whatever its
    /// setting (`presentationType`, `NVDAObjects/__init__.py` 947 to 948),
    /// so Core presents an unnamed grouping, window or property page that
    /// has one as focus context with descriptions off. Set only on a UI
    /// Automation ancestor of a focus; `false` on every other node. Left
    /// out of the message when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub described: bool,
}

/// Everything the reducer needs to announce one node, captured in one place.
///
/// Snapshots are produced by outposts (from cached backend properties, never
/// by blocking calls on event threads) and consumed by the reducer, which
/// composes announcements from name, role, value, and states.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeSnapshot {
    /// Outpost-stable identity of the node.
    pub id: NodeId,
    /// The API of the window this snapshot was read through, by Core's
    /// verdict, which Core's rules for an application's elements match, as
    /// NVDA's app modules match an object's API class (decision D1).
    pub backend: Backend,
    /// Normalized role.
    pub role: Role,
    /// Accessible name, if the node has one.
    pub name: Option<String>,
    /// Current value — slider position, combo selection, text content.
    pub value: Option<String>,
    /// Current states.
    pub states: StateSet,
    /// The optional properties beyond the core four.
    pub details: NodeDetails,
}

impl NodeSnapshot {
    /// Stamps `outpost` on this snapshot's id (see [`NodeId::with_outpost`]).
    pub fn assign_outpost(&mut self, outpost: OutpostId) {
        self.id = self.id.with_outpost(outpost);
    }
}

/// The window an object is, as identity compares it
/// ([`WindowIdentity::is_same_window`]): its handle, the backend of the
/// object, and whether the object is a stand-in described from Windows'
/// state above the process boundary ([`NodeDetails::above_boundary`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowIdentity {
    /// The window.
    pub handle: crate::WindowHandle,
    /// The backend of the object that is the window.
    pub backend: Backend,
    /// Whether the object is a stand-in above the process boundary. Left
    /// out of the message when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stand_in: bool,
}

impl WindowIdentity {
    /// The window `node` is, when it is one ([`NodeDetails::window`]).
    #[must_use]
    pub fn of(node: &NodeSnapshot) -> Option<Self> {
        node.details.window.map(|handle| Self {
            handle,
            backend: node.backend,
            stand_in: node.details.above_boundary,
        })
    }

    /// Whether `self` and `other` are the same window's object: the same
    /// handle and the same backend, as NVDA never equals two objects of
    /// different types (`NVDAObject.__eq__`), or the same handle where
    /// either is a stand-in, which is whatever object its own application's
    /// API gives the window.
    #[must_use]
    pub fn is_same_window(&self, other: &Self) -> bool {
        self.handle == other.handle
            && (self.backend == other.backend || self.stand_in || other.stand_in)
    }
}

/// What identifies an object across reports, as Core and the speech
/// manager compare objects (`docs/nvda/events.md`, "What a focus event actually does (doPreGainFocus)"): its node, and the window it is when it is
/// one ([`WindowIdentity`]). Two reports name the same object exactly when
/// they have the same node, or are the same window's object
/// ([`WindowIdentity::is_same_window`]), whichever outposts read them
/// ([`is_same_object`](Self::is_same_object)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObjectKey {
    /// The node.
    pub id: NodeId,
    /// The window the node is, when it is one. Left out of the message when
    /// `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowIdentity>,
}

impl ObjectKey {
    /// The key of `node`.
    #[must_use]
    pub fn of(node: &NodeSnapshot) -> Self {
        Self {
            id: node.id,
            window: WindowIdentity::of(node),
        }
    }

    /// The key of a node that is no window, or whose window is not known.
    #[must_use]
    pub fn of_id(id: NodeId) -> Self {
        Self { id, window: None }
    }

    /// Whether `self` and `other` are the same object: the same node, or
    /// both windows and the same window's object
    /// ([`WindowIdentity::is_same_window`]). The one rule, so that every
    /// place that compares objects compares them alike.
    #[must_use]
    pub fn is_same_object(&self, other: &Self) -> bool {
        self.id == other.id
            || matches!((self.window, other.window), (Some(one), Some(other)) if one.is_same_window(&other))
    }
}

/// One node of a walked accessibility tree: a snapshot plus its children in
/// tree order.
///
/// Carried unchanged by both the outpost protocol (the outpost's answer to
/// `DumpTree`) and the control protocol (`verbatim-inspect dump-tree`), so a
/// tree dump travels from the outpost through Core to the CLI without
/// translation — this is the shared vocabulary crate, so the shape is
/// defined once here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeNode {
    /// This node's snapshot.
    pub snapshot: NodeSnapshot,
    /// Children, in tree order.
    pub children: Vec<TreeNode>,
}

impl TreeNode {
    /// Stamps `outpost` on every node id in this tree.
    pub fn assign_outpost(&mut self, outpost: OutpostId) {
        self.snapshot.assign_outpost(outpost);
        for child in &mut self.children {
            child.assign_outpost(outpost);
        }
    }
}

use crate::{NodeId, OutpostId};

#[cfg(test)]
mod tests {
    use super::*;

    /// A state's bit in the serialized mask is its declaration order, so a
    /// reordered or inserted variant cannot change the wire mask unseen.
    #[test]
    fn each_states_index_is_its_declaration_order() {
        let indexes: Vec<(State, u32)> = State::ALL
            .iter()
            .map(|&state| (state, state.index()))
            .collect();
        let declared: Vec<(State, u32)> = State::ALL
            .iter()
            .map(|&state| (state, u32::from(state as u8)))
            .collect();
        assert_eq!(indexes, declared);
        let positions: Vec<u32> = (0..23).collect();
        assert_eq!(
            indexes
                .iter()
                .map(|&(_, index)| index)
                .collect::<Vec<u32>>(),
            positions
        );
    }

    #[test]
    fn state_set_insert_contains_remove() {
        let mut states = StateSet::new();
        assert!(states.is_empty());
        states.insert(State::Focused);
        states.insert(State::Checked);
        assert!(states.contains(State::Focused));
        assert!(states.contains(State::Checked));
        assert!(!states.contains(State::Disabled));
        states.remove(State::Focused);
        assert!(!states.contains(State::Focused));
    }

    #[test]
    fn tree_node_round_trips_through_json() {
        let leaf = TreeNode {
            snapshot: NodeSnapshot {
                id: NodeId::new(2),
                backend: Backend::Uia,
                role: Role::Button,
                name: Some("OK".into()),
                value: None,
                states: StateSet::new(),
                details: NodeDetails::default(),
            },
            children: Vec::new(),
        };
        let root = TreeNode {
            snapshot: NodeSnapshot {
                id: NodeId::new(1),
                backend: Backend::Uia,
                role: Role::Dialog,
                name: Some("Settings".into()),
                value: None,
                states: StateSet::new(),
                details: NodeDetails::default(),
            },
            children: vec![leaf],
        };
        let json = serde_json::to_string(&root).expect("serializes");
        let back: TreeNode = serde_json::from_str(&json).expect("deserializes");
        assert_eq!(back, root);
        assert_eq!(back.children.len(), 1);
    }

    #[test]
    fn state_set_iterates_in_declaration_order() {
        let states: StateSet = [State::Checked, State::Focused].into_iter().collect();
        let listed: Vec<State> = states.iter().collect();
        assert_eq!(listed, vec![State::Focused, State::Checked]);
    }

    #[test]
    fn state_bits_are_distinct() {
        for (index, state) in State::ALL.into_iter().enumerate() {
            for other in State::ALL.into_iter().skip(index + 1) {
                assert_ne!(
                    StateSet::new().with(state),
                    StateSet::new().with(other),
                    "{state:?} and {other:?} share a bit"
                );
            }
        }
    }
}
