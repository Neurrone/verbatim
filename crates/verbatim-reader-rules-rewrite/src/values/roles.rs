//! NVDA's tables of roles and states, by UI Automation's control types and by
//! MSAA's numbers.

use verbatim_model::{Role, State, StateSet};

/// NVDA's `UIAControlTypesToNVDARoles`, from control type 50000 up.
pub(super) fn role_of_type(control_type: i32) -> Role {
    const ROLES: [Role; 39] = [
        Role::Button,
        Role::Calendar,
        Role::CheckBox,
        Role::ComboBox,
        Role::EditableText,
        Role::Link,
        Role::Graphic,
        Role::ListItem,
        Role::List,
        Role::Menu,
        Role::MenuBar,
        Role::MenuItem,
        Role::ProgressBar,
        Role::RadioButton,
        Role::ScrollBar,
        Role::Slider,
        Role::SpinButton,
        Role::StatusBar,
        Role::TabControl,
        Role::Tab,
        Role::StaticText,
        Role::ToolBar,
        Role::ToolTip,
        Role::Tree,
        Role::TreeItem,
        Role::Unknown,
        Role::Group,
        Role::Thumb,
        Role::DataGrid,
        Role::DataItem,
        Role::Document,
        Role::SplitButton,
        Role::Window,
        Role::Pane,
        Role::Header,
        Role::HeaderItem,
        Role::Table,
        Role::TitleBar,
        Role::Separator,
    ];
    let place = control_type
        .checked_sub(50000)
        .and_then(|place| usize::try_from(place).ok());
    // A control type with no role in NVDA's table is an unknown one there.
    place
        .and_then(|place| ROLES.get(place))
        .copied()
        .unwrap_or(Role::Unknown)
}

/// `transformRoleStates`: a half-checked progress bar shows activity.
pub(super) fn transform_role_states(role: Role, mut states: StateSet) -> (Role, StateSet) {
    if role == Role::ProgressBar && states.contains(State::Mixed) {
        states.remove(State::Mixed);
        return (Role::BusyIndicator, states);
    }
    (role, states)
}

/// NVDA's `IAccessibleRolesToNVDARoles`, from role 1 up.
pub(super) fn role_of_msaa(role: i32) -> Role {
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
        .unwrap_or(Role::Unknown)
}

/// NVDA's `IAccessibleStatesToNVDAStates`.
pub(crate) fn states_of_msaa(bits: i32) -> StateSet {
    const STATES: [(i32, State); 18] = [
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
        (0x2000_0000, State::Protected),
        (0x4000_0000, State::HasPopup),
    ];
    let mut states = StateSet::new();
    for (bit, state) in STATES {
        if bits & bit != 0 {
            states.insert(state);
        }
    }
    states
}
