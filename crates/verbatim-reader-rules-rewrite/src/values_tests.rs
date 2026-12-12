//! The property table's conversions and NVDA's role and state rules, read
//! from an element's cache or an MSAA object's fields over a scripted
//! platform: each conversion as the table describes it
//! (`verbatim_model::property::UiaConversion`), each answer asserted whole.

use verbatim_model::ThreadId;
use verbatim_model::objects::RuntimeId;
use verbatim_model::objects::{HeldIds, MsaaIds};
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::window::ServingProcess;
use verbatim_model::{CellPosition, Pid, Rect, Role, State, StateSet, TableCounts, WindowHandle};
use verbatim_protocol::peer::{
    AppFailure, MsaaProperty, NodeRef, PropertyRead, PropertyReads, ReadSet, UiaProperty,
};
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use super::{
    Nearest, Object, Source, Unread, WindowSet, cache_for, own_window, read, read_element, uia,
};
use crate::platform::{Access, Ancestor, Condition, Field};
use crate::platform::{CallError, Value, WindowFacts};
use crate::scripted::{Apis, Scripted, el, scripted};
use verbatim_windows_calls::object::ObjectId;

/// `ids` as UI Automation reads them, each one it has a read of.
fn of_uia(ids: &[PropertyId]) -> Vec<UiaProperty> {
    let each = ids
        .iter()
        .map(|&id| UiaProperty::of(id).expect("a UI Automation property"));
    each.collect()
}

/// `ids` as MSAA reads them, each one it has a read of.
fn of_msaa(ids: &[PropertyId]) -> Vec<MsaaProperty> {
    let each = ids
        .iter()
        .map(|&id| MsaaProperty::of(id).expect("an MSAA property"));
    each.collect()
}

/// The window the elements and objects are read in.
const WINDOW: WindowHandle = WindowHandle(0x100);

/// UI Automation's numbers for the properties `uia` does not name.
const BOUNDING_RECTANGLE: UiaPropertyId = UiaPropertyId(30001);
const PROCESS_ID: UiaPropertyId = UiaPropertyId(30002);
const ACCELERATOR_KEY: UiaPropertyId = UiaPropertyId(30006);
const ACCESS_KEY: UiaPropertyId = UiaPropertyId(30007);
const HELP_TEXT: UiaPropertyId = UiaPropertyId(30013);
const IS_CONTROL_ELEMENT: UiaPropertyId = UiaPropertyId(30016);
const IS_CONTENT_ELEMENT: UiaPropertyId = UiaPropertyId(30017);
const IS_VALUE_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30043);
const VALUE_VALUE: UiaPropertyId = UiaPropertyId(30045);
const GRID_ROW_COUNT: UiaPropertyId = UiaPropertyId(30062);
const GRID_COLUMN_COUNT: UiaPropertyId = UiaPropertyId(30063);
const GRID_ITEM_ROW: UiaPropertyId = UiaPropertyId(30064);
const GRID_ITEM_COLUMN: UiaPropertyId = UiaPropertyId(30065);
const POSITION_IN_SET: UiaPropertyId = UiaPropertyId(30152);
const FULL_DESCRIPTION: UiaPropertyId = UiaPropertyId(30159);

/// UI Automation's control types the tests name.
const BUTTON: i32 = 50000;
const CHECK_BOX: i32 = 50002;
const COMBO_BOX: i32 = 50003;
const LIST_ITEM: i32 = 50007;
const LIST: i32 = 50008;
const RADIO_BUTTON: i32 = 50013;
const SEPARATOR: i32 = 50038;

/// A platform whose element `e` caches `values`, and every other property
/// a role or state read looks at as absent.
fn element(values: &[(UiaPropertyId, Value)]) -> Scripted {
    let mut script = scripted();
    for property in [
        uia::CONTROL_TYPE,
        uia::CLASS_NAME,
        uia::IS_DIALOG,
        uia::NATIVE_WINDOW,
        uia::TOGGLE_STATE,
        uia::HAS_KEYBOARD_FOCUS,
        uia::IS_KEYBOARD_FOCUSABLE,
        uia::IS_ENABLED,
        uia::IS_OFFSCREEN,
        uia::EXPAND_STATE,
        uia::IS_SELECTED,
        uia::IS_PASSWORD,
        uia::IS_REQUIRED,
        uia::IS_DATA_VALID,
        uia::VALUE_IS_READ_ONLY,
    ] {
        script.world().caches("e", property, &Value::Absent);
    }
    for (property, value) in values {
        script.world().caches("e", *property, &value.clone());
    }
    script
}

/// `set` of element `e` in `script`, each property's reading in order.
fn readings(
    script: &mut Scripted,
    set: &[PropertyId],
) -> Vec<Result<Option<PropertyValue>, AppFailure>> {
    let set = of_uia(set);
    let reads = read_element(script, &el("e"), Nearest::Known(WINDOW), &set).expect("a read");
    reads.0.into_iter().map(|read| read.value).collect()
}

