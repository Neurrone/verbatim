//! The values read from a UI Automation element.

use verbatim_model::objects::RuntimeId;
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::{
    CellPosition, LiveSetting, Pid, Rect, Role, State, TableCounts, WindowHandle,
};
use verbatim_protocol::peer::{
    AppFailure, CachedId, NodeRef, PropertyRead, PropertyReads, ReadSet,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::object::ObjectId;

use super::{
    ACCELERATOR_KEY, ACCESS_KEY, BOUNDING_RECTANGLE, BUTTON, CHECK_BOX, COMBO_BOX,
    FULL_DESCRIPTION, GRID_COLUMN_COUNT, GRID_ITEM_COLUMN, GRID_ITEM_ROW, GRID_ROW_COUNT,
    HELP_TEXT, IS_CONTENT_ELEMENT, IS_CONTROL_ELEMENT, IS_VALUE_PATTERN_AVAILABLE, LIST, LIST_ITEM,
    POSITION_IN_SET, PROCESS_ID, RADIO_BUTTON, SEPARATOR, VALUE_VALUE, WINDOW, by_worker, element,
    facts, one, readings, shown, states, text,
};
use crate::platform::{Access, Ancestor, CallError, GoneBy, Value, WindowFacts};
use crate::scripted::el;
use crate::values::{ControlReads, Nearest, Told, Unread, own_window, read_element, uia};

#[test]
fn a_control_type_is_read_by_nvdas_table() {
    let role = |control_type| {
        one(
            &[(uia::CONTROL_TYPE, Value::I4(control_type))],
            PropertyId::Role,
        )
    };
    assert_eq!(role(BUTTON), Some(PropertyValue::Role(Role::Button)));
    assert_eq!(role(LIST), Some(PropertyValue::Role(Role::List)));
    assert_eq!(role(SEPARATOR), Some(PropertyValue::Role(Role::Separator)));
    assert_eq!(
        role(SEPARATOR + 1),
        Some(PropertyValue::Role(Role::Unknown))
    );
    assert_eq!(role(49_999), Some(PropertyValue::Role(Role::Unknown)));
    assert_eq!(
        one(&[], PropertyId::Role),
        Some(PropertyValue::Role(Role::Unknown))
    );
}

#[test]
fn a_button_with_a_toggle_state_is_a_toggle_button() {
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(BUTTON)),
                (uia::TOGGLE_STATE, Value::I4(0))
            ],
            PropertyId::Role
        ),
        Some(PropertyValue::Role(Role::ToggleButton))
    );
    // Its indeterminate state is half pressed, a check box's half checked
    // (`NVDAObjects/UIA/__init__.py` 2073 to 2077).
    let indeterminate = |control_type| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(control_type)),
                (uia::TOGGLE_STATE, Value::I4(2)),
            ],
            PropertyId::States,
        )
    };
    assert_eq!(indeterminate(BUTTON), Some(states(&[State::HalfPressed])));
    assert_eq!(indeterminate(CHECK_BOX), Some(states(&[State::Mixed])));
}

#[test]
fn a_dialog_is_one_by_its_flag_or_by_a_dialog_class_on_a_window_of_its_own() {
    let dialog = Some(PropertyValue::Role(Role::Dialog));
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(LIST)),
                (uia::IS_DIALOG, Value::Bool(true))
            ],
            PropertyId::Role
        ),
        dialog
    );
    let classed = |window| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(LIST)),
                (uia::CLASS_NAME, text("#32770")),
                (uia::NATIVE_WINDOW, Value::I4(window)),
            ],
            PropertyId::Role,
        )
    };
    assert_eq!(classed(0x200), dialog);
    // No window of its own: its control type's role.
    assert_eq!(classed(0), Some(PropertyValue::Role(Role::List)));
}

#[test]
fn a_terminal_control_is_a_terminal() {
    for class in ["TermControl", "WPFTermControl"] {
        assert_eq!(
            one(
                &[
                    (uia::CONTROL_TYPE, Value::I4(50033)),
                    (uia::CLASS_NAME, text(class))
                ],
                PropertyId::Role
            ),
            Some(PropertyValue::Role(Role::Terminal)),
            "{class}"
        );
    }
}

#[test]
fn a_check_boxs_toggle_state_is_checked_or_mixed_and_not_checkable_again() {
    let check_box = |toggle| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(CHECK_BOX)),
                (uia::TOGGLE_STATE, Value::I4(toggle)),
            ],
            PropertyId::States,
        )
    };
    assert_eq!(check_box(0), Some(states(&[])));
    assert_eq!(check_box(1), Some(states(&[State::Checked])));
    assert_eq!(check_box(2), Some(states(&[State::Mixed])));
}

