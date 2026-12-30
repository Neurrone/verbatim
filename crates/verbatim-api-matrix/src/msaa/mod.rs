//! The cells of the `msaa` column, and `facts`: how a call held in the
//! application ends when it is cancelled through COM, and what enabling
//! cancellation costs.

mod event_description_change;
mod event_foreground;
mod event_hide;
mod event_hung_window;
mod event_menu_end;
mod event_menu_start;
mod event_msaa_focus;
mod event_name_change;
mod event_popup_end;
mod event_popup_start;
mod event_selection;
mod event_selection_add;
mod event_selection_remove;
mod event_selection_within;
mod event_show;
mod event_state_change;
mod event_switch_end;
mod event_system_caret;
mod event_value_change;
mod facts;
mod read_application_version;
mod read_child_count;
mod read_class_name;
mod read_client_child_count;
mod read_focus_inside;
mod read_keyboard_shortcut;
mod read_level;
mod read_native_window;
mod read_parent_window_class;
mod read_position_in_set;
mod read_raw_window;
mod read_rect;
mod read_role;
mod read_set_size;
mod read_states;
mod read_system_menu;
mod read_top_level_window_class;
mod read_uia_provider;
mod read_value;
mod read_window_focused;
mod read_window_line_count;
mod step_ancestors;
mod step_path_from;
mod step_read;
mod step_resume;
mod step_subtree;

use crate::common::text;
use crate::plain::reads;

reads! {
    Msaa:
    read_description Description start {
        /// The value the fixture gives the node.
        value: Notes => text("What to remember");
        /// A node with no description, which answers no string, and beside it one
        /// whose description is empty, told apart across the processes.
        missing: Bare => None, Level => text("");
    }
    read_list_shortcut ListShortcut start_details {
        /// A list's shortcut.
        value: Notes => text("Alt+F");
        /// A shortcut of a control that is no list is not read, as NVDA says an
        /// entered list's alone.
        missing: Level => None;
    }
    read_name Name start {
        /// A node with no name.
        missing: Bare => None;
    }
}