/// The one property `id` of an element caching `values`.
fn one(values: &[(UiaPropertyId, Value)], id: PropertyId) -> Option<PropertyValue> {
    let mut script = element(values);
    let [reading] = readings(&mut script, &[id])
        .try_into()
        .expect("one reading");
    reading.expect("a reading that did not fail")
}

fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}

fn shown(text: &str) -> PropertyValue {
    PropertyValue::Text(text.to_owned())
}

fn states(states: &[State]) -> PropertyValue {
    let mut set = StateSet::new();
    for &state in states {
        set.insert(state);
    }
    PropertyValue::States(set)
}

fn facts(class: &str, visible: bool) -> WindowFacts {
    WindowFacts {
        class: class.to_owned(),
        process: ServingProcess::Process(Pid(9000)),
        program: Pid(9000),
        thread: ThreadId::new(9004).expect("a thread"),
        visible,
        topmost: false,
        style: crate::platform::Style(0),
    }
}

#[test]
fn a_cache_holds_the_native_window_and_what_each_property_reads() {
    assert_eq!(cache_for(&[]), [uia::NATIVE_WINDOW]);
    assert_eq!(
        cache_for(&of_uia(&[PropertyId::Name, PropertyId::Value])),
        [
            uia::CONTROL_TYPE,
            uia::NAME,
            uia::CLASS_NAME,
            uia::NATIVE_WINDOW,
            uia::IS_VALUE_PATTERN_AVAILABLE,
            VALUE_VALUE,
            uia::RANGE_VALUE,
            uia::RANGE_MINIMUM,
            uia::RANGE_MAXIMUM
        ]
    );
    let mut states = cache_for(&of_uia(&[PropertyId::States]));
    states.retain(|property| [uia::IS_OFFSCREEN, uia::IS_DIALOG].contains(property));
    assert_eq!(states, [uia::IS_OFFSCREEN, uia::IS_DIALOG]);
}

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
    assert_eq!(
        value(&[(VALUE_VALUE, text("")), (uia::RANGE_VALUE, Value::R8(42.6))]),
        Some(shown("43"))
    );
    assert_eq!(value(&[]), None);
    assert_eq!(
        value(&[
            (uia::CLASS_NAME, text("UIItem")),
            (VALUE_VALUE, text("readme.txt"))
        ]),
        None
    );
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
    assert_eq!(description("", ""), None);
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
    assert_eq!(shortcut(text(""), Value::Absent), None);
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
        Some(PropertyValue::Window(WindowHandle(0x200)))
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
        Some(PropertyValue::Process(Pid(1234)))
    );
}

