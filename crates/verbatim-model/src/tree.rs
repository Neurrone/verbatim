//! Nodes of the normalized tree: backends, roles, states, and a node's place.

use serde::{Deserialize, Serialize};

/// The value of Core's verdict on the API a window is read through: UI
/// Automation or MSAA, never `IAccessible2`, which is a fact of each object,
/// not of a window (ADR 0001, "Focus"). Core branches
/// on it: a window subject is read through the API its verdict names, and a
/// walk is sent Core's standing verdicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Backend {
    /// UI Automation.
    Uia,
    /// MSAA (`IAccessible`); whether an object in such a window is
    /// `IAccessible2` is the object's own fact.
    Msaa,
}

/// Verbatim's role vocabulary, a superset both backends map into: NVDA's roles
/// (`controlTypes/role.py`) that a control can have. No reader answers those
/// from [`Role::Heading`] to [`Role::RedundantObject`] yet. A role is written
/// by its name in recordings and files, so a new one may stand anywhere.
///
/// Of NVDA's 156 roles 20 stay out (Dickson, 2026-12-25), since rule files can
/// use the name of every role here: 12 name a text's formatting, which no
/// control has, six are the headings by level, one is a table's header group,
/// and one is a second "menu".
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
    /// A heading.
    Heading,
    /// A paragraph.
    Paragraph,
    /// A quotation set apart from the text around it.
    BlockQuote,
    /// A section of a document.
    Section,
    /// An article: a part of a page that stands by itself.
    Article,
    /// A named region of a page.
    Region,
    /// A landmark of a page.
    Landmark,
    /// A figure, such as a picture with its caption.
    Figure,
    /// A caption of a table or figure.
    Caption,
    /// A note at the foot of a page.
    Footnote,
    /// A note at the end of a document.
    Endnote,
    /// A note.
    Note,
    /// A comment on a document's text.
    Comment,
    /// A suggested change to a document's text.
    Suggestion,
    /// The definition of a term.
    Definition,
    /// Text marked for its relevance (HTML `mark`).
    MarkedContent,
    /// Text inserted into a document (HTML `ins`).
    InsertedContent,
    /// Text deleted from a document (HTML `del`).
    DeletedContent,
    /// A page of a document.
    Page,
    /// The footer of a page.
    Footer,
    /// A form.
    Form,
    /// A frame.
    Frame,
    /// A frame inside another document or window.
    InternalFrame,
    /// A frame that holds text.
    TextFrame,
    /// An object embedded in a document.
    EmbeddedObject,
    /// An icon.
    Icon,
    /// An icon on a desktop inside an application.
    DesktopIcon,
    /// An image with links in it.
    ImageMap,
    /// An area an application draws in.
    Canvas,
    /// A drawn shape.
    Shape,
    /// One part of a chart.
    ChartElement,
    /// A video.
    Video,
    /// A sound recording with its controls.
    Audio,
    /// A switch that is on or off.
    Switch,
    /// A label of another control.
    Label,
    /// A box that lays out what is in it.
    Box,
    /// A panel that groups controls.
    Panel,
    /// An object that only fills space.
    Filler,
    /// A line.
    Line,
    /// A ruler, as of a word processor.
    Ruler,
    /// The part of a larger content that is shown.
    Viewport,
    /// A pane whose children lie over each other.
    LayeredPane,
    /// The pane that holds everything in a window.
    RootPane,
    /// A pane that scrolls.
    ScrollPane,
    /// A pane divided into parts that can be resized.
    SplitPane,
    /// A pane drawn over everything in a window.
    GlassPane,
    /// A pane that asks the user something.
    OptionPane,
    /// A pane that holds windows inside an application.
    DesktopPane,
    /// A pane that shows a directory.
    DirectoryPane,
    /// A window that text is typed into.
    InputWindow,
    /// An edit field in a bar, as for an address or a formula.
    EditBar,
    /// An edit field whose text has formatting.
    RichEdit,
    /// An edit field for a password.
    PasswordEdit,
    /// A field for a date.
    DateEditor,
    /// A menu item that can be checked.
    CheckMenuItem,
    /// A menu item of which one of a group is checked.
    RadioMenuItem,
    /// A menu that can be moved off its menu bar.
    TearOffMenu,
    /// A control or dialog that chooses a colour.
    ColorChooser,
    /// A control or dialog that chooses a file.
    FileChooser,
    /// A control or dialog that chooses a font.
    FontChooser,
    /// The body of a table, its rows without its headers.
    TableBody,
    /// The footer of a table.
    TableFooter,
    /// An object that repeats another.
    RedundantObject,
    /// Anything not yet mapped into the vocabulary.
    Unknown,
}

