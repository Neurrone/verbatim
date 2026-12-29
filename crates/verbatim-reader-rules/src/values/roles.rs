//! NVDA's tables of roles and states, by UI Automation's control types and by
//! MSAA's and `IAccessible2`'s numbers.

use verbatim_model::{Role, State, StateSet};
use verbatim_windows_calls::api::msaa::numbers::{role, state};
use verbatim_windows_calls::api::uia::numbers::control_type;

/// NVDA's `UIAControlTypesToNVDARoles`. A control type with no role in that table, a
/// custom control's among them, is an unknown one there.
pub(crate) fn role_of_type(control_type: i32) -> Role {
    match control_type {
        control_type::BUTTON => Role::Button,
        control_type::CALENDAR => Role::Calendar,
        control_type::CHECK_BOX => Role::CheckBox,
        control_type::COMBO_BOX => Role::ComboBox,
        control_type::EDIT => Role::EditableText,
        control_type::HYPERLINK => Role::Link,
        control_type::IMAGE => Role::Graphic,
        control_type::LIST_ITEM => Role::ListItem,
        control_type::LIST => Role::List,
        control_type::MENU => Role::Menu,
        control_type::MENU_BAR => Role::MenuBar,
        control_type::MENU_ITEM => Role::MenuItem,
        control_type::PROGRESS_BAR => Role::ProgressBar,
        control_type::RADIO_BUTTON => Role::RadioButton,
        control_type::SCROLL_BAR => Role::ScrollBar,
        control_type::SLIDER => Role::Slider,
        control_type::SPINNER => Role::SpinButton,
        control_type::STATUS_BAR => Role::StatusBar,
        control_type::TAB => Role::TabControl,
        control_type::TAB_ITEM => Role::Tab,
        control_type::TEXT => Role::StaticText,
        control_type::TOOL_BAR => Role::ToolBar,
        control_type::TOOL_TIP => Role::ToolTip,
        control_type::TREE => Role::Tree,
        control_type::TREE_ITEM => Role::TreeItem,
        control_type::GROUP => Role::Group,
        control_type::THUMB => Role::Thumb,
        control_type::DATA_GRID => Role::DataGrid,
        control_type::DATA_ITEM => Role::DataItem,
        control_type::DOCUMENT => Role::Document,
        control_type::SPLIT_BUTTON => Role::SplitButton,
        control_type::WINDOW => Role::Window,
        control_type::PANE => Role::Pane,
        control_type::HEADER => Role::Header,
        control_type::HEADER_ITEM => Role::HeaderItem,
        control_type::TABLE => Role::Table,
        control_type::TITLE_BAR => Role::TitleBar,
        control_type::SEPARATOR => Role::Separator,
        _ => Role::Unknown,
    }
}

/// `transformRoleStates`: a half-checked progress bar shows activity.
pub(crate) fn transform_role_states(role: Role, mut states: StateSet) -> (Role, StateSet) {
    if role == Role::ProgressBar && states.contains(State::Mixed) {
        states.remove(State::Mixed);
        return (Role::BusyIndicator, states);
    }
    (role, states)
}

/// NVDA's `IAccessibleRolesToNVDARoles` for a number of `IAccessible2`'s
/// `role`, which is an MSAA role or one of its own, from `IA2_ROLE_CANVAS`
/// up. NVDA has none for `IA2_ROLE_COMPLEMENTARY_CONTENT` and
/// `IA2_ROLE_LEVEL_BAR`.
fn role_of_ia2(role: i32) -> Option<Role> {
    const FIRST: i32 = 0x401;
    const ROLES: [Role; 52] = [
        Role::Canvas,
        Role::Caption,
        Role::CheckMenuItem,
        Role::ColorChooser,
        Role::DateEditor,
        Role::DesktopIcon,
        Role::DesktopPane,
        Role::DirectoryPane,
        Role::EditBar,
        Role::EmbeddedObject,
        Role::Endnote,
        Role::FileChooser,
        Role::FontChooser,
        Role::Footer,
        Role::Footnote,
        Role::Form,
        Role::Frame,
        Role::GlassPane,
        Role::Header,
        Role::Heading,
        Role::Icon,
        Role::ImageMap,
        Role::InputWindow,
        Role::InternalFrame,
        Role::Label,
        Role::LayeredPane,
        Role::Note,
        Role::OptionPane,
        Role::Page,
        Role::Paragraph,
        Role::RadioMenuItem,
        Role::RedundantObject,
        Role::RootPane,
        Role::Ruler,
        Role::ScrollPane,
        Role::Section,
        Role::Shape,
        Role::SplitPane,
        Role::TearOffMenu,
        Role::Terminal,
        Role::TextFrame,
        Role::ToggleButton,
        Role::Viewport,
        Role::Unknown,
        Role::Landmark,
        Role::Unknown,
        Role::DeletedContent,
        Role::InsertedContent,
        Role::BlockQuote,
        Role::MarkedContent,
        Role::Suggestion,
        Role::Comment,
    ];
    let place = role.checked_sub(FIRST)?;
    ROLES.get(usize::try_from(place).ok()?).copied()
}