#[test]
fn a_range_value_is_its_double() {
    assert_eq!(
        one(
            &[(uia::RANGE_VALUE, Value::R8(5.5))],
            PropertyId::RangeValue
        ),
        Some(PropertyValue::Number(Number(5.5)))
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
        Some(PropertyValue::Cell(CellPosition {
            row: 1,
            column: 3,
            table: None
        }))
    );
    assert_eq!(cell(Value::I4(0), Value::Absent), None);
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

#[test]
fn suggestions_are_read_only_for_a_text_field_by_its_controller_for_relation() {
    let field = |has_text, id: &str| {
        element(&[
            (uia::HAS_TEXT, Value::Bool(has_text)),
            (uia::AUTOMATION_ID, text(id)),
        ])
    };
    let mut script = field(true, "");
    script.world().elements(
        el("e"),
        uia::CONTROLLER_FOR,
        Ok::<_, CallError>(vec![el("list")]),
    );
    assert_eq!(
        readings(&mut script, &[PropertyId::Suggestions]),
        [Ok(Some(PropertyValue::Flag(true)))]
    );
    let mut script = field(false, "SearchTextBox");
    script.world().elements(
        el("e"),
        uia::CONTROLLER_FOR,
        Ok::<_, CallError>(Vec::<ObjectId>::new()),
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

#[test]
fn a_property_whose_call_fails_carries_its_failure_and_the_rest_are_read() {
    let mut script = element(&[
        (uia::HAS_TEXT, Value::Bool(true)),
        (uia::AUTOMATION_ID, text("")),
        (uia::NAME, text("Search")),
    ]);
    script.world().elements(
        el("e"),
        uia::CONTROLLER_FOR,
        Err::<Vec<ObjectId>, _>(CallError::Failed(AppFailure::TimedOut)),
    );
    assert_eq!(
        readings(&mut script, &[PropertyId::Suggestions, PropertyId::Name]),
        [Err(AppFailure::TimedOut), Ok(Some(shown("Search")))]
    );
}

#[test]
fn a_call_made_on_what_is_gone_or_refused_fails_the_whole_read() {
    for (error, unread) in [
        (CallError::Gone, Unread::Gone),
        (CallError::Refused, Unread::Refused),
        (CallError::Defect, Unread::Defect),
    ] {
        let mut script = element(&[
            (uia::HAS_TEXT, Value::Bool(true)),
            (uia::AUTOMATION_ID, text("")),
        ]);
        if error == CallError::Defect {
            // No call into an application answers a defect: a cached read
            // of a property its request did not hold is one.
            script.world().not_requested("e", uia::HAS_TEXT);
        } else if error == CallError::Refused {
            // The suggestions' read is the first counted call.
            script.world().refuse_from(0);
        } else {
            let failed = Err::<Vec<ObjectId>, _>(error);
            script
                .world()
                .elements(el("e"), uia::CONTROLLER_FOR, failed);
        }
        assert_eq!(
            read_element(
                &mut script,
                &el("e"),
                Nearest::Known(WINDOW),
                &of_uia(&[PropertyId::Suggestions])
            ),
            Err(unread)
        );
        assert_eq!(CallError::from(unread), error);
    }
}

#[test]
fn a_runtime_id_is_read_live_and_one_that_failed_is_no_identity() {
    let runtime = |answer: Result<verbatim_model::objects::ElementKey, CallError>| {
        let mut script = element(&[]);
        script.world().runtime_id(el("e"), answer);
        read_element(
            &mut script,
            &el("e"),
            Nearest::Known(WINDOW),
            &of_uia(&[PropertyId::RuntimeId]),
        )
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
    assert_eq!(runtime(Err(CallError::Gone)), value(None));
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
        .window(WindowHandle(256), Some(facts("Edit", true)))
        .window(WindowHandle(256), Some(facts("Edit", true)));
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
        .window(WindowHandle(256), None::<WindowFacts>);
    assert_eq!(
        read_element(
            &mut script,
            &el("e"),
            Nearest::Known(WINDOW),
            &of_uia(&[PropertyId::WindowClass])
        ),
        Err(Unread::Gone)
    );
    // One the reader did not read is its own defect, never no class.
    let mut script = element(&[]);
    assert_eq!(
        read_element(
            &mut script,
            &el("e"),
            Nearest::Unread,
            &of_uia(&[PropertyId::WindowClass, PropertyId::WindowShown]),
        ),
        Err(Unread::Defect)
    );
}

#[test]
fn a_parent_automation_id_is_read_from_the_raw_parent() {
    let mut script = element(&[]);
    script.world().walk(
        el("e"),
        TreeStep::Parent,
        &Condition::Raw,
        &[uia::AUTOMATION_ID],
        Ok::<_, CallError>(Some(el("p"))),
    );
    script
        .world()
        .caches("p", uia::AUTOMATION_ID, &text("Shell"));
    assert_eq!(
        readings(&mut script, &[PropertyId::ParentAutomationId]),
        [Ok(Some(shown("Shell")))]
    );
    let mut script = element(&[]);
    script.world().walk(
        el("e"),
        TreeStep::Parent,
        &Condition::Raw,
        &[uia::AUTOMATION_ID],
        Ok::<_, CallError>(Some(el("p"))),
    );
    script.world().caches("p", uia::AUTOMATION_ID, &text(""));
    assert_eq!(
        readings(&mut script, &[PropertyId::ParentAutomationId]),
        [Ok(None)]
    );
    let mut script = element(&[]);
    script.world().walk(
        el("e"),
        TreeStep::Parent,
        &Condition::Raw,
        &[uia::AUTOMATION_ID],
        Ok::<Option<ObjectId>, CallError>(None),
    );
    assert_eq!(
        readings(&mut script, &[PropertyId::ParentAutomationId]),
        [Ok(None)]
    );
}

/// An element read by a reader, its raw parent caching `parent` as its
/// automation id, read for its role and states: its role judged once.
fn suggestion(parent: &str, control: i32) -> Vec<Result<Option<PropertyValue>, AppFailure>> {
    let mut script = element(&[(uia::CONTROL_TYPE, Value::I4(control))]);
    script.world().walk(
        el("e"),
        TreeStep::Parent,
        &Condition::Raw,
        &[uia::AUTOMATION_ID],
        Ok::<_, CallError>(Some(el("p"))),
    );
    script
        .world()
        .caches("p", uia::AUTOMATION_ID, &text(parent));
    let object = Object::Uia(el("e"));
    let set = ReadSet::of(&[PropertyId::Role, PropertyId::States]);
    let reads = read(&mut script, WINDOW, Source::Object(&object, &set)).expect("a read");
    reads.0.into_iter().map(|read| read.value).collect()
}

/// NVDA's `SuggestionListItem`: an element under a suggestions list or a
/// context menu by its raw parent's automation id, in any case, is a list
/// item, whatever its control type; under any other parent it keeps its
/// own role. The event's cache read judges no such rule.
#[test]
fn an_element_in_a_suggestions_list_or_context_menu_is_a_list_item() {
    let item = Ok(Some(PropertyValue::Role(Role::ListItem)));
    assert_eq!(suggestion("SuggestionsList", BUTTON)[0], item);
    assert_eq!(suggestion("contextMenu", BUTTON)[0], item);
    assert_eq!(
        suggestion("ResultsList", BUTTON)[0],
        Ok(Some(PropertyValue::Role(Role::Button)))
    );
    assert_eq!(
        one(&[(uia::CONTROL_TYPE, Value::I4(BUTTON))], PropertyId::Role),
        Some(PropertyValue::Role(Role::Button))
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

#[test]
fn an_elements_own_window_is_its_native_window_and_none_otherwise() {
    let mut script = element(&[(uia::NATIVE_WINDOW, Value::I4(0x300))]);
    assert_eq!(own_window(&mut script, &el("e")), Some(WindowHandle(0x300)));
    let mut script = element(&[(uia::NATIVE_WINDOW, text("0x300"))]);
    assert_eq!(own_window(&mut script, &el("e")), None);
}

/// `set` of MSAA object `o` in `script`, each property's reading in order.
fn msaa(
    script: &mut Scripted,
    set: &[PropertyId],
) -> Vec<Result<Option<PropertyValue>, AppFailure>> {
    let object = Object::Msaa(script.world().object_of(el("o")));
    let set = ReadSet::<NodeRef>::of(set);
    let reads = read(script, WINDOW, Source::Object(&object, &set)).expect("a read");
    reads.0.into_iter().map(|read| read.value).collect()
}

/// The role and the states are each judged beside the other, from one
/// `accRole` and one `accState` call.
#[test]
fn an_msaa_role_and_states_are_read_by_nvdas_tables() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(44)))
        .field(
            el("o"),
            Field::State,
            Ok::<_, CallError>(Value::I4(0x4 | 0x10 | 0x10_0000)),
        )
        .object_ids(el("o"), WHOLE);
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Ok(Some(PropertyValue::Role(Role::CheckBox))),
            Ok(Some(states(&[
                State::Focused,
                State::Checked,
                State::Focusable
            ])))
        ]
    );
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(0)))
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::Absent));
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role]),
        [Ok(Some(PropertyValue::Role(Role::Unknown)))]
    );
}