#[test]
fn a_toggle_buttons_state_is_pressed_and_another_controls_checkable() {
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(BUTTON)),
                (uia::TOGGLE_STATE, Value::I4(1))
            ],
            PropertyId::States
        ),
        Some(states(&[State::Pressed]))
    );
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(LIST_ITEM)),
                (uia::TOGGLE_STATE, Value::I4(1))
            ],
            PropertyId::States
        ),
        Some(states(&[State::Checkable, State::Checked]))
    );
}

#[test]
fn a_selection_item_is_selectable_and_a_radio_button_checkable() {
    let item = |control_type, selected| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(control_type)),
                (uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE, Value::Bool(true)),
                (uia::IS_SELECTED, Value::Bool(selected)),
            ],
            PropertyId::States,
        )
    };
    assert_eq!(
        item(LIST_ITEM, true),
        Some(states(&[State::Selectable, State::Selected]))
    );
    assert_eq!(item(LIST_ITEM, false), Some(states(&[State::Selectable])));
    assert_eq!(
        item(RADIO_BUTTON, true),
        Some(states(&[State::Checkable, State::Checked]))
    );
    assert_eq!(item(RADIO_BUTTON, false), Some(states(&[State::Checkable])));
}

/// Each state read ahead of its feature is given by its own property, and not
/// by one absent, empty or of another annotation.
#[test]
fn more_than_one_selectable_item_a_comment_and_a_drag_are_states() {
    let read = |property, value| one(&[(property, value)], PropertyId::States);
    for (property, value, state) in [
        (
            uia::CAN_SELECT_MULTIPLE,
            Value::Bool(true),
            State::MultiSelectable,
        ),
        (
            uia::ANNOTATION_TYPES,
            Value::I4s(vec![60001, 60003]),
            State::HasComment,
        ),
        (uia::IS_GRABBED, Value::Bool(true), State::Dragging),
    ] {
        assert_eq!(read(property, value), Some(states(&[state])));
        assert_eq!(read(property, Value::Absent), Some(states(&[])));
    }
    for none in [Value::I4s(Vec::new()), Value::I4s(vec![60001])] {
        assert_eq!(read(uia::ANNOTATION_TYPES, none), Some(states(&[])));
    }
    for property in [uia::CAN_SELECT_MULTIPLE, uia::IS_GRABBED] {
        assert_eq!(read(property, Value::Bool(false)), Some(states(&[])));
    }
}

#[test]
fn the_state_flags_each_give_their_state() {
    assert_eq!(
        one(
            &[
                (uia::HAS_KEYBOARD_FOCUS, Value::Bool(true)),
                (uia::IS_KEYBOARD_FOCUSABLE, Value::Bool(true)),
                (uia::IS_ENABLED, Value::Bool(false)),
                (uia::IS_OFFSCREEN, Value::Bool(true)),
                (uia::EXPAND_STATE, Value::I4(0)),
                (uia::IS_PASSWORD, Value::Bool(true)),
                (uia::IS_REQUIRED, Value::Bool(true)),
                (uia::IS_DATA_VALID, Value::Bool(false)),
                (uia::VALUE_IS_READ_ONLY, Value::Bool(true)),
            ],
            PropertyId::States
        ),
        Some(states(&[
            State::Focused,
            State::Focusable,
            State::Disabled,
            State::Offscreen,
            State::Collapsed,
            State::Protected,
            State::Required,
            State::InvalidEntry,
            State::ReadOnly,
        ]))
    );
    assert_eq!(
        one(
            &[
                (uia::IS_ENABLED, Value::Bool(true)),
                (uia::EXPAND_STATE, Value::I4(1)),
                (uia::IS_DATA_VALID, Value::Bool(true)),
            ],
            PropertyId::States
        ),
        Some(states(&[State::Expanded]))
    );
}

#[test]
fn a_value_is_the_value_patterns_else_the_range_rounded_and_none_for_explorers_items() {
    let value = |values: &[(UiaPropertyId, Value)]| {
        let mut all = vec![
            (VALUE_VALUE, Value::Absent),
            (uia::RANGE_VALUE, Value::Absent),
        ];
        all.extend_from_slice(values);
        one(&all, PropertyId::Value)
    };
    assert_eq!(value(&[(VALUE_VALUE, text("50%"))]), Some(shown("50%")));
    let range = (uia::RANGE_VALUE, Value::R8(42.6));
    assert_eq!(value(std::slice::from_ref(&range)), Some(shown("43")));
    // An empty value is one, which NVDA's `is not None` finds
    // (`NVDAObjects/UIA/__init__.py` 2371), so the range is not said.
    assert_eq!(value(&[(VALUE_VALUE, text("")), range]), Some(shown("")));
    assert_eq!(value(&[]), None);
    assert_eq!(value(&[(VALUE_VALUE, text(""))]), Some(shown("")));
    assert_eq!(
        value(&[
            (uia::CLASS_NAME, text("UIItem")),
            (VALUE_VALUE, text("readme.txt"))
        ]),
        Some(shown("readme.txt")),
        "Core leaves out the value of an item of File Explorer"
    );
}

