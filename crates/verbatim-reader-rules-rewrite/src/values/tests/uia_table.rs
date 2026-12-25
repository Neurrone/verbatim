//! What each value costs when one property it is read from fails, the others
//! answering something that would be heard: the expected column is what NVDA
//! makes of that failure alone, its line in `NVDAObjects/UIA/__init__.py`
//! beside it. The role and the states have theirs in `uia_failures`.

use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::{CellPosition, State, TableCounts};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::object::ObjectId;

use super::{
    ACCELERATOR_KEY, ACCESS_KEY, BUTTON, COMBO_BOX, GRID_COLUMN_COUNT, GRID_ITEM_COLUMN,
    GRID_ITEM_ROW, GRID_ROW_COUNT, IS_CONTENT_ELEMENT, IS_CONTROL_ELEMENT, LIST, POSITION_IN_SET,
    PROCESS_ID, by_worker, cache_for, element, of_uia, shown, states, text,
};
use crate::platform::{Access, CallError, Value};
use crate::scripted::{Scripted, el, uia_gone};
use crate::values::uia;

/// What is read when a property fails.
#[derive(Clone, Debug, PartialEq)]
enum Is {
    /// The value fails: NVDA catches nothing, or has nothing else to read.
    Failed,
    /// This, whether the property is taken as unset or the value falls to its
    /// next source.
    Read(Option<PropertyValue>),
}

/// A value read of a control: the property read, what the control's cache
/// holds, the value read whole, and the value with each property failing that
/// costs something. Every other property its cache holds costs nothing.
struct Row {
    of: PropertyId,
    holds: Vec<(UiaPropertyId, Value)>,
    whole: Is,
    costs: Vec<(UiaPropertyId, Is)>,
}

fn row(
    of: PropertyId,
    holds: &[(UiaPropertyId, Value)],
    whole: Is,
    costs: &[(UiaPropertyId, Is)],
) -> Row {
    Row {
        of,
        holds: holds.to_vec(),
        whole,
        costs: costs.to_vec(),
    }
}

fn says(value: &str) -> Is {
    Is::Read(Some(shown(value)))
}

const fn flag(is: bool) -> Is {
    Is::Read(Some(PropertyValue::Flag(is)))
}

fn count(count: u32) -> Is {
    Is::Read(Some(PropertyValue::Count(count)))
}

/// The values a control's text, shortcut, place and window are read from.
fn texts() -> Vec<Row> {
    use Is::Failed;
    let yes = || Value::Bool(true);
    let described = [
        (uia::FULL_DESCRIPTION, text("In full")),
        (uia::HELP_TEXT, text("Opens settings")),
    ];
    let helped = [(uia::HELP_TEXT, text("Opens settings"))];
    let keys = [(ACCESS_KEY, text("Alt+L")), (ACCELERATOR_KEY, text("F2"))];
    let list = [(uia::CONTROL_TYPE, Value::I4(LIST)), keys[0].clone()];
    let field = [(uia::HAS_TEXT, yes()), (uia::AUTOMATION_ID, text("Box"))];
    let search = [
        (uia::HAS_TEXT, Value::Bool(false)),
        (uia::AUTOMATION_ID, text("SearchTextBox")),
    ];
    let content = [(IS_CONTENT_ELEMENT, yes()), (IS_CONTROL_ELEMENT, yes())];
    let help_kept = says("Opens settings");
    vec![
        // 1883 to 1887.
        row(
            PropertyId::Name,
            &[(uia::NAME, text("Save"))],
            says("Save"),
            &[(uia::NAME, Failed)],
        ),
        // 1919 to 1932.
        row(
            PropertyId::Description,
            &described,
            says("In full"),
            &[(uia::FULL_DESCRIPTION, help_kept.clone())],
        ),
        row(
            PropertyId::Description,
            &helped,
            help_kept,
            &[(uia::HELP_TEXT, Failed)],
        ),
        // 1934 to 1949.
        row(
            PropertyId::KeyboardShortcut,
            &keys,
            says("Alt+L  F2"),
            &[(ACCESS_KEY, Failed), (ACCELERATOR_KEY, Failed)],
        ),
        row(
            PropertyId::ListShortcut,
            &list,
            says("Alt+L"),
            &[
                (ACCESS_KEY, Failed),
                (ACCELERATOR_KEY, Failed),
                (uia::CONTROL_TYPE, Failed),
                (uia::CLASS_NAME, Failed),
            ],
        ),
        // 2417 to 2432, each caught, and its value none.
        row(
            PropertyId::PositionInSet,
            &[(POSITION_IN_SET, Value::I4(3))],
            count(3),
            &[(POSITION_IN_SET, Failed)],
        ),
        row(
            PropertyId::SetSize,
            &[(uia::SIZE_OF_SET, Value::I4(5))],
            count(5),
            &[(uia::SIZE_OF_SET, Failed)],
        ),
        row(
            PropertyId::Level,
            &[(uia::LEVEL, Value::I4(2))],
            count(2),
            &[(uia::LEVEL, Failed)],
        ),
        // 1596.
        row(
            PropertyId::NativeWindow,
            &[(uia::NATIVE_WINDOW, Value::I4(256))],
            Is::Read(Some(PropertyValue::Window(super::WINDOW))),
            &[(uia::NATIVE_WINDOW, Failed)],
        ),
        row(
            PropertyId::Process,
            &[(PROCESS_ID, Value::I4(9000))],
            Is::Read(Some(PropertyValue::Process(
                verbatim_model::Pid::of::<9000>(),
            ))),
            &[(PROCESS_ID, Failed)],
        ),
        // 2121 to 2128.
        row(
            PropertyId::IsContent,
            &content,
            flag(true),
            &[(IS_CONTENT_ELEMENT, Failed), (IS_CONTROL_ELEMENT, Failed)],
        ),
        // 1417 and 1866 to 1871: an id that failed is empty.
        row(
            PropertyId::Suggestions,
            &field,
            flag(true),
            &[(uia::HAS_TEXT, Is::Read(None))],
        ),
        row(
            PropertyId::Suggestions,
            &search,
            flag(true),
            &[(uia::AUTOMATION_ID, Is::Read(None))],
        ),
    ]
}