#[test]
fn a_half_checked_msaa_progress_bar_is_a_busy_indicator() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(48)))
        .field(
            el("o"),
            Field::State,
            Ok::<_, CallError>(Value::I4(0x20 | 0x800)),
        )
        .object_ids(el("o"), WHOLE);
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Ok(Some(PropertyValue::Role(Role::BusyIndicator))),
            Ok(Some(states(&[State::Busy])))
        ]
    );
}

/// NVDA reads a failed `accRole` or `accState` as 0 beside the other
/// (`IAccessibleHandler.calculateNvdaRole`, `calculateNvdaStates`), so each
/// property fails only by its own read.
#[test]
fn a_failed_msaa_state_read_fails_only_the_states() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(44)))
        .field(
            el("o"),
            Field::State,
            Err::<Value, _>(CallError::Failed(AppFailure::TimedOut)),
        );
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Ok(Some(PropertyValue::Role(Role::CheckBox))),
            Err(AppFailure::TimedOut)
        ]
    );
    let mut script = scripted();
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Err::<Value, _>(CallError::Failed(AppFailure::TimedOut)),
        )
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0x10)))
        .object_ids(el("o"), WHOLE);
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Err(AppFailure::TimedOut),
            Ok(Some(states(&[State::Checked])))
        ]
    );
}

#[test]
fn an_msaa_objects_texts_and_location_are_its_fields() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(43)))
        .field(el("o"), Field::Name, Ok::<_, CallError>(text("OK")))
        .field(el("o"), Field::Value, Ok::<_, CallError>(text("")))
        .field(
            el("o"),
            Field::Description,
            Ok::<_, CallError>(Value::Absent),
        )
        .field(el("o"), Field::Shortcut, Ok::<_, CallError>(text("Alt+O")))
        .field(
            el("o"),
            Field::Location,
            Ok::<_, CallError>(Value::I4s(vec![1, 2, 30, 40])),
        );
    assert_eq!(
        msaa(
            &mut script,
            &[
                PropertyId::Name,
                PropertyId::Value,
                PropertyId::Description,
                PropertyId::KeyboardShortcut,
                PropertyId::Rect,
            ]
        ),
        [
            Ok(Some(shown("OK"))),
            Ok(None),
            Ok(None),
            Ok(Some(shown("Alt+O"))),
            Ok(Some(PropertyValue::Rect(Rect {
                left: 1,
                top: 2,
                width: 30,
                height: 40
            })))
        ]
    );
}

/// A text summary, which MSAA has no read of yet, is none, read with no
/// call. A property MSAA reads nothing for at all is never asked of it:
/// the set holds only MSAA's ([`super::Source::Object`]).
#[test]
fn an_msaa_text_summary_has_no_value() {
    let mut script = scripted();
    assert_eq!(msaa(&mut script, &[PropertyId::TextSummary]), [Ok(None)]);
}

