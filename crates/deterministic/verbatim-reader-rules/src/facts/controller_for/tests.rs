//! Tests of the fact's reads.

use crate::scripted::{el, uia_gone};
use crate::values::tests::{element, gone, readings, shown, text};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};

/// What an element controls is told by the runtime ids of the elements its cache
/// names, in order: none for one that names none, and one gone among them fails
/// the property alone.
#[test]
fn what_an_element_controls_is_its_runtime_ids() {
    let key = |last| verbatim_protocol::peer::fixtures::element_key(&[42, last]);
    let controls = |named: Option<Vec<_>>, second| {
        let mut script = element(&[(uia::NAME, text("Search"))]);
        let world = script.world();
        if named.as_ref().is_some_and(|named| !named.is_empty()) {
            world
                .runtime_id(el("list"), Ok(key(4)))
                .runtime_id(el("pane"), second);
        }
        world.cached_elements(el("e"), uia::CONTROLLER_FOR, Ok(named));
        readings(&mut script, &[PropertyId::Name, PropertyId::ControllerFor])
    };
    let name = Ok(Some(shown("Search")));
    let both = Some(vec![el("list"), el("pane")]);
    let ids = vec![key(4).into(), key(5).into()];
    assert_eq!(
        controls(both.clone(), Ok(key(5))),
        [name.clone(), Ok(Some(PropertyValue::RuntimeIds(ids)))]
    );
    assert_eq!(controls(both, Err(uia_gone())), [name.clone(), Err(gone())]);
    for none in [None, Some(Vec::new())] {
        assert_eq!(controls(none, Ok(key(5))), [name.clone(), Ok(None)]);
    }
}

/// An element that controls more than 16 is told to control the first 16, with
/// one log line, and no call is made for the rest.
#[test]
fn an_element_that_controls_very_many_is_told_with_the_first() {
    let key = |last| verbatim_protocol::peer::fixtures::element_key(&[42, last]);
    let named = |count: usize| {
        let mut script = element(&[]);
        let world = script.world();
        world.runtime_id(el("item"), Ok(key(4)));
        world.cached_elements(
            el("e"),
            uia::CONTROLLER_FOR,
            Ok(Some(vec![el("item"); count])),
        );
        let (read, lines) =
            verbatim_test_log::logged(|| readings(&mut script, &[PropertyId::ControllerFor]));
        let Some(Ok(Some(PropertyValue::RuntimeIds(ids)))) = read.into_iter().next() else {
            panic!("the ids are read");
        };
        (ids.len(), lines.len())
    };
    assert_eq!(named(16), (16, 0));
    assert_eq!(named(17), (16, 1));
}