/// A range value that is not a finite number is no number to say, so it
/// fails alone, and the rest of the control is read; a rounded value is
/// never "-0", as Python's `round` gives an integer.
#[test]
fn a_range_value_not_finite_fails_alone_and_a_rounded_one_is_never_minus_zero() {
    let slider = |range: f64| {
        let mut script = element(&[
            (uia::NAME, text("Volume")),
            (VALUE_VALUE, Value::Absent),
            (uia::RANGE_VALUE, Value::R8(range)),
        ]);
        readings(&mut script, &[PropertyId::Value, PropertyId::Name])
    };
    let name = Ok(Some(shown("Volume")));
    for range in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let failed = Err(AppFailure::Unreadable);
        assert_eq!(slider(range), [failed.clone(), name.clone()], "{range}");
        // The range value alone, as an event's cache gives it, too.
        let mut script = element(&[(uia::RANGE_VALUE, Value::R8(range))]);
        let alone = readings(&mut script, &[PropertyId::RangeValue]);
        assert_eq!(alone, [failed], "{range}");
    }
    assert_eq!(slider(-0.4), [Ok(Some(shown("0"))), name]);
}

/// No text but the value is ever missing: an element that gives none has an
/// empty one.
#[test]
fn a_text_an_element_does_not_give_is_empty() {
    for (property, id) in [
        (uia::NAME, PropertyId::Name),
        (uia::CLASS_NAME, PropertyId::ClassName),
        (uia::AUTOMATION_ID, PropertyId::AutomationId),
        (uia::FRAMEWORK_ID, PropertyId::FrameworkId),
        (uia::PROVIDER_DESCRIPTION, PropertyId::ProviderDescription),
        (uia::ITEM_STATUS, PropertyId::ItemStatus),
        (
            uia::LOCALIZED_CONTROL_TYPE,
            PropertyId::LocalizedControlType,
        ),
        (uia::ARIA_ROLE, PropertyId::AriaRole),
        (uia::ARIA_PROPERTIES, PropertyId::AriaProperties),
    ] {
        for (given, read) in [(text("a"), "a"), (text(""), ""), (Value::Absent, "")] {
            assert_eq!(one(&[(property, given)], id), Some(shown(read)), "{id:?}");
        }
    }
}

#[test]
fn a_description_is_the_first_text_that_is_not_empty() {
    let description = |full: &str, help: &str| {
        one(
            &[(FULL_DESCRIPTION, text(full)), (HELP_TEXT, text(help))],
            PropertyId::Description,
        )
    };
    assert_eq!(description("full", "help"), Some(shown("full")));
    assert_eq!(description("", "help"), Some(shown("help")));
    assert_eq!(description("", ""), Some(shown("")));
}

#[test]
fn a_shortcut_is_the_access_key_and_the_accelerator_key_together() {
    let shortcut = |access: Value, accelerator: Value| {
        one(
            &[(ACCESS_KEY, access), (ACCELERATOR_KEY, accelerator)],
            PropertyId::KeyboardShortcut,
        )
    };
    assert_eq!(
        shortcut(text("Alt+F"), text("Ctrl+O")),
        Some(shown("Alt+F  Ctrl+O"))
    );
    assert_eq!(
        shortcut(Value::Absent, text("Ctrl+O")),
        Some(shown("Ctrl+O"))
    );
    assert_eq!(shortcut(text(""), text("Ctrl+O")), Some(shown("Ctrl+O")));
    assert_eq!(shortcut(text("Alt+F"), text("")), Some(shown("Alt+F")));
    assert_eq!(shortcut(text(""), Value::Absent), Some(shown("")));
}

#[test]
fn a_count_of_zero_or_below_is_none() {
    let position = |value| one(&[(POSITION_IN_SET, value)], PropertyId::PositionInSet);
    assert_eq!(position(Value::I4(3)), Some(PropertyValue::Count(3)));
    assert_eq!(position(Value::I4(0)), None);
    assert_eq!(position(Value::I4(-1)), None);
    assert_eq!(position(text("3")), None);
}

#[test]
fn a_rectangle_is_four_sides_rounded_to_pixels() {
    let rect = |value| one(&[(BOUNDING_RECTANGLE, value)], PropertyId::Rect);
    assert_eq!(
        rect(Value::R8s(vec![1.4, 2.6, 10.0, -20.5])),
        Some(PropertyValue::Rect(Rect {
            left: 1,
            top: 3,
            width: 10,
            height: -21
        }))
    );
    assert_eq!(rect(Value::R8s(vec![1.0, 2.0, 3.0])), None);
    assert_eq!(rect(Value::Absent), None);
}

