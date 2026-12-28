//! Tests of the fact's reads.

use crate::platform::{CallError, GoneBy};
use crate::scripted::el;
use crate::values::tests::{by_worker, element};
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{AppFailure, PropertyRead, PropertyReads};

#[test]
fn a_runtime_id_is_read_live_and_one_that_failed_is_no_identity() {
    let runtime = |answer: Result<verbatim_model::objects::ElementKey, CallError>| {
        let mut script = element(&[]);
        script.world().runtime_id(el("e"), answer);
        by_worker(&mut script, &[PropertyId::RuntimeId])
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
    assert_eq!(runtime(Err(CallError::Gone(GoneBy::Check))), value(None));
    assert_eq!(
        runtime(Err(CallError::Failed(AppFailure::TimedOut))),
        value(None)
    );
}