#[test]
fn a_tree_view_items_child_count_walks_its_children_by_message() {
    let ids = HeldIds {
        event: Some(MsaaIds {
            window: WINDOW,
            object: -4,
            child: 7,
        }),
        held_child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle(256), Some(facts("SysTreeView32", true)))
        .object_ids(el("o"), ids)
        .message(
            WindowHandle(256),
            IntegerMessage::TreeViewItemOfChild,
            7,
            0,
            Ok::<_, CallError>(100_i64),
        )
        .message(
            WindowHandle(256),
            IntegerMessage::TreeViewNextItem,
            4,
            100,
            Ok::<_, CallError>(101_i64),
        )
        .message(
            WindowHandle(256),
            IntegerMessage::TreeViewNextItem,
            1,
            101,
            Ok::<_, CallError>(102_i64),
        )
        .message(
            WindowHandle(256),
            IntegerMessage::TreeViewNextItem,
            1,
            102,
            Ok::<_, CallError>(0_i64),
        );
    assert_eq!(
        msaa(&mut script, &[PropertyId::ChildCount]),
        [Ok(Some(PropertyValue::Count(2)))]
    );
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle(256), Some(facts("SysListView32", true)))
        .object_ids(el("o"), ids);
    assert_eq!(msaa(&mut script, &[PropertyId::ChildCount]), [Ok(None)]);
    // A class that only holds the tree view's name is not one, as NVDA
    // judges the class normalized.
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle(256), Some(facts("SysTreeView32Ex", true)))
        .object_ids(el("o"), ids);
    assert_eq!(msaa(&mut script, &[PropertyId::ChildCount]), [Ok(None)]);
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle(256), None::<WindowFacts>);
    let object = Object::Msaa(script.world().object_of(el("o")));
    assert_eq!(
        read(
            &mut script,
            WINDOW,
            Source::Object(&object, &ReadSet::of(&[PropertyId::ChildCount]))
        ),
        Err(CallError::Gone)
    );
}

#[test]
fn focus_within_is_a_focused_state_on_the_object_or_an_ancestor() {
    let whole = HeldIds {
        event: None,
        held_child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
        .object_ids(el("o"), whole)
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("p"))))
        .field(el("p"), Field::State, Ok::<_, CallError>(Value::I4(0x4)));
    assert_eq!(
        msaa(&mut script, &[PropertyId::FocusedWithin]),
        [Ok(Some(PropertyValue::Flag(true)))]
    );
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::Absent))
        .object_ids(el("o"), whole)
        .object_parent(el("o"), Ok::<Option<ObjectId>, CallError>(None));
    assert_eq!(
        msaa(&mut script, &[PropertyId::FocusedWithin]),
        [Ok(Some(PropertyValue::Flag(false)))]
    );
    // A simple child goes up to its object at child 0, with no call.
    let simple = HeldIds {
        event: None,
        held_child: 3,
    };
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
        .object_ids(el("o"), simple)
        .object_child(el("o"), 0, el("p"))
        .field(el("p"), Field::State, Ok::<_, CallError>(Value::I4(0x4)));
    assert_eq!(
        msaa(&mut script, &[PropertyId::FocusedWithin]),
        [Ok(Some(PropertyValue::Flag(true)))]
    );
}

#[test]
fn an_msaa_objects_address_and_window_facts_need_no_field() {
    let ids = HeldIds {
        event: None,
        held_child: 3,
    };
    let mut script = scripted();
    script
        .world()
        .object_ids(el("o"), ids)
        .window(WindowHandle(256), Some(facts("Button", false)))
        .window(WindowHandle(256), Some(facts("Button", false)));
    assert_eq!(
        msaa(
            &mut script,
            &[
                PropertyId::MsaaAddress,
                PropertyId::NativeWindow,
                PropertyId::Process,
                PropertyId::ClassName,
            ]
        ),
        // The common properties first, then MSAA's own.
        [
            Ok(Some(PropertyValue::Window(WINDOW))),
            Ok(Some(PropertyValue::Process(Pid(9000)))),
            Ok(Some(shown("Button"))),
            Ok(Some(PropertyValue::MsaaAddress(ids))),
        ]
    );
}

/// A window gone fails a read of its facts, never reading as one with no
/// class or process.
#[test]
fn a_window_gone_fails_a_read_of_its_facts() {
    for id in [
        PropertyId::WindowClass,
        PropertyId::WindowShown,
        PropertyId::Process,
    ] {
        let set = WindowSet::of(&of_msaa(&[id])).expect("the window's facts");
        let mut script = scripted();
        script
            .world()
            .window(WindowHandle(256), None::<WindowFacts>);
        assert_eq!(
            read::<Apis>(&mut script, WINDOW, Source::Window(&set)),
            Err(CallError::Gone),
            "{id:?}"
        );
    }
}

#[test]
fn a_window_set_is_only_of_the_windows_own_facts() {
    assert!(WindowSet::of(&of_msaa(&[PropertyId::Name])).is_none());
    let set = WindowSet::of(&of_msaa(&[
        PropertyId::NativeWindow,
        PropertyId::WindowShown,
        PropertyId::MsaaAddress,
    ]))
    .expect("the window's facts");
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle(256), Some(facts("Button", false)));
    let reads = read::<Apis>(&mut script, WINDOW, Source::Window(&set)).expect("a read");
    assert_eq!(
        reads
            .0
            .into_iter()
            .map(|read| read.value)
            .collect::<Vec<_>>(),
        [
            Ok(Some(PropertyValue::Window(WINDOW))),
            Ok(Some(PropertyValue::Flag(false))),
            Ok(Some(PropertyValue::MsaaAddress(HeldIds {
                event: Some(MsaaIds {
                    window: WINDOW,
                    object: -4,
                    child: 0
                }),
                held_child: 0
            }))),
        ]
    );
}