#[test]
fn a_native_window_of_zero_is_none_and_a_process_is_its_id() {
    assert_eq!(
        one(
            &[(uia::NATIVE_WINDOW, Value::I4(0x200))],
            PropertyId::NativeWindow
        ),
        Some(PropertyValue::Window(WindowHandle::of::<0x200>()))
    );
    assert_eq!(
        one(
            &[(uia::NATIVE_WINDOW, Value::I4(0))],
            PropertyId::NativeWindow
        ),
        None
    );
    assert_eq!(
        one(&[(PROCESS_ID, Value::I4(1234))], PropertyId::Process),
        Some(PropertyValue::Process(Pid::of::<1234>()))
    );
}

#[test]
fn a_range_value_is_its_double() {
    assert_eq!(
        one(
            &[(uia::RANGE_VALUE, Value::R8(5.5))],
            PropertyId::RangeValue
        ),
        Some(PropertyValue::Number(Number::finite(5.5).unwrap()))
    );
    assert_eq!(
        one(&[(uia::RANGE_VALUE, Value::I4(5))], PropertyId::RangeValue),
        None
    );
}

#[test]
fn a_cell_is_its_row_and_column_made_one_based() {
    let cell = |row, column| {
        one(
            &[(GRID_ITEM_ROW, row), (GRID_ITEM_COLUMN, column)],
            PropertyId::Cell,
        )
    };
    assert_eq!(
        cell(Value::I4(0), Value::I4(2)),
        Some(PropertyValue::Cell(CellPosition { row: 1, column: 3 }))
    );
    assert_eq!(cell(Value::I4(0), Value::Absent), None);
}

/// A cell that gives no span has none here, which Core takes as one, as NVDA
/// does (`NVDAObjects/UIA/__init__.py` 2252 and 2289).
#[test]
fn a_cells_spans_are_its_own_and_none_when_it_gives_none() {
    for (property, id) in [
        (uia::GRID_ITEM_ROW_SPAN, PropertyId::RowSpan),
        (uia::GRID_ITEM_COLUMN_SPAN, PropertyId::ColumnSpan),
    ] {
        let two = one(&[(property, Value::I4(2))], id);
        assert_eq!(two, Some(PropertyValue::Count(2)), "{id:?}");
        for none in [Value::I4(0), Value::Absent] {
            assert_eq!(one(&[(property, none)], id), None, "{id:?}");
        }
    }
}

/// A landmark is its own number, none when it is 0 or not given, and whether
/// there is a table, or it can be invoked, is what the element says.
#[test]
fn a_landmark_a_table_and_what_can_be_invoked_are_what_the_element_says() {
    let landmark = |value| one(&[(uia::LANDMARK_TYPE, value)], PropertyId::LandmarkType);
    let main = Some(PropertyValue::Integer(80_002));
    assert_eq!(landmark(Value::I4(80_002)), main);
    for none in [Value::I4(0), Value::Absent] {
        assert_eq!(landmark(none), None);
    }
    for (asked, id) in [
        (uia::IS_TABLE_PATTERN_AVAILABLE, PropertyId::HasTablePattern),
        (
            uia::IS_INVOKE_PATTERN_AVAILABLE,
            PropertyId::HasInvokePattern,
        ),
    ] {
        let read = |value| one(&[(asked, value)], id);
        for is in [true, false] {
            assert_eq!(read(Value::Bool(is)), Some(PropertyValue::Flag(is)));
        }
        assert_eq!(read(Value::Absent), None);
    }
}

/// The control type is UI Automation's number, whatever role it is read as,
/// one no role maps from included.
#[test]
fn a_control_type_is_its_own_number() {
    let read = |value| one(&[(uia::CONTROL_TYPE, value)], PropertyId::ControlType);
    for number in [LIST, 50_999] {
        let given = Some(PropertyValue::Integer(number));
        assert_eq!(read(Value::I4(number)), given);
    }
    // UI Automation's default, a custom control's, which NVDA's
    // `cachedControlType` answers and `NVDAObjects/UIA/wordDocument.py` 561
    // tests for.
    let custom = Some(PropertyValue::Integer(50_025));
    assert_eq!(read(Value::Absent), custom);
}

/// How urgent a live region is, and a legacy MSAA pattern's state and
/// description: none of an element that does not say, an empty description
/// likewise, and a live setting UI Automation does not define fails alone.
#[test]
fn a_live_setting_and_a_legacy_patterns_answers_are_the_elements() {
    let live = |value| {
        let mut script = element(&[(uia::LIVE_SETTING, value)]);
        readings(&mut script, &[PropertyId::LiveSetting]).remove(0)
    };
    for (number, setting) in [
        (0, LiveSetting::Off),
        (1, LiveSetting::Polite),
        (2, LiveSetting::Assertive),
    ] {
        let setting = PropertyValue::LiveSetting(setting);
        assert_eq!(live(Value::I4(number)), Ok(Some(setting)));
    }
    assert_eq!(live(Value::Absent), Ok(None));
    assert_eq!(live(Value::I4(3)), Err(AppFailure::Unreadable));
    let set = [PropertyId::LegacyState, PropertyId::LegacyDescription];
    let legacy = |state, description| {
        let answers = [
            (uia::LEGACY_STATE, state),
            (uia::LEGACY_DESCRIPTION, description),
        ];
        readings(&mut element(&answers), &set)
    };
    assert_eq!(
        legacy(Value::I4(0x10), text("Copies the text")),
        [
            Ok(Some(PropertyValue::Integer(0x10))),
            Ok(Some(shown("Copies the text")))
        ]
    );
    assert_eq!(
        legacy(Value::Absent, Value::Absent),
        [Ok(None), Ok(Some(shown("")))]
    );
}

