//! Tests of the fact's reads.

use crate::platform::{CallError, Value};
use crate::scripted::el;
use crate::values::tests::{element, readings};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::AppFailure;

/// NVDA asks a text pattern what of its text can be selected
/// (`NVDAObjects/UIA/__init__.py` 1481 to 1491) only when the role does not
/// already make the text navigable, and catches no failure of it, which is
/// never taken for none. An element whose cache gives a text pattern that a
/// call no longer finds has no text to select.
#[test]
fn text_is_asked_for_its_selection_only_where_the_role_does_not_say() {
    const TEXT: i32 = uia::control_type::TEXT;
    const EDIT: i32 = uia::control_type::EDIT;
    const DOCUMENT: i32 = uia::control_type::DOCUMENT;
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