/// A property's cache holds what its rule reads: a value from a selection,
/// which asks the role rule, caches the role rule's reads, and the states
/// rule, which asks it too, holds them all.
#[test]
fn a_propertys_cache_holds_what_its_rule_reads() {
    let cache = super::cache_for(&of_uia(&[PropertyId::ValueFromSelection]));
    for read in super::ROLE {
        assert!(cache.contains(read), "{read} in {cache:?}");
        assert!(super::STATES.contains(read), "{read} in the states rule's");
    }
}

/// The ids of an object held at child 0.
const WHOLE: HeldIds = HeldIds {
    event: None,
    held_child: 0,
};

/// NVDA's edit field in a combo box (`NVDAObjects/IAccessible/__init__.py`
/// 962 to 970): an edit whose parent, or whose parent window's parent, is
/// a combo box with a name has none of its own; under an unnamed combo box,
/// or one named only white space, it keeps its own.
#[test]
fn the_edit_of_a_named_combo_box_has_no_name() {
    let edit = |script: &mut Scripted| {
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(42)))
            .object_ids(el("o"), WHOLE)
            .object_address(el("o"), None::<MsaaIds>);
    };
    let combo = |script: &mut Scripted, name: &str| {
        script
            .world()
            .field(el("c"), Field::Role, Ok::<_, CallError>(Value::I4(46)))
            .field(el("c"), Field::Name, Ok::<_, CallError>(text(name)));
    };
    // Directly under the combo box.
    let mut script = scripted();
    edit(&mut script);
    script
        .world()
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("c"))))
        .object_window(el("c"), Ok::<_, CallError>(WINDOW));
    combo(&mut script, "File name:");
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
    // Through its window's object.
    let mut script = scripted();
    edit(&mut script);
    let window_object = MsaaIds {
        window: WINDOW,
        object: 0,
        child: 0,
    };
    script
        .world()
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("w"))))
        .object_window(el("w"), Ok::<_, CallError>(WINDOW))
        .field(el("w"), Field::Role, Ok::<_, CallError>(Value::I4(9)))
        .object_ids(el("w"), WHOLE)
        .object_address(el("w"), Some(window_object))
        .field(el("w"), Field::Role, Ok::<_, CallError>(Value::I4(9)))
        .ancestor(WindowHandle(256), Ancestor::Parent, Some(WindowHandle(300)))
        .desktop(Some(WindowHandle(1)))
        .object(
            MsaaIds {
                window: WindowHandle(300),
                object: -4,
                child: 0,
            },
            Ok::<_, CallError>(el("c")),
        );
    combo(&mut script, "File name:");
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
    // Under a combo box named only white space, its own name.
    let mut script = scripted();
    edit(&mut script);
    script
        .world()
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("c"))))
        .object_window(el("c"), Ok::<_, CallError>(WINDOW));
    combo(&mut script, " ");
    script
        .world()
        .field(el("o"), Field::Name, Ok::<_, CallError>(text("Search")));
    assert_eq!(
        msaa(&mut script, &[PropertyId::Name]),
        [Ok(Some(shown("Search")))]
    );
    // A name of white space alone is none.
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(43)))
        .field(el("o"), Field::Name, Ok::<_, CallError>(text(" \t")));
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
}

/// NVDA's "multi line" on a standard edit (`NVDAObjects/window/edit.py`
/// 1030 to 1034): the client object at child 0 of each edit class, by
/// `ES_MULTILINE`; another object of the window, another class, or a
/// single-line style gets none.
#[test]
fn a_multi_line_edit_window_gives_its_client_the_multi_line_state() {
    let client = HeldIds {
        event: Some(MsaaIds {
            window: WINDOW,
            object: -4,
            child: 0,
        }),
        held_child: 0,
    };
    let styled = |class: &str, style: u32| {
        let mut facts = facts(class, false);
        facts.style = crate::platform::Style(style);
        Some(facts)
    };
    for (class, style, ids, multiline) in [
        ("Edit", 0x4, client, true),
        ("RichEdit", 0x4, client, true),
        ("RichEdit20W", 0x4, client, true),
        ("REComboBox20W", 0x4, client, true),
        ("RICHEDIT50W", 0x4, client, true),
        ("WindowsForms10.EDIT.app.0.1", 0x4, client, true),
        ("Edit", 0, client, false),
        ("Button", 0x4, client, false),
        ("Edit", 0x4, WHOLE, false),
    ] {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(42)))
            .object_ids(el("o"), ids);
        if ids == client {
            script
                .world()
                .window(WindowHandle(256), styled(class, style));
        }
        let expected = if multiline {
            states(&[State::Multiline])
        } else {
            states(&[])
        };
        assert_eq!(
            msaa(&mut script, &[PropertyId::States]),
            [Ok(Some(expected))],
            "{class} {style}"
        );
    }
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
                    Access::Plain,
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

