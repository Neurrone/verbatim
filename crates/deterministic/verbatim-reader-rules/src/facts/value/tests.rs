//! Tests of the fact's reads.

use crate::platform::{Access, CallError, Field, TextField, Value};
use crate::scripted::{el, scripted};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{
    COMBO_BOX, IS_VALUE_PATTERN_AVAILABLE, LIST, VALUE, WINDOW, by_program, element, facts, one,
    readings, shown, text,
};
use crate::values::{ControlReads, Told, uia};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::program::{Shape, StepRead};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::raw::{Raw, RawAnswer};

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
            .window(WindowHandle::of::<256>(), Some(facts(class, false)));
        let tree = class == "SysTreeView32" && matches!(role, role::OUTLINEITEM | role::MENUITEM);
        if tree {
            script
                .world()
                .window(WindowHandle::of::<256>(), Some(facts(class, false)));
        } else {
            script
                .world()
                .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
                .window(WindowHandle::of::<256>(), Some(facts(class, false)))
                .field(
                    el("o"),
                    Field::Text(TextField::Value),
                    Ok::<_, CallError>(text(value)),
                );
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
    assert_eq!(
        read("Other", role::OUTLINEITEM, " 2 "),
        [role(Role::TreeItem), Ok(None)]
    );
    assert_eq!(
        read("Other", role::OUTLINEITEM, "two"),
        [role(Role::TreeItem), Ok(Some(shown("two")))]
    );
}

/// So is the name of the item selected in a combo box with no `Value` pattern,
/// none where no item is.
#[test]
fn a_combo_boxs_selected_name_is_asked_by_one_program() {
    let read = |name| {
        let values = [
            (uia::CONTROL_TYPE, Value::I4(COMBO_BOX)),
            (IS_VALUE_PATTERN_AVAILABLE, Value::Bool(false)),
        ];
        let told = Ok(StepRead::Selected(Ok(name)));
        by_program(&values, (Shape::Selected, told), |_| (), PropertyId::Value)
    };
    let raw = |vt, v| Raw::Variant(Box::new(RawAnswer { vt, v }));
    let dark = raw(8, Raw::Str("Dark".into()));
    assert_eq!(read(Ok(dark)), (Some(shown("Dark")), 1));
    assert_eq!(read(Ok(raw(11, Raw::Bool(false)))), (None, 1));
    assert_eq!(read(Err(-7)), (None, 1));
}

/// What the program that found a combo box in a text told of its selected item is
/// taken with no call.
#[test]
fn a_combo_box_a_program_found_has_the_name_the_program_told() {
    let mut script = element(&[
        (uia::CONTROL_TYPE, Value::I4(COMBO_BOX)),
        (IS_VALUE_PATTERN_AVAILABLE, Value::Bool(false)),
    ]);
    let mut reads = ControlReads::new(&ReadSet::<NodeRef>::of(&[PropertyId::Value]));
    let name = Raw::Variant(Box::new(RawAnswer {
        vt: 8,
        v: Raw::Str("Dark".into()),
    }));
    let told = Told {
        read_only: None,
        selected: Some(name),
    };
    let read = reads.read(&mut script, &el("e"), WINDOW, told);
    let value = read.expect("a read").0.remove(0).value;
    assert_eq!(value, Ok(Some(shown("Dark"))));
    assert_eq!(script.take_counts().uia, 0);
}

#[test]
fn a_value_is_the_value_patterns_else_the_range_rounded_and_none_for_explorers_items() {
    let value = |values: &[(UiaPropertyId, Value)]| {
        let mut all = vec![(VALUE, Value::Absent), (uia::RANGE_VALUE, Value::Absent)];
        all.extend_from_slice(values);
        one(&all, PropertyId::Value)
    };
    assert_eq!(value(&[(VALUE, text("50%"))]), Some(shown("50%")));
    let range = (uia::RANGE_VALUE, Value::R8(42.6));
    assert_eq!(value(std::slice::from_ref(&range)), Some(shown("43")));
    // An empty value is one, which NVDA's `is not None` finds
    // (`NVDAObjects/UIA/__init__.py` 2371), so the range is not said.
    assert_eq!(value(&[(VALUE, text("")), range]), Some(shown("")));
    assert_eq!(value(&[]), None);
    assert_eq!(value(&[(VALUE, text(""))]), Some(shown("")));
    assert_eq!(
        value(&[
            (uia::CLASS_NAME, text("UIItem")),
            (VALUE, text("readme.txt"))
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
            (VALUE, Value::Absent),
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
    // Python's `round` takes a half to the even number.
    for (range, value) in [(-0.4, "0"), (2.5, "2"), (3.5, "4")] {
        assert_eq!(slider(range), [Ok(Some(shown(value))), name.clone()]);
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
            (VALUE, text("typed")),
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

/// NVDA's UI Automation `ProgressBar` (`NVDAObjects/UIA/__init__.py` 2933 to
/// 2952): its range value as a percentage of its range, rounded half to
/// even as Python's `round`, then "%"; with no range the raw value; with no
/// range value the `Value` pattern's text.
#[test]
fn a_progress_bars_value_is_its_range_as_a_percentage() {
    let bar = |range: Value, low: Value, high: Value| {
        one(
            &[
                (
                    uia::CONTROL_TYPE,
                    Value::I4(uia::control_type::PROGRESS_BAR),
                ),
                (VALUE, text("busy")),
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
    // A bound not given is UI Automation's default, 0, which NVDA reads
    // (2941 and 2942).
    assert_eq!(bar(r(100.0), Value::Absent, r(200.0)), Some(shown("50%")));
    assert_eq!(bar(r(4.0), r(8.0), Value::Absent), Some(shown("50%")));
    assert_eq!(bar(r(7.0), Value::Absent, Value::Absent), Some(shown("7%")));
    // Only the number to be rounded need be finite.
    assert_eq!(bar(r(1.0), r(0.0), r(f64::INFINITY)), Some(shown("0%")));
}
