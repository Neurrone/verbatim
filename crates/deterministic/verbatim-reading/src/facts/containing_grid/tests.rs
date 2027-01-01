//! Tests of the fact's reads.

use crate::scripted::el;
use crate::values::tests::{element, readings};
use crate::values::uia;
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::{PropertyId, PropertyValue};

/// A cell's grid is told by its runtime id.
#[test]
fn a_cells_grid_is_its_runtime_id() {
    let mut script = element(&[]);
    let key = verbatim_protocol::peer::fixtures::element_key(&[42, 4]);
    let id: RuntimeId = key.clone().into();
    script
        .world()
        .cached_elements(el("e"), uia::CONTAINING_GRID, Ok(Some(vec![el("grid")])))
        .runtime_id(el("grid"), Ok(key));
    assert_eq!(
        readings(&mut script, &[PropertyId::ContainingGrid]),
        [Ok(Some(PropertyValue::RuntimeId(id)))]
    );
}