/// NVDA's UI Automation `ProgressBar` (`NVDAObjects/UIA/__init__.py` 2933 to
/// 2952): its range value as a percentage of its range, rounded half to
/// even as Python's `round`, then "%"; with no range the raw value; with no
/// range value the `Value` pattern's text.
#[test]
fn a_progress_bars_value_is_its_range_as_a_percentage() {
    let bar = |range: Value, low: Value, high: Value| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(uia::PROGRESS_BAR_TYPE)),
                (VALUE_VALUE, text("busy")),
                (uia::RANGE_VALUE, range),
                (uia::RANGE_MINIMUM, low),
                (uia::RANGE_MAXIMUM, high),
            ],
            PropertyId::Value,
        )
    };
    let r = Value::R8;
    assert_eq!(bar(r(45.0), r(0.0), r(100.0)), Some(shown("45%")));
    assert_eq!(bar(r(1.0), r(0.0), r(8.0)), Some(shown("12%")));
    assert_eq!(bar(r(2.5), r(0.0), r(100.0)), Some(shown("2%")));
    assert_eq!(bar(r(3.5), r(0.0), r(100.0)), Some(shown("4%")));
    assert_eq!(bar(r(7.0), r(5.0), r(5.0)), Some(shown("7%")));
    assert_eq!(bar(Value::Absent, r(0.0), r(100.0)), Some(shown("busy")));
}

/// NVDA's `TreeViewItem` (`NVDAObjects/IAccessible/sysTreeView32.py` 47,
/// 48, 84 and 85), chosen for an outline item or menu item in a
/// `SysTreeView32` window: a tree item with no value. An outline item
/// elsewhere, NVDA's `OutlineItem` (`NVDAObjects/IAccessible/__init__.py`
/// 2437 to 2443), drops a value that is a whole number and keeps another.
#[test]
fn a_tree_views_item_has_no_value_and_an_outline_items_number_is_dropped() {
    let read = |class: &str, role: i32, value: &str| {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)))
            .window(WindowHandle(256), Some(facts(class, false)));
        let tree = class == "SysTreeView32" && matches!(role, 36 | 12);
        if tree {
            script
                .world()
                .window(WindowHandle(256), Some(facts(class, false)));
        } else {
            script
                .world()
                .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
                .window(WindowHandle(256), Some(facts(class, false)))
                .field(el("o"), Field::Value, Ok::<_, CallError>(text(value)));
        }
        msaa(&mut script, &[PropertyId::Role, PropertyId::Value])
    };
    let role = |role| Ok(Some(PropertyValue::Role(role)));
    assert_eq!(
        read("SysTreeView32", 36, "2"),
        [role(Role::TreeItem), Ok(None)]
    );
    assert_eq!(
        read("SysTreeView32", 12, "Fruit"),
        [role(Role::TreeItem), Ok(None)]
    );
    assert_eq!(read("Other", 36, " 2 "), [role(Role::TreeItem), Ok(None)]);
    assert_eq!(
        read("Other", 36, "two"),
        [role(Role::TreeItem), Ok(Some(shown("two")))]
    );
}

/// An MSAA item's place, by the class NVDA's `_staticMap` gives it
/// (`NVDAObjects/IAccessible/__init__.py` 2862 to 2886): a list view's item
/// is its child id of the list's `LVM_GETITEMCOUNT`
/// (`NVDAObjects/IAccessible/sysListView32.py` 463 to 466); a tree view's
/// item has its `accValue` as its level and its siblings counted by
/// `TVM_GETNEXTITEM` (`NVDAObjects/IAccessible/sysTreeView32.py` 189 to
/// 214), its item mapped from the child id or, before comctl 6, the child
/// id itself; anything else, a list view's scroll bar included, has none.
#[test]
fn a_list_views_and_a_tree_views_item_have_their_place_and_nothing_else_does() {
    const PLACE: [PropertyId; 3] = [
        PropertyId::PositionInSet,
        PropertyId::SetSize,
        PropertyId::Level,
    ];
    let at = |child| HeldIds {
        event: Some(MsaaIds {
            window: WINDOW,
            object: -4,
            child,
        }),
        held_child: child,
    };
    let count = |n: u32| Ok(Some(PropertyValue::Count(n)));
    // The desktop's third icon of five.
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(34)))
        .window(WindowHandle(256), Some(facts("SysListView32", true)))
        .object_ids(el("o"), at(3))
        .message(
            WindowHandle(256),
            IntegerMessage::ListViewItemCount,
            0,
            0,
            Ok::<_, CallError>(5_i64),
        );
    assert_eq!(msaa(&mut script, &PLACE), [count(3), count(5), Ok(None)]);
    assert!(script.world().done(), "{script:?}");
    // The second of three items at level 2, its item mapped.
    let tree = |mapped: i64| {
        let item = if mapped == 0 { 7 } else { mapped };
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(36)))
            .window(WindowHandle(256), Some(facts("SysTreeView32", true)))
            .window(WindowHandle(256), Some(facts("SysTreeView32", true)))
            .object_ids(el("o"), at(7))
            .field(el("o"), Field::Value, Ok::<_, CallError>(text("2")))
            .object_ids(el("o"), at(7))
            .message(
                WindowHandle(256),
                IntegerMessage::TreeViewItemOfChild,
                7,
                0,
                Ok::<_, CallError>(mapped),
            )
            .message(
                WindowHandle(256),
                IntegerMessage::TreeViewNextItem,
                2,
                item,
                Ok::<_, CallError>(90_i64),
            )
            .message(
                WindowHandle(256),
                IntegerMessage::TreeViewNextItem,
                2,
                90,
                Ok::<_, CallError>(0_i64),
            )
            .message(
                WindowHandle(256),
                IntegerMessage::TreeViewNextItem,
                1,
                item,
                Ok::<_, CallError>(110_i64),
            )
            .message(
                WindowHandle(256),
                IntegerMessage::TreeViewNextItem,
                1,
                110,
                Ok::<_, CallError>(0_i64),
            );
        let place = msaa(&mut script, &PLACE);
        assert!(script.world().done(), "{script:?}");
        place
    };
    assert_eq!(tree(100), [count(2), count(3), count(2)]);
    // A tree view before comctl 6 maps nothing: the child id is its item.
    assert_eq!(tree(0), [count(2), count(3), count(2)]);
    // A list view's scroll bar, and a plain list box's item, have none.
    for (class, role) in [("SysListView32", 3), ("ListBox", 34)] {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)))
            .window(WindowHandle(256), Some(facts(class, true)));
        assert_eq!(msaa(&mut script, &PLACE), [Ok(None), Ok(None), Ok(None)]);
        assert!(script.world().done(), "{script:?}");
    }
}