/// The class of the nearest window's top-level window, which is that window
/// itself for a top-level one.
#[test]
fn the_nearest_windows_top_level_window_gives_its_class() {
    let window = WindowHandle::of::<256>();
    for (root, class) in [(WindowHandle::of::<512>(), "#32770"), (window, "Notepad")] {
        let mut script = element(&[]);
        script
            .world()
            .ancestor(window, Ancestor::Root, Some(root))
            .window(root, Some(facts(class, true)));
        assert_eq!(
            readings(&mut script, &[PropertyId::TopLevelWindowClass]),
            [Ok(Some(shown(class)))]
        );
    }
}

/// The desktop has no window above it and is its own top-level window, as an
/// event on it says.
#[test]
fn the_desktops_top_level_window_is_itself() {
    let desktop = WindowHandle::of::<256>();
    let mut script = element(&[]);
    script
        .world()
        .ancestor(desktop, Ancestor::Root, None)
        .desktop(Some(desktop))
        .window(desktop, Some(facts("#32769", true)));
    assert_eq!(
        readings(&mut script, &[PropertyId::TopLevelWindowClass]),
        [Ok(Some(shown("#32769")))]
    );
}

/// A window's control id and its parent's class, read of the element's
/// nearest window: a window with no parent has no parent's class, and one gone
/// fails the read.
#[test]
fn the_nearest_windows_control_id_and_its_parents_class_are_windows_own() {
    let window = WindowHandle::of::<256>();
    let parent = WindowHandle::of::<512>();
    let child = WindowFacts {
        control_id: -7,
        ..facts("Edit", true)
    };
    let set = [PropertyId::WindowControlId, PropertyId::ParentWindowClass];
    let id = Ok(Some(PropertyValue::Integer(-7)));
    let mut script = element(&[]);
    script
        .world()
        .window(window, Some(child.clone()))
        .ancestor(window, Ancestor::Parent, Some(parent))
        .window(parent, Some(facts("ReBarWindow32", true)));
    assert_eq!(
        readings(&mut script, &set),
        [id.clone(), Ok(Some(shown("ReBarWindow32")))]
    );
    // A window with no parent.
    let mut script = element(&[]);
    script
        .world()
        .window(window, Some(child.clone()))
        .ancestor(window, Ancestor::Parent, None)
        .window(window, Some(child));
    assert_eq!(readings(&mut script, &set), [id, Ok(None)]);
    // One gone, which Windows answers as one with no parent.
    let mut script = element(&[]);
    script
        .world()
        .ancestor(window, Ancestor::Parent, None)
        .window(window, None::<WindowFacts>);
    assert_eq!(
        read_element(
            script.api(),
            &el("e"),
            Nearest::Known(WINDOW),
            &[CachedId::ParentWindowClass]
        ),
        Err(Unread::Gone(GoneBy::Check))
    );
}

#[test]
fn a_tables_count_not_reported_is_zero_and_none_reported_is_no_value() {
    let counts = |rows, columns| {
        one(
            &[(GRID_ROW_COUNT, rows), (GRID_COLUMN_COUNT, columns)],
            PropertyId::TableCounts,
        )
    };
    assert_eq!(
        counts(Value::I4(3), Value::Absent),
        Some(PropertyValue::TableCounts(TableCounts {
            rows: 3,
            columns: 0
        }))
    );
    assert_eq!(counts(Value::Absent, Value::Absent), None);
}

#[test]
fn a_value_comes_from_the_selection_of_a_combo_box_with_no_value_pattern_or_a_looping_list() {
    let from_selection = |control_type, class: &str, value_pattern| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(control_type)),
                (uia::CLASS_NAME, text(class)),
                (IS_VALUE_PATTERN_AVAILABLE, Value::Bool(value_pattern)),
            ],
            PropertyId::ValueFromSelection,
        )
    };
    let flag = |flag| Some(PropertyValue::Flag(flag));
    assert_eq!(from_selection(COMBO_BOX, "", false), flag(true));
    assert_eq!(from_selection(COMBO_BOX, "", true), flag(false));
    assert_eq!(from_selection(LIST, "LoopingSelector", false), flag(true));
    assert_eq!(from_selection(LIST, "ListBox", false), flag(false));
}

