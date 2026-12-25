//! The cells of the `msaa` column, and `facts`: how a call held in the
//! application ends when it is cancelled through COM, and what enabling
//! cancellation costs.

mod event_description_change;
mod event_foreground;
mod event_msaa_focus;
mod event_name_change;
mod event_selection;
mod event_selection_add;
mod event_selection_remove;
mod event_selection_within;
mod event_state_change;
mod event_system_caret;
mod event_value_change;
mod facts;
mod read_child_count;
mod read_class_name;
mod read_client_child_count;
mod read_description;
mod read_focus_inside;
mod read_keyboard_shortcut;
mod read_level;
mod read_list_shortcut;
mod read_name;
mod read_parent_window_class;
mod read_position_in_set;
mod read_role;
mod read_set_size;
mod read_states;
mod read_system_menu;
mod read_top_level_window_class;
mod read_uia_provider;
mod read_value;
mod read_window_class;
mod read_window_control_id;
mod read_window_focused;
mod read_window_line_count;
mod step_ancestors;
mod step_path_from;
mod step_read;
mod step_resume;
mod step_subtree;