impl Role {
    /// Whether text with this role is navigable, NVDA's `_hasNavigableText`
    /// for a control with a text pattern (`nvda/source/NVDAObjects/__init__.py`
    /// 1590 to 1603). The reader asks no such control whether its text can be
    /// selected, and Core gives it the caret keys by its role.
    /// NVDA's other case, the editable state (1599), is no UI Automation
    /// object's: there NVDA gives it only to a field of a text
    /// (`nvda/source/NVDAObjects/UIA/web.py` 222).
    #[must_use]
    pub const fn has_navigable_text(self) -> bool {
        matches!(self, Self::EditableText | Self::Terminal | Self::Document)
    }

    /// Every role, in declaration order: the roles of the indication
    /// catalogue (`verbatim_config::Indication`). A role added to the enum is added
    /// here too.
    pub const ALL: [Role; 136] = [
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
        Role::Heading,
        Role::Paragraph,
        Role::BlockQuote,
        Role::Section,
        Role::Article,
        Role::Region,
        Role::Landmark,
        Role::Figure,
        Role::Caption,
        Role::Footnote,
        Role::Endnote,
        Role::Note,
        Role::Comment,
        Role::Suggestion,
        Role::Definition,
        Role::MarkedContent,
        Role::InsertedContent,
        Role::DeletedContent,
        Role::Page,
        Role::Footer,
        Role::Form,
        Role::Frame,
        Role::InternalFrame,
        Role::TextFrame,
        Role::EmbeddedObject,
        Role::Icon,
        Role::DesktopIcon,
        Role::ImageMap,
        Role::Canvas,
        Role::Shape,
        Role::ChartElement,
        Role::Video,
        Role::Audio,
        Role::Switch,
        Role::Label,
        Role::Box,
        Role::Panel,
        Role::Filler,
        Role::Line,
        Role::Ruler,
        Role::Viewport,
        Role::LayeredPane,
        Role::RootPane,
        Role::ScrollPane,
        Role::SplitPane,
        Role::GlassPane,
        Role::OptionPane,
        Role::DesktopPane,
        Role::DirectoryPane,
        Role::InputWindow,
        Role::EditBar,
        Role::RichEdit,
        Role::PasswordEdit,
        Role::DateEditor,
        Role::CheckMenuItem,
        Role::RadioMenuItem,
        Role::TearOffMenu,
        Role::ColorChooser,
        Role::FileChooser,
        Role::FontChooser,
        Role::TableBody,
        Role::TableFooter,
        Role::RedundantObject,
        Role::Unknown,
    ];
}

