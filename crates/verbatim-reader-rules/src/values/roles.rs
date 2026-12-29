//! NVDA's tables of roles and states, by UI Automation's control types and by
//! MSAA's and `IAccessible2`'s numbers.

use verbatim_model::{Role, State, StateSet};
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
    const ROLES: [Role; 64] = [
        Role::TitleBar,
        Role::MenuBar,
        Role::ScrollBar,
        Role::Grip,
        Role::Sound,
        Role::Cursor,
        Role::Caret,
        Role::Alert,
        Role::Window,
        Role::Pane,
        Role::Menu,
        Role::MenuItem,
        Role::ToolTip,
        Role::Application,
        Role::Document,
        Role::Pane,
        Role::Chart,
        Role::Dialog,
        Role::Border,
        Role::Group,
        Role::Separator,
        Role::ToolBar,
        Role::StatusBar,
        Role::Table,
        Role::ColumnHeader,
        Role::RowHeader,
        Role::Column,
        Role::Row,
        Role::Cell,
        Role::Link,
        Role::HelpBalloon,
        Role::Character,
        Role::List,
        Role::ListItem,
        Role::Tree,
        Role::TreeItem,
        Role::Tab,
        Role::PropertyPage,
        Role::Indicator,
        Role::Graphic,
        Role::StaticText,
        Role::EditableText,
        Role::Button,
        Role::CheckBox,
        Role::RadioButton,
        Role::ComboBox,
        Role::DropList,
        Role::ProgressBar,
        Role::Dial,
        Role::HotkeyField,
        Role::Slider,
        Role::SpinButton,
        Role::Diagram,
        Role::Animation,
        Role::Math,
        Role::DropDownButton,
        Role::MenuButton,
        Role::DropDownButtonGrid,
        Role::Whitespace,
        Role::TabControl,
        Role::Clock,
        Role::SplitButton,
        Role::IpAddress,
        Role::TreeViewButton,
    ];
    let place = role
        .checked_sub(1)
        .and_then(|place| usize::try_from(place).ok());
    place
        .and_then(|place| ROLES.get(place))
        .copied()
        .or_else(|| role_of_ia2(role))
        .unwrap_or(Role::Unknown)
}

/// NVDA's `IAccessibleStatesToNVDAStates`, more than one selectable item among
/// them, which is read for rules and never said (Claude, 2026-12-25).
pub(crate) fn states_of_msaa(bits: i32) -> StateSet {
    const STATES: [(i32, State); 19] = [
        (0x1, State::Disabled),
        (0x2, State::Selected),
        (0x4, State::Focused),
        (0x8, State::Pressed),
        (0x10, State::Checked),
        (0x20, State::Mixed),
        (0x40, State::ReadOnly),
        (0x200, State::Expanded),
        (0x400, State::Collapsed),
        (0x800, State::Busy),
        (0x8000, State::Invisible),
        (0x1_0000, State::Offscreen),
        (0x10_0000, State::Focusable),
        (0x20_0000, State::Selectable),
        (0x40_0000, State::Linked),
        (0x80_0000, State::Visited),
        (0x100_0000, State::MultiSelectable),
        (0x2000_0000, State::Protected),
        (0x4000_0000, State::HasPopup),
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
