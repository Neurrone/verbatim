//! Tests of the fact's reads.

use crate::platform::{CallError, Value};
use crate::scripted::el;
use crate::values::tests::{element, readings, text};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_windows_calls::object::ObjectId;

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