/// Hands to the macro `$then` each state, with its number, which never changes since a
/// [`StateSet`] holds each at its own, and its words: the text of `verbatim-i18n` that
/// says it, then, after `or`, the one that says it is absent, where its absence is ever
/// said; or `unsaid`, for one that is never said. When one is said is Core's (its
/// `features/announcement/speech.rs`), which does not compile without its place among
/// the others.
#[macro_export]
macro_rules! states {
    ($then:ident) => {
        $then! {
            /// Has keyboard focus right now.
            Focused = 0, "state-focused";
            /// Can accept keyboard focus.
            Focusable = 1, unsaid;
            /// Selected within its container.
            Selected = 2, "state-selected" or "state-not-selected";
            /// Can be selected within its container.
            Selectable = 3, unsaid;
            /// Checked (check box, menu item, toggle).
            Checked = 4, "state-checked" or "state-not-checked";
            /// In the indeterminate, half-checked state.
            Mixed = 5, "state-mixed";
            /// Disabled or unavailable.
            Disabled = 6, "state-disabled";
            /// Read-only.
            ReadOnly = 7, "state-read-only";
            /// Expanded (combo box, tree item, expander).
            Expanded = 8, "state-expanded";
            /// Collapsed.
            Collapsed = 9, "state-collapsed";
            /// Pressed (toggle button).
            Pressed = 10, "state-pressed" or "state-not-pressed";
            /// Opens a submenu or popup.
            HasPopup = 11, "state-has-popup";
            /// Scrolled or positioned out of view.
            Offscreen = 12, "state-offscreen";
            /// Busy loading or updating.
            Busy = 13, "state-busy";
            /// Its contents are hidden, as a password field's are.
            Protected = 14, "state-protected";
            /// Must be filled in before a form is submitted.
            Required = 15, "state-required";
            /// Its contents are not valid.
            InvalidEntry = 16, "state-invalid-entry";
            /// Can be checked, though its role does not say so (a list item or
            /// menu item with a check box).
            Checkable = 17, unsaid;
            /// Edits more than one line: a standard edit control made multi-line,
            /// spoken "multi line" as NVDA speaks it.
            Multiline = 18, "state-multi-line";
            /// A link that has been visited (MSAA `STATE_SYSTEM_TRAVERSED`).
            Visited = 19, "state-visited";
            /// Linked to other objects (MSAA `STATE_SYSTEM_LINKED`).
            Linked = 20, "state-linked";
            /// Not visible: MSAA `STATE_SYSTEM_INVISIBLE` on an object read
            /// through MSAA, and the plain window of a ghost destroyed while it
            /// was the focus; a window that exists, read from Windows' own state,
            /// never carries it. Spoken only for a query (Insert+Tab, report
            /// navigator object); an invisible ancestor is not presented as an
            /// entered container, as in NVDA (`nvda/source/NVDAObjects/__init__.py`
            /// 910 to 913, `_get_presentationType`, and 1164 to 1170,
            /// `_get_isPresentableFocusAncestor`). UI Automation's `IsOffscreen` is [`State::Offscreen`],
            /// not this.
            Invisible = 21, "state-invisible";
            /// A toggle button in its indeterminate state, spoken "half pressed"
            /// as NVDA speaks it.
            HalfPressed = 22, "state-half-pressed";
            // TODO(port): its words, with NVDA's `reportMultiSelect`, which is off by default
            // (`controlTypes/processAndLabelStates.py` 39 to 47).
            /// More than one of its items can be selected at once.
            MultiSelectable = 23, unsaid;
            // TODO(port): NVDA's "has comment", with the feature that needs it. Read already, so
            // that recordings hold it; so is the next.
            /// Has a comment attached.
            HasComment = 24, unsaid;
            // TODO(port): NVDA's "dragging".
            /// Is being dragged.
            Dragging = 25, unsaid;
            /// Its text can be edited, by `IAccessible2`'s word.
            Editable = 26, "state-editable";
            /// Takes all input until it is closed.
            Modal = 27, unsaid;
            /// Offers completions of what is typed.
            Autocomplete = 28, "state-autocomplete";
            /// Minimised.
            Iconified = 29, "state-iconified";
            /// Pinned in its place, as a browser's tab.
            Pinned = 30, "state-pinned";
            /// No longer stands for anything on the screen, by `IAccessible2`'s word
            /// or because its states could not be asked.
            Defunct = 31, unsaid;
            /// On, of a switch.
            On = 32, "state-on" or "state-not-on";
        }
    };
}