/// The values a control's value and its table's numbers are read from.
fn values() -> Vec<Row> {
    use Is::Failed;
    let of_type = |kind| (uia::CONTROL_TYPE, Value::I4(kind));
    let five = (uia::VALUE, text("5"));
    let has_pattern = |has| (uia::IS_VALUE_PATTERN_AVAILABLE, Value::Bool(has));
    let slider = [of_type(50015), (uia::RANGE_VALUE, Value::R8(50.0))];
    let bar = [
        of_type(uia::PROGRESS_BAR_TYPE),
        (uia::VALUE, text("busy")),
        (uia::RANGE_VALUE, Value::R8(5.0)),
        (uia::RANGE_MINIMUM, Value::R8(0.0)),
        (uia::RANGE_MAXIMUM, Value::R8(10.0)),
    ];
    let combo = [of_type(COMBO_BOX), has_pattern(false), five.clone()];
    let written = [of_type(COMBO_BOX), has_pattern(true), five.clone()];
    let made = [(uia::CLASS_NAME, Failed), (uia::CONTROL_TYPE, Failed)];
    let with = |more: &[(UiaPropertyId, Is)]| [&made[..], more].concat();
    let cell = [
        (GRID_ITEM_ROW, Value::I4(1)),
        (GRID_ITEM_COLUMN, Value::I4(2)),
    ];
    let table = [
        (GRID_ROW_COUNT, Value::I4(4)),
        (GRID_COLUMN_COUNT, Value::I4(6)),
    ];
    let half = Number::finite(0.5).expect("finite");
    vec![
        // 2358 to 2375, and 1222 and 1223: the range is asked only without the
        // value, and a failed one fails nothing beside a value.
        row(
            PropertyId::Value,
            &[of_type(BUTTON), five, (uia::RANGE_VALUE, Value::R8(7.0))],
            says("5"),
            &with(&[(uia::VALUE, Failed)]),
        ),
        row(
            PropertyId::Value,
            &slider,
            says("50"),
            &with(&[(uia::VALUE, Failed), (uia::RANGE_VALUE, Failed)]),
        ),
        // 2939 to 2952.
        row(
            PropertyId::Value,
            &bar,
            says("50%"),
            &with(&[
                (uia::RANGE_VALUE, Failed),
                (uia::RANGE_MINIMUM, Failed),
                (uia::RANGE_MAXIMUM, Failed),
            ]),
        ),
        // 1377 to 1402: a pattern whose read failed is taken as there, so the
        // ordinary value is read.
        row(
            PropertyId::Value,
            &combo,
            says("Second"),
            &with(&[(uia::IS_VALUE_PATTERN_AVAILABLE, says("5"))]),
        ),
        row(
            PropertyId::Value,
            &written,
            says("5"),
            &with(&[(uia::VALUE, Failed)]),
        ),
        row(
            PropertyId::ValueFromSelection,
            &combo,
            flag(true),
            &with(&[(uia::IS_VALUE_PATTERN_AVAILABLE, flag(false))]),
        ),
        row(
            PropertyId::RangeValue,
            &[(uia::RANGE_VALUE, Value::R8(0.5))],
            Is::Read(Some(PropertyValue::Number(half))),
            &[(uia::RANGE_VALUE, Failed)],
        ),
        // 2245 to 2320.
        row(
            PropertyId::Cell,
            &cell,
            Is::Read(Some(PropertyValue::Cell(CellPosition {
                row: 2,
                column: 3,
            }))),
            &[(GRID_ITEM_ROW, Failed), (GRID_ITEM_COLUMN, Failed)],
        ),
        row(
            PropertyId::TableCounts,
            &table,
            Is::Read(Some(PropertyValue::TableCounts(TableCounts {
                rows: 4,
                columns: 6,
            }))),
            &[(GRID_ROW_COUNT, Failed), (GRID_COLUMN_COUNT, Failed)],
        ),
    ]
}

