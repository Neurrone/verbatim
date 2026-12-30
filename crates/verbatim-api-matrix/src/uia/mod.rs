//! The cells of the `uia` column. `facts` pins how a registration and a
//! read end when the application has closed or never answers, and what the raw
//! calls of a text's controls answer.

mod ask_follow;
mod event_hung_window;
mod event_uia_desktop;
mod event_uia_focus;
mod event_uia_property_changed;
mod event_uia_text_selection_changed;
mod facts;
mod read_containing_grid;
mod read_controller_for;
mod read_keyboard_shortcut;
mod read_native_window;
mod read_parent_window_class;
mod read_process;
mod read_provider_description;
mod read_range_value;
mod read_rect;
mod read_role;
mod read_selected_in_container;
mod read_states;
mod read_table_counts;
mod read_text_can_be_selected;
mod read_value;
mod read_window_line_count;
mod step_ancestors;
mod step_caret;
mod step_caret_pass;
mod step_compare_selection;
mod step_path_from;
mod step_read;
mod step_read_range;
mod step_read_text;
pub mod step_read_text_with_formatting;
mod step_resume;
mod step_subtree;
mod step_uia_controller_for;

use crate::common::{count, flag, integer, own_window, text};
use crate::plain::reads;
use verbatim_model::property::{HeaderText, PropertyValue};
use verbatim_model::{CellPosition, LiveSetting};

/// Headers with no text pattern, value or description, of these names and classes.
fn headers(headers: &[[&str; 2]]) -> PropertyValue {
    let parts = headers.iter().map(|[name, class]| HeaderText::Parts {
        name: Some((*name).to_owned()),
        value: None,
        description: Some(String::new()),
        class_name: Some((*class).to_owned()),
    });
    PropertyValue::HeaderTexts(parts.collect())
}

