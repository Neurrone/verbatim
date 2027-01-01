//! Tests of the fact's reads.

use crate::platform::Value;
use crate::values::tests::{COMBO_BOX, IS_VALUE_PATTERN_AVAILABLE, LIST, one, text};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};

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
