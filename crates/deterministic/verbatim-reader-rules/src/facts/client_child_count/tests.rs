//! Tests of the fact's reads.

use crate::platform::{CallError, Field, Value};
use crate::scripted::{el, scripted};
use crate::values::tests::WINDOW;
use crate::values::tests::msaa_values::msaa;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_windows_calls::api::msaa::numbers::role;

/// A generic client's child count is read only of a client object whose
/// MSAA role is client, its address and role read first, as NVDA reads
/// `childCount` to class it (`ContentGenericClient`,
/// `NVDAObjects/IAccessible/__init__.py` 760 to 777); a negative count is
/// none, as NVDA's `max(accChildCount, 0)` (1191).
#[test]
fn a_generic_clients_child_count_is_read_only_of_a_client() {
    let at = |object: i32| HeldIds {
        event: Some(
            MsaaIds {
                window: WINDOW,
                object,
                child: 0,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    let count = |ids: Option<HeldIds>, role: i32, count: Option<i32>| {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)));
        if let Some(ids) = ids {
            script.world().object_ids(el("o"), ids);
        }
        if let Some(count) = count {
            script
                .world()
                .object_child_count(el("o"), Ok::<_, CallError>(count));
        }
        let read = msaa(&mut script, &[PropertyId::ClientChildCount]);
        assert!(
            script.world().done(),
            "every scripted call made: {script:?}"
        );
        read
    };
    // And a dialog, whose ids are not read.
    let client = Some(at(objid::CLIENT));
    assert_eq!(
        count(client, role::CLIENT, Some(0)),
        [Ok(Some(PropertyValue::Count(0)))]
    );
    assert_eq!(
        count(client, role::CLIENT, Some(3)),
        [Ok(Some(PropertyValue::Count(3)))]
    );
    assert_eq!(
        count(client, role::CLIENT, Some(-1)),
        [Ok(Some(PropertyValue::Count(0)))]
    );
    assert_eq!(count(None, role::DIALOG, None), [Ok(None)]);
    // The window's own object is no client.
    assert_eq!(
        count(Some(at(objid::WINDOW)), role::CLIENT, None),
        [Ok(None)]
    );
}