reads! {
    Uia:
    read_aria_properties AriaProperties start_details {
        /// The properties the element gives.
        value: Notes => text("roledescription=files;current=true");
        /// An element that gives none, whose properties are empty.
        missing: Bare => text("");
    }
    read_aria_role AriaRole start_details {
        /// The roles the element gives.
        value: Notes => text("main list");
        /// An element that gives none, whose roles are empty.
        missing: Bare => text("");
    }
    read_automation_id AutomationId start_details {
        /// The fixture's automation id.
        value: Notes => text("FileList");
        /// An element with no automation id.
        missing: Bare => text("");
    }
    read_cell Cell start_details {
        /// The place in its grid, counted from one.
        value: Level => Some(PropertyValue::Cell(CellPosition { row: 3, column: 2 }));
        /// An element that is no cell of a grid.
        missing: Bare => None;
    }
    read_class_name ClassName start_details {
        /// The class the element itself names, not its window's.
        value: Notes => text("DetailList");
        /// An element that names no class, whose class is empty.
        missing: Bare => text("");
    }
    read_column_header_text ColumnHeaderText start_details {
        /// Its column headers are the cell itself, left out, an element with no text,
        /// and one with a name and a class.
        value: Level => Some(headers(&[["", ""], ["Files", "DetailList"]]));
        /// An element that is no cell of a table.
        missing: Bare => None;
    }
    read_column_span ColumnSpan start_details {
        /// The columns the cell spans.
        value: Level => count(3);
        /// An element that is no cell of a grid spans none.
        missing: Bare => None;
    }
    read_control_type ControlType start_details {
        /// `UIA_ListControlTypeId`, and `UIA_TreeItemControlTypeId`.
        value: Notes => integer(50008), Level => integer(50024);
        /// An element whose provider gives none is UI Automation's default, a custom
        /// control (`UIA_CustomControlTypeId`), as NVDA's `cachedControlType` answers
        /// (`NVDAObjects/UIA/wordDocument.py` 561 tests for it).
        missing: Bare => integer(50025);
    }
    read_description Description start {
        /// The value the fixture gives the node.
        value: Notes => text("What to remember");
        /// A node with no description has an empty one, as no text but the value is
        /// missing in UI Automation.
        missing: Bare => text("");
    }
    read_framework_id FrameworkId start_details {
        /// The framework the element names.
        value: Notes => text("MockFramework");
        /// An element that names no framework, whose framework is empty.
        missing: Bare => text("");
    }
    read_has_invoke_pattern HasInvokePattern start_details {
        /// An element that can be invoked, as a web page's clickable text.
        value: Notes => flag(true);
        /// An element with no invoke pattern.
        missing: Bare => None;
    }
    read_has_table_pattern HasTablePattern start_details {
        /// A grid whose cells have headers is a table.
        value: Notes => flag(true);
        /// An element with no table pattern.
        missing: Bare => None;
    }
    read_has_text_pattern HasTextPattern start {
        /// The value the fixture gives the node.
        value: Notes => Some(PropertyValue::Flag(true));
        /// A node with no text pattern.
        missing: Level => None;
    }
    read_has_value_pattern HasValuePattern start {
        /// A node whose fixture gives it a value.
        value: Level => Some(PropertyValue::Flag(true));
        /// A node with no value pattern.
        missing: Bare => None;
    }
    read_is_content IsContent start_details {
        /// An element is content unless it says it is not.
        value: Notes => flag(true), Bare => flag(false);
    }
    read_item_status ItemStatus start_details {
        /// The item status the element gives.
        value: Notes => text("3 new files");
        /// An element that gives no item status, whose item status is empty.
        missing: Bare => text("");
    }
    read_landmark_type LandmarkType start_details {
        /// The landmark the element is, `UIA_MainLandmarkTypeId`.
        value: Notes => integer(80_002);
        /// An element that is no landmark.
        missing: Bare => None;
    }
    read_legacy_description LegacyDescription start_details {
        /// The description the pattern gives.
        value: Level => text("The disks of this computer");
        /// An element with no legacy pattern of its own, whose description is empty.
        missing: Bare => text("");
    }
    read_legacy_state LegacyState start_details {
        /// The pattern's bits, checked and focusable; and for an element with no such
        /// pattern those UI Automation makes, off screen and invisible as it is.
        value: Level => integer(0x10_0010), Bare => integer(0x1_8000);
    }
    read_level Level start_details {
        /// The fixture's level.
        value: Level => count(4);
        /// UI Automation's own answer for an element that gives none is 0, which is
        /// no value.
        missing: Notes => None;
    }
    read_list_shortcut ListShortcut start_details {
        /// A list's shortcut.
        value: Notes => text("Alt+F");
        /// A shortcut of a control that is no list is not read, as NVDA says an
        /// entered list's alone.
        missing: Level => None;
    }
    read_live_setting LiveSetting start_details {
        /// The live setting the element gives.
        value: Notes => Some(PropertyValue::LiveSetting(LiveSetting::Assertive));
        /// An element that gives none.
        missing: Bare => None;
    }
    read_localized_control_type LocalizedControlType start_details {
        /// The name the element gives its control type.
        value: Notes => text("file list");
        /// An element that gives none, whose name for it is empty: UI Automation makes
        /// none up.
        missing: Bare => text("");
    }
    read_name Name start {
        /// A node with no name has an empty one, as no text but the value is missing
        /// in UI Automation.
        missing: Bare => text("");
    }
    read_offscreen Offscreen start_details {
        /// An element is on screen unless it says it is not.
        value: Notes => flag(false), Bare => flag(true);
    }
    read_position_in_set PositionInSet start_details {
        /// The fixture's place among its siblings.
        value: Level => count(2);
        /// UI Automation's own answer for an element that gives none is 0, which is
        /// no value.
        missing: Notes => None;
    }
    read_raw_window RawWindow start {
        /// Mockapp's window. The MSAA case reads one that has a control id.
        value: Notes => own_window();
    }
    read_row_header_text RowHeaderText start_details {
        /// Its one row header, which has a name and a class.
        value: Level => Some(headers(&[["Files", "DetailList"]]));
        /// An element that is no cell of a table.
        missing: Bare => None;
    }
    read_row_span RowSpan start_details {
        /// The rows the cell spans.
        value: Level => count(2);
        /// An element that is no cell of a grid spans none.
        missing: Bare => None;
    }
    read_set_size SetSize start_details {
        /// The fixture's set's size.
        value: Level => count(3);
        /// UI Automation's own answer for an element that gives none is 0, which is
        /// no value.
        missing: Notes => None;
    }
    read_top_level_window_class TopLevelWindowClass start {
        /// The class of mockapp's window, which is top-level itself.
        value: Notes => text("VerbatimMockAppWindow");
    }
    read_value_is_read_only ValueIsReadOnly start {
        /// What the Value pattern of the node says.
        value: Level => flag(false);
        /// A node with no Value pattern, which so does not say.
        missing: Bare => None;
    }
}