/// NVDA's `IAccessibleRolesToNVDARoles`, from role 1 up.
pub(crate) fn role_of_msaa(role: i32) -> Role {
    match role {
        role::TITLEBAR => Role::TitleBar,
        role::MENUBAR => Role::MenuBar,
        role::SCROLLBAR => Role::ScrollBar,
        role::GRIP => Role::Grip,
        role::SOUND => Role::Sound,
        role::CURSOR => Role::Cursor,
        role::CARET => Role::Caret,
        role::ALERT => Role::Alert,
        role::WINDOW => Role::Window,
        role::CLIENT | role::PANE => Role::Pane,
        role::MENUPOPUP => Role::Menu,
        role::MENUITEM => Role::MenuItem,
        role::TOOLTIP => Role::ToolTip,
        role::APPLICATION => Role::Application,
        role::DOCUMENT => Role::Document,
        role::CHART => Role::Chart,
        role::DIALOG => Role::Dialog,
        role::BORDER => Role::Border,
        role::GROUPING => Role::Group,
        role::SEPARATOR => Role::Separator,
        role::TOOLBAR => Role::ToolBar,
        role::STATUSBAR => Role::StatusBar,
        role::TABLE => Role::Table,
        role::COLUMNHEADER => Role::ColumnHeader,
        role::ROWHEADER => Role::RowHeader,
        role::COLUMN => Role::Column,
        role::ROW => Role::Row,
        role::CELL => Role::Cell,
        role::LINK => Role::Link,
        role::HELPBALLOON => Role::HelpBalloon,
        role::CHARACTER => Role::Character,
        role::LIST => Role::List,
        role::LISTITEM => Role::ListItem,
        role::OUTLINE => Role::Tree,
        role::OUTLINEITEM => Role::TreeItem,
        role::PAGETAB => Role::Tab,
        role::PROPERTYPAGE => Role::PropertyPage,
        role::INDICATOR => Role::Indicator,
        role::GRAPHIC => Role::Graphic,
        role::STATICTEXT => Role::StaticText,
        role::TEXT => Role::EditableText,
        role::PUSHBUTTON => Role::Button,
        role::CHECKBUTTON => Role::CheckBox,
        role::RADIOBUTTON => Role::RadioButton,
        role::COMBOBOX => Role::ComboBox,
        role::DROPLIST => Role::DropList,
        role::PROGRESSBAR => Role::ProgressBar,
        role::DIAL => Role::Dial,
        role::HOTKEYFIELD => Role::HotkeyField,
        role::SLIDER => Role::Slider,
        role::SPINBUTTON => Role::SpinButton,
        role::DIAGRAM => Role::Diagram,
        role::ANIMATION => Role::Animation,
        role::EQUATION => Role::Math,
        role::BUTTONDROPDOWN => Role::DropDownButton,
        role::BUTTONMENU => Role::MenuButton,
        role::BUTTONDROPDOWNGRID => Role::DropDownButtonGrid,
        role::WHITESPACE => Role::Whitespace,
        role::PAGETABLIST => Role::TabControl,
        role::CLOCK => Role::Clock,
        role::SPLITBUTTON => Role::SplitButton,
        role::IPADDRESS => Role::IpAddress,
        role::OUTLINEBUTTON => Role::TreeViewButton,
        other => role_of_ia2(other).unwrap_or(Role::Unknown),
    }
}

/// NVDA's `IAccessibleStatesToNVDAStates`, more than one selectable item among
/// them, which is read for rules and never said (Claude, 2026-12-25).
pub(crate) fn states_of_msaa(bits: i32) -> StateSet {
    const STATES: [(i32, State); 19] = [
        (state::UNAVAILABLE, State::Disabled),
        (state::SELECTED, State::Selected),
        (state::FOCUSED, State::Focused),
        (state::PRESSED, State::Pressed),
        (state::CHECKED, State::Checked),
        (state::MIXED, State::Mixed),
        (state::READONLY, State::ReadOnly),
        (state::EXPANDED, State::Expanded),
        (state::COLLAPSED, State::Collapsed),
        (state::BUSY, State::Busy),
        (state::INVISIBLE, State::Invisible),
        (state::OFFSCREEN, State::Offscreen),
        (state::FOCUSABLE, State::Focusable),
        (state::SELECTABLE, State::Selectable),
        (state::LINKED, State::Linked),
        (state::TRAVERSED, State::Visited),
        (state::MULTISELECTABLE, State::MultiSelectable),
        (state::PROTECTED, State::Protected),
        (state::HASPOPUP, State::HasPopup),
    ];
    states_by_bit(&STATES, bits)
}

/// `IA2_STATE_DEFUNCT`, which NVDA takes for states that could not be asked
/// (`NVDAObjects/IAccessible/__init__.py` 2243 to 2250).
pub(crate) const IA2_STATE_DEFUNCT: i32 = 0x4;

/// NVDA's `IAccessible2StatesToNVDAStates`.
pub(crate) fn states_of_ia2(bits: i32) -> StateSet {
    const STATES: [(i32, State); 10] = [
        (IA2_STATE_DEFUNCT, State::Defunct),
        (0x8, State::Editable),
        (0x20, State::Iconified),
        (0x40, State::InvalidEntry),
        (0x100, State::Modal),
        (0x200, State::Multiline),
        (0x800, State::Required),
        (0x8000, State::Autocomplete),
        (0x4_0000, State::Checkable),
        (0x8_0000, State::Pinned),
    ];
    states_by_bit(&STATES, bits)
}

/// The states of `table` whose bit is in `bits`.
fn states_by_bit(table: &[(i32, State)], bits: i32) -> StateSet {
    let set = table.iter().filter(|(bit, _)| bits & bit != 0);
    set.fold(StateSet::new(), |states, (_, state)| states.with(*state))
}
