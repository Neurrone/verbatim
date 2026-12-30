//! Tests of the fact's reads.

use crate::platform::CallError;
use crate::scripted::el;
use crate::values::tests::{element, readings};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_windows_calls::object::ObjectId;

/// The relation alone says it, whatever control has it.
#[test]
fn suggestions_are_open_while_the_controller_for_relation_names_an_element() {
    let open = |named: Vec<ObjectId>| {
        let mut script = element(&[]);
        let named = Ok::<_, CallError>(Some(named));
        script
            .world()
            .cached_elements(el("e"), uia::CONTROLLER_FOR, named);
        readings(&mut script, &[PropertyId::Suggestions])
    };
    assert_eq!(
        open(vec![el("list")]),
        [Ok(Some(PropertyValue::Flag(true)))]
    );
    assert_eq!(open(Vec::new()), [Ok(Some(PropertyValue::Flag(false)))]);
}