/// The control of `row`, with the calls that read `expected`: its first
/// selected element, named "Second", or its open suggestions.
fn control(row: &Row, expected: &Is) -> Scripted {
    let mut script = element(&[]);
    for property in cache_for(&of_uia(&[row.of])) {
        script.world().caches("e", property, &Value::Absent);
    }
    for (property, value) in &row.holds {
        script.world().caches("e", *property, value);
    }
    let one = Ok::<_, CallError>(vec![el("first")]);
    if *expected == says("Second") {
        let second = Ok::<_, CallError>(text("Second"));
        script
            .world()
            .elements(el("e"), uia::SELECTED_ITEMS, one)
            .current(el("first"), uia::NAME, Access::DefaultIfLacking, second);
    } else if row.of == PropertyId::Suggestions && *expected == flag(true) {
        let one = one.map(Some);
        script
            .world()
            .cached_elements(el("e"), uia::CONTROLLER_FOR, one);
    }
    script
}

fn value_of(script: &mut Scripted, of: PropertyId) -> Is {
    let [read] = by_worker(script, &[of])
        .expect("a read")
        .0
        .try_into()
        .expect("one property");
    read.value.map_or(Is::Failed, Is::Read)
}

#[test]
fn each_property_failing_costs_its_value_what_it_costs_in_nvda() {
    let mut wrong = Vec::new();
    for row in texts().into_iter().chain(values()) {
        let mut judge = |failing: Option<UiaPropertyId>, expected: &Is| {
            let mut script = control(&row, expected);
            if let Some(failing) = failing {
                script.world().cached_gone_if_read("e", failing);
            }
            let read = value_of(&mut script, row.of);
            if read != *expected {
                wrong.push(format!(
                    "{:?}, {failing:?} failing: {read:?}, not {expected:?}",
                    row.of
                ));
            }
        };
        judge(None, &row.whole);
        for failing in cache_for(&of_uia(&[row.of])) {
            let cost = row.costs.iter().find(|(property, _)| *property == failing);
            judge(Some(failing), cost.map_or(&row.whole, |(_, cost)| cost));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// NVDA answers no value when a call for the selected element fails, one that
/// has gone included (2762 to 2766), and the rest is read all the same.
#[test]
fn a_selected_element_that_cannot_be_read_is_no_value() {
    let set = [PropertyId::Name, PropertyId::Value];
    let read = |selected: Result<Vec<ObjectId>, CallError>| {
        let mut script = element(&[
            (uia::NAME, text("Size")),
            (uia::CONTROL_TYPE, Value::I4(COMBO_BOX)),
        ]);
        for property in cache_for(&of_uia(&set)) {
            if ![uia::NAME, uia::CONTROL_TYPE].contains(&property) {
                script.world().caches("e", property, &Value::Absent);
            }
        }
        if selected.is_ok() {
            let gone = Err::<Value, _>(uia_gone());
            script
                .world()
                .current(el("first"), uia::NAME, Access::DefaultIfLacking, gone);
        }
        script
            .world()
            .elements(el("e"), uia::SELECTED_ITEMS, selected);
        let read = by_worker(&mut script, &set).expect("a read").0;
        read.into_iter().map(|read| read.value).collect::<Vec<_>>()
    };
    let expected = [Ok(Some(shown("Size"))), Ok(None)];
    assert_eq!(read(Ok(vec![el("first")])), expected);
    assert_eq!(read(Err(uia_gone())), expected);
}

/// A value read beside the states: the failure of one costs the other nothing.
#[test]
fn a_failed_value_leaves_the_states() {
    let mut script = element(&[(uia::HAS_KEYBOARD_FOCUS, Value::Bool(true))]);
    let set = [PropertyId::Value, PropertyId::States];
    for property in [uia::RANGE_VALUE, uia::RANGE_MINIMUM, uia::RANGE_MAXIMUM] {
        script.world().caches("e", property, &Value::Absent);
    }
    script.world().cached_gone("e", uia::VALUE);
    let read = by_worker(&mut script, &set).expect("a read").0;
    let [value, now] = read.try_into().expect("two properties");
    assert!(value.value.is_err());
    assert_eq!(now.value, Ok(Some(states(&[State::Focused]))));
}