/// NVDA asks a text pattern what of its text can be selected
/// (`NVDAObjects/UIA/__init__.py` 1481 to 1491) only when the role does not
/// already make the text navigable, and catches no failure of it, which is
/// never taken for none. An element whose cache gives a text pattern that a
/// call no longer finds has no text to select.
#[test]
fn text_is_asked_for_its_selection_only_where_the_role_does_not_say() {
    const TEXT: i32 = 50020;
    const EDIT: i32 = 50004;
    const DOCUMENT: i32 = 50030;
    let of = |control_type, has_text| {
        element(&[
            (uia::HAS_TEXT, Value::Bool(has_text)),
            (uia::CONTROL_TYPE, Value::I4(control_type)),
        ])
    };
    let set = [PropertyId::TextCanBeSelected];
    for (supported, can_be) in [(0, false), (1, true), (2, true)] {
        let mut script = of(TEXT, true);
        script
            .world()
            .supported_selection(el("e"), Ok::<_, CallError>(Some(supported)));
        let read = readings(&mut script, &set);
        assert_eq!(read, [Ok(Some(PropertyValue::Flag(can_be)))]);
        assert_eq!(script.take_counts().uia, 2, "the pattern, and what it says");
    }
    for (control_type, has_text) in [(TEXT, false), (EDIT, true), (DOCUMENT, true)] {
        let mut script = of(control_type, has_text);
        assert_eq!(readings(&mut script, &set), [Ok(None)], "{control_type}");
        assert_eq!(script.take_counts().uia, 0, "{control_type}");
    }
    let mut script = of(TEXT, true);
    script
        .world()
        .supported_selection(el("e"), Ok::<_, CallError>(None));
    assert_eq!(readings(&mut script, &set), [Ok(None)]);
    let mut script = of(TEXT, true);
    let failed = CallError::Failed(AppFailure::TimedOut);
    script.world().supported_selection(el("e"), Err(failed));
    assert_eq!(readings(&mut script, &set), [Err(AppFailure::TimedOut)]);
}

#[test]
fn suggestions_are_read_only_for_a_text_field_by_its_controller_for_relation() {
    let field = |has_text, id: &str| {
        element(&[
            (uia::HAS_TEXT, Value::Bool(has_text)),
            (uia::AUTOMATION_ID, text(id)),
        ])
    };
    let mut script = field(true, "");
    script.world().cached_elements(
        el("e"),
        uia::CONTROLLER_FOR,
        Ok::<_, CallError>(Some(vec![el("list")])),
    );
    assert_eq!(
        readings(&mut script, &[PropertyId::Suggestions]),
        [Ok(Some(PropertyValue::Flag(true)))]
    );
    let mut script = field(false, "SearchTextBox");
    script.world().cached_elements(
        el("e"),
        uia::CONTROLLER_FOR,
        Ok::<_, CallError>(Some(Vec::<ObjectId>::new())),
    );
    assert_eq!(
        readings(&mut script, &[PropertyId::Suggestions]),
        [Ok(Some(PropertyValue::Flag(false)))]
    );
    let mut script = field(false, "Name");
    assert_eq!(
        readings(&mut script, &[PropertyId::Suggestions]),
        [Ok(None)]
    );
}

/// NVDA's `_getReadOnlyState` (`NVDAObjects/UIA/__init__.py` 2105 to 2119): a
/// text whose Value pattern does not say whether it is read-only is as its
/// document's attribute says, one read-only in part included. The document is
/// asked of no other element, and a call that fails leaves it not read-only,
/// with its other states as read; so does one on an element that has gone since
/// its cache was filled (2114, any `COMError`), whose focus is said from what
/// was cached.
#[test]
fn a_text_is_read_only_as_its_value_says_else_as_its_document_does() {
    let read = |own: Value, has_text: bool, attribute: Option<Result<Value, CallError>>| {
        let mut script = element(&[
            (uia::VALUE_IS_READ_ONLY, own),
            (uia::HAS_TEXT, Value::Bool(has_text)),
            (uia::IS_KEYBOARD_FOCUSABLE, Value::Bool(true)),
        ]);
        if let Some(attribute) = attribute {
            script
                .world()
                .document(el("e"), Ok::<_, CallError>(Some(el("document"))))
                .attribute(el("document"), uia::IS_READ_ONLY, attribute);
        }
        let read = by_worker(&mut script, &[PropertyId::States]);
        assert!(script.world().done(), "{script:?}");
        read.map(|read| {
            read.0
                .into_iter()
                .map(|read| read.value)
                .collect::<Vec<_>>()
        })
    };
    let only = || Ok(vec![Ok(Some(states(&[State::Focusable, State::ReadOnly])))]);
    let not = || Ok(vec![Ok(Some(states(&[State::Focusable])))]);
    let unsaid = |attribute| read(Value::Absent, true, Some(attribute));
    // Its own answer is enough, and an element with no text has no document.
    assert_eq!(read(Value::Bool(true), true, None), only());
    assert_eq!(read(Value::Bool(false), true, None), not());
    assert_eq!(read(Value::Absent, false, None), not());
    assert_eq!(unsaid(Ok(Value::Bool(true))), only());
    assert_eq!(unsaid(Ok(Value::Mixed)), only());
    assert_eq!(unsaid(Ok(Value::Bool(false))), not());
    assert_eq!(unsaid(Ok(Value::Absent)), not());
    let timed_out = CallError::Failed(AppFailure::TimedOut);
    assert_eq!(unsaid(Err(timed_out)), not());
    let gone = crate::scripted::uia_gone();
    assert_eq!(unsaid(Err(gone)), not());
}