/// A list's shortcut is read only of a list, its role read first in the
/// same read, as an entered ancestor's speech says no other's
/// (`docs/design/live-focus.md`, section 13.6): UI Automation's from its
/// cache, MSAA's by one `accKeyboardShortcut` call made only for a list.
#[test]
fn a_lists_shortcut_is_read_only_of_a_list() {
    let shortcut = |control: i32| {
        let values = [
            (uia::CONTROL_TYPE, Value::I4(control)),
            (ACCESS_KEY, text("Alt+L")),
            (ACCELERATOR_KEY, Value::Absent),
        ];
        one(&values, PropertyId::ListShortcut)
    };
    assert_eq!(shortcut(LIST), Some(shown("Alt+L")));
    assert_eq!(shortcut(BUTTON), None);
    let msaa_shortcut = |role: i32, calls: &[(Field, Value)]| {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)));
        script
            .world()
            .field(el("o"), Field::State, Ok::<_, CallError>(Value::Absent));
        for (field, value) in calls {
            script
                .world()
                .field(el("o"), *field, Ok::<_, CallError>(value.clone()));
        }
        let read = msaa(&mut script, &[PropertyId::ListShortcut]);
        assert!(
            script.world().done(),
            "every scripted call made: {script:?}"
        );
        read
    };
    // ROLE_SYSTEM_LIST and ROLE_SYSTEM_PUSHBUTTON.
    let list = msaa_shortcut(0x21, &[(Field::Shortcut, text("Alt+L"))]);
    assert_eq!(list, [Ok(Some(shown("Alt+L")))]);
    assert_eq!(msaa_shortcut(0x2B, &[]), [Ok(None)]);
}

/// A generic client's child count is read only of a client object whose
/// MSAA role is client, its address and role read first, as NVDA reads
/// `childCount` to class it (`ContentGenericClient`,
/// `NVDAObjects/IAccessible/__init__.py` 760 to 777); a negative count is
/// none, as NVDA's `max(accChildCount, 0)` (1191).
#[test]
fn a_generic_clients_child_count_is_read_only_of_a_client() {
    let at = |object: i32| HeldIds {
        event: Some(MsaaIds {
            window: WINDOW,
            object,
            child: 0,
        }),
        held_child: 0,
    };
    let count = |ids: Option<HeldIds>, role: i32, count: Option<i32>| {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)));
        if let Some(ids) = ids {
            script.world().object_ids(el("o"), ids);
        }
        if let Some(count) = count {
            script
                .world()
                .object_child_count(el("o"), Ok::<_, CallError>(count));
        }
        let read = msaa(&mut script, &[PropertyId::ClientChildCount]);
        assert!(
            script.world().done(),
            "every scripted call made: {script:?}"
        );
        read
    };
    // ROLE_SYSTEM_CLIENT, and ROLE_SYSTEM_DIALOG, whose ids are not read.
    let client = Some(at(-4));
    assert_eq!(
        count(client, 10, Some(0)),
        [Ok(Some(PropertyValue::Count(0)))]
    );
    assert_eq!(
        count(client, 10, Some(3)),
        [Ok(Some(PropertyValue::Count(3)))]
    );
    assert_eq!(
        count(client, 10, Some(-1)),
        [Ok(Some(PropertyValue::Count(0)))]
    );
    assert_eq!(count(None, 18, None), [Ok(None)]);
    // The window's own object is no client.
    assert_eq!(count(Some(at(0)), 10, None), [Ok(None)]);
}
