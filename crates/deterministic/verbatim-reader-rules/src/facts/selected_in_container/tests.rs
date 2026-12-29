//! Tests of the fact's reads.

use crate::platform::Value;
use crate::scripted::{el, uia_gone};
use crate::values::tests::{element, gone, readings};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};

/// How many are selected beside an item is its container's count, by one call on it:
/// none for one that names no container, or one that has no count; one that is gone
/// fails the property alone.
#[test]
fn how_many_are_selected_is_what_the_container_counts() {
    let read = |named: Option<Vec<_>>, count: Option<Value>| {
        let mut script = element(&[]);
        let world = script.world();
        if named.as_ref().is_some_and(|named| !named.is_empty()) {
            let filled = count.as_ref().map(|_| el("list")).ok_or_else(uia_gone);
            world.refresh(el("list"), &[uia::SELECTED_COUNT], filled);
        }
        if let Some(count) = count {
            world.caches("list", uia::SELECTED_COUNT, &count);
        }
        world.cached_elements(el("e"), uia::SELECTION_CONTAINER, Ok(named));
        readings(&mut script, &[PropertyId::SelectedInContainer])
    };
    let list = || Some(vec![el("list")]);
    for count in [1, 2] {
        let told = Ok(Some(PropertyValue::Count(count)));
        let count = Value::I4(i32::try_from(count).expect("a count"));
        assert_eq!(read(list(), Some(count)), [told]);
    }
    assert_eq!(read(list(), Some(Value::Absent)), [Ok(None)]);
    for none in [None, Some(Vec::new())] {
        assert_eq!(read(none, None), [Ok(None)]);
    }
    assert_eq!(read(list(), None), [Err(gone())]);
}