/// What a program told of the document is taken with no call, a read of it that
/// failed as not read-only, and only for a text whose value does not say.
#[test]
fn a_text_a_program_found_is_read_only_as_the_program_told() {
    let read = |own: Value, told| {
        let mut script = element(&[
            (uia::VALUE_IS_READ_ONLY, own),
            (uia::HAS_TEXT, Value::Bool(true)),
        ]);
        let mut reads = ControlReads::new(&ReadSet::<NodeRef>::of(&[PropertyId::States]));
        let told = Told {
            read_only: Some(told),
            ..Told::none()
        };
        let read = reads.read(&mut script, &el("e"), WINDOW, told);
        read.expect("a read").0.remove(0).value
    };
    let only = Ok(Some(states(&[State::ReadOnly])));
    let not = Ok(Some(states(&[])));
    assert_eq!(read(Value::Absent, Ok(true)), only);
    assert_eq!(read(Value::Absent, Ok(false)), not);
    assert_eq!(read(Value::Absent, Err(-2_147_467_259)), not);
    assert_eq!(read(Value::Bool(false), Ok(true)), not);
}

/// An event's handler, which may make no call, takes the states from the
/// cache alone, so a document's own answer is not in them.
#[test]
fn an_events_handler_asks_no_document_whether_it_is_read_only() {
    let mut script = element(&[(uia::HAS_TEXT, Value::Bool(true))]);
    assert_eq!(
        readings(&mut script, &[PropertyId::States]),
        [Ok(Some(states(&[])))]
    );
}

#[test]
fn a_runtime_id_is_read_live_and_one_that_failed_is_no_identity() {
    let runtime = |answer: Result<verbatim_model::objects::ElementKey, CallError>| {
        let mut script = element(&[]);
        script.world().runtime_id(el("e"), answer);
        by_worker(&mut script, &[PropertyId::RuntimeId])
    };
    let value = |value| {
        Ok(PropertyReads(vec![PropertyRead {
            id: PropertyId::RuntimeId,
            value: Ok(value),
        }]))
    };
    assert_eq!(
        runtime(Ok(verbatim_protocol::peer::fixtures::element_key(&[42, 7]))),
        value(Some(PropertyValue::RuntimeId(RuntimeId(vec![42, 7]))))
    );
    assert_eq!(runtime(Err(CallError::Gone(GoneBy::Check))), value(None));
    assert_eq!(
        runtime(Err(CallError::Failed(AppFailure::TimedOut))),
        value(None)
    );
}

#[test]
fn the_nearest_windows_class_and_visibility_are_its_facts_and_fail_without_it() {
    let mut script = element(&[]);
    script
        .world()
        .window(WindowHandle::of::<256>(), Some(facts("Edit", true)))
        .window(WindowHandle::of::<256>(), Some(facts("Edit", true)));
    assert_eq!(
        readings(
            &mut script,
            &[PropertyId::WindowClass, PropertyId::WindowShown]
        ),
        [Ok(Some(shown("Edit"))), Ok(Some(PropertyValue::Flag(true)))]
    );
    // A nearest window gone is gone, never one with no class.
    let mut script = element(&[]);
    script
        .world()
        .window(WindowHandle::of::<256>(), None::<WindowFacts>);
    assert_eq!(
        read_element(
            script.api(),
            &el("e"),
            Nearest::Known(WINDOW),
            &[CachedId::WindowClass]
        ),
        Err(Unread::Gone(GoneBy::Check))
    );
    // One the reader did not read is its own defect, never no class.
    let mut script = element(&[]);
    assert_eq!(
        read_element(
            script.api(),
            &el("e"),
            Nearest::Unread,
            &[CachedId::WindowClass, CachedId::WindowShown],
        ),
        Err(Unread::Defect)
    );
}