/// Makes [`State`] of `states!`' list.
macro_rules! state_names {
    ($($(#[$doc:meta])* $state:ident = $number:literal, $is:tt $(or $is_not:literal)?;)+) => {
        /// One state a node can carry, a row of [`states!`](crate::states); combined in
        /// a [`StateSet`].
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[repr(u8)]
        pub enum State {
            $($(#[$doc])* $state = $number,)+
        }

        impl State {
            /// Every state, in declaration order; the basis for [`StateSet::iter`].
            pub const ALL: [Self; [$(Self::$state,)+].len()] = [$(Self::$state,)+];

            /// Whether it has words, and whether its absence has.
            const fn words(self) -> (bool, bool) {
                match self {
                    $(Self::$state => words!($is $(or $is_not)?),)+
                }
            }
        }
    };
}

/// Whether a row has words for its state, and for its absence.
macro_rules! words {
    (unsaid) => {
        (false, false)
    };
    ($is:literal) => {
        (true, false)
    };
    ($is:literal or $is_not:literal) => {
        (true, true)
    };
}

states!(state_names);

impl State {
    /// Whether it has words, and so is ever said.
    #[must_use]
    pub const fn has_words(self) -> bool {
        self.words().0
    }

    /// Whether its absence has words, and so is ever said.
    #[must_use]
    pub const fn absence_has_words(self) -> bool {
        self.words().1
    }

    /// The state's bit in a [`StateSet`]: its number where it is declared.
    #[expect(
        clippy::as_conversions,
        reason = "a variant's number has no other conversion"
    )]
    const fn bit(self) -> u64 {
        1 << self as u64
    }
}

// Every state has its bit in a [`StateSet`].
const _: () = assert!(State::ALL.len() <= 64);

/// A set of [`State`]s, stored as a bitmask: 64 bits, room for NVDA's 53 states
/// (`controlTypes/state.py`). It is written as a number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StateSet(u64);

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

    /// These states of a UI Automation element, read as of one of no known
    /// role, as those of one of `role`: a toggle's are pressed ones on a button
    /// and checked ones elsewhere, only a check box is not said to be
    /// checkable, and a radio button is chosen by being checked
    /// (`NVDAObjects/UIA/__init__.py` 2003 to 2022 and 2064 to 2086). A button
    /// that has a toggle state is a toggle button (1904 to 1910).
    #[must_use]
    pub fn of_role(mut self, role: Role) -> Self {
        let mut turn = |from, to: Option<State>| {
            if self.contains(from) {
                self.remove(from);
                if let Some(to) = to {
                    self.insert(to);
                }
            }
        };
        if matches!(role, Role::ToggleButton | Role::Button) {
            turn(State::Checkable, None);
            turn(State::Checked, Some(State::Pressed));
            turn(State::Mixed, Some(State::HalfPressed));
        } else if role == Role::CheckBox {
            turn(State::Checkable, None);
        } else if role == Role::RadioButton {
            turn(State::Selectable, Some(State::Checkable));
            turn(State::Selected, Some(State::Checked));
        }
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
/// Carried on utterances (inside [`UtteranceSource`](crate::UtteranceSource))
/// so presentation themes can position audio by where a
/// control sits on screen (decision D12; the positional sound phase uses it),
/// and in a read's answer as the value of the property
/// [`Rect`](crate::property::PropertyId::Rect).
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

impl Rect {
    /// The point at its centre, rounded towards its top left.
    #[must_use]
    pub const fn centre(&self) -> (i32, i32) {
        (
            self.left.saturating_add(self.width / 2),
            self.top.saturating_add(self.height / 2),
        )
    }
}

/// Where a node is in a grid, when it is a grid's cell
/// (`docs/parity/focus-announcement.md`, "Table cell coordinates").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellPosition {
    /// The one-based row.
    pub row: u32,
    /// The one-based column.
    pub column: u32,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The states' numbers, each at its declaration, are the first ones, in
    /// the order the states are listed.
    #[test]
    fn each_states_number_is_its_place_in_the_list() {
        let bits: Vec<u64> = State::ALL.iter().map(|state| state.bit()).collect();
        let places: Vec<u64> = (0..State::ALL.len()).map(|place| 1 << place).collect();
        assert_eq!(bits, places);
    }

    /// A set is a number in a recording: one written before the set was
    /// widened reads as it did, and each of the 64 bits is kept.
    #[test]
    fn a_set_is_read_back_from_the_number_it_is_written_as() {
        let focused_and_checked: StateSet = serde_json::from_str("17").expect("a number is a set");
        assert_eq!(
            focused_and_checked,
            StateSet::new().with(State::Focused).with(State::Checked)
        );
        for bit in [0, 31, 32, 63] {
            let set = StateSet(1 << bit);
            let written = serde_json::to_string(&set).expect("a set is written");
            assert_eq!(written, (1_u64 << bit).to_string());
            let read: StateSet = serde_json::from_str(&written).expect("a number is a set");
            assert_eq!(read, set, "bit {bit}");
        }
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
    fn state_set_iterates_in_declaration_order() {
        let states: StateSet = [State::Checked, State::Focused].into_iter().collect();
        let listed: Vec<State> = states.iter().collect();
        assert_eq!(listed, vec![State::Focused, State::Checked]);
    }
}