/// The cached rules that depend on the role are given the element's own,
/// asked with no call of its parent, which this script would refuse: what a
/// parent makes of an element is Core's.
#[test]
fn a_reader_judges_the_rules_that_ask_the_role_by_the_element_alone() {
    let mut script = element(&[
        (uia::CONTROL_TYPE, Value::I4(LIST)),
        (ACCESS_KEY, text("Alt+L")),
        (ACCELERATOR_KEY, Value::Absent),
        (IS_VALUE_PATTERN_AVAILABLE, Value::Bool(false)),
        (uia::CLASS_NAME, text("LoopingSelector")),
    ]);
    let asked = [
        PropertyId::Role,
        PropertyId::ListShortcut,
        PropertyId::ValueFromSelection,
    ];
    let reads = by_worker(&mut script, &asked).expect("a read");
    let values: Vec<_> = reads.0.into_iter().map(|read| read.value).collect();
    assert_eq!(
        values,
        [
            Ok(Some(PropertyValue::Role(Role::List))),
            Ok(Some(shown("Alt+L"))),
            Ok(Some(PropertyValue::Flag(true)))
        ]
    );
}

#[test]
fn content_is_a_control_element_that_is_a_content_element() {
    let content = |control, content| {
        one(
            &[
                (IS_CONTROL_ELEMENT, Value::Bool(control)),
                (IS_CONTENT_ELEMENT, Value::Bool(content)),
            ],
            PropertyId::IsContent,
        )
    };
    assert_eq!(content(true, true), Some(PropertyValue::Flag(true)));
    assert_eq!(content(true, false), Some(PropertyValue::Flag(false)));
    assert_eq!(content(false, true), Some(PropertyValue::Flag(false)));
}

/// A provider that says of neither whether its element is one leaves UI
/// Automation's default, both, which NVDA's getters answer.
#[test]
fn an_element_whose_provider_says_neither_is_content() {
    let content = |values: &[_]| one(values, PropertyId::IsContent);
    let absent = [
        (IS_CONTROL_ELEMENT, Value::Absent),
        (IS_CONTENT_ELEMENT, Value::Absent),
    ];
    assert_eq!(content(&absent), Some(PropertyValue::Flag(true)));
    let not_content = [
        (IS_CONTROL_ELEMENT, Value::Absent),
        (IS_CONTENT_ELEMENT, Value::Bool(false)),
    ];
    assert_eq!(content(&not_content), Some(PropertyValue::Flag(false)));
}

#[test]
fn an_elements_own_window_is_its_native_window_and_none_otherwise() {
    let mut script = element(&[(uia::NATIVE_WINDOW, Value::I4(0x300))]);
    assert_eq!(
        own_window(script.api(), &el("e")),
        Ok(Some(WindowHandle::of::<0x300>()))
    );
    let mut script = element(&[(uia::NATIVE_WINDOW, text("0x300"))]);
    assert_eq!(own_window(script.api(), &el("e")), Ok(None));
}

/// NVDA's `ComboBoxWithoutValuePattern` (`NVDAObjects/UIA/__init__.py`
/// 1377 to 1386, 2762 to 2766): a combo box, or a looping selector's list,
/// with no `Value` pattern has its first selected element's name as its
/// value; one with the pattern, or another list, keeps the pattern's.
#[test]
fn a_combo_box_with_no_value_pattern_has_its_selected_items_name() {
    let selector = |control_type, class: &str, value_pattern, selected: Option<&str>| {
        let mut script = element(&[
            (uia::CONTROL_TYPE, Value::I4(control_type)),
            (uia::CLASS_NAME, text(class)),
            (IS_VALUE_PATTERN_AVAILABLE, Value::Bool(value_pattern)),
            (VALUE_VALUE, text("typed")),
            (uia::RANGE_VALUE, Value::Absent),
        ]);
        let chooses =
            !value_pattern && (control_type == COMBO_BOX || class.contains("LoopingSelector"));
        if chooses {
            let items = selected.map_or_else(Vec::new, |_| vec![el("item")]);
            script
                .world()
                .elements(el("e"), uia::SELECTED_ITEMS, Ok::<_, CallError>(items));
            if let Some(name) = selected {
                script.world().current(
                    el("item"),
                    uia::NAME,
                    Access::DefaultIfLacking,
                    Ok::<_, CallError>(text(name)),
                );
            }
        }
        let [reading] = readings(&mut script, &[PropertyId::Value])
            .try_into()
            .expect("one reading");
        reading.expect("a reading")
    };
    assert_eq!(
        selector(COMBO_BOX, "", false, Some("Dark")),
        Some(shown("Dark"))
    );
    assert_eq!(selector(COMBO_BOX, "", false, None), None);
    assert_eq!(selector(COMBO_BOX, "", true, None), Some(shown("typed")));
    assert_eq!(
        selector(LIST, "LoopingSelector", false, Some("10")),
        Some(shown("10"))
    );
    assert_eq!(selector(LIST, "ListBox", false, None), Some(shown("typed")));
}
