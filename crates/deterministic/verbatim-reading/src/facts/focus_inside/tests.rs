//! Tests of the fact's reads.

use crate::platform::{CallError, GoneBy};
use crate::scripted::{el, scripted};
use crate::values::tests::WINDOW;
use crate::values::tests::msaa_values::msaa;
use crate::values::{Object, Source, read};
use verbatim_model::objects::HeldIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::object::ObjectId;

/// Something inside an object has the focus when its `accFocus` names anything
/// but nothing and itself, as NVDA's `accFocus in (None, 0)`
/// (`NVDAObjects/IAccessible/adobeAcrobat.py` 266). A simple child holds
/// nothing, and is not asked.
#[test]
fn something_inside_an_object_has_the_focus_as_the_object_says() {
    let held = |held_child| HeldIds {
        event: None,
        held_child,
    };
    let inside = |answer: Result<Option<ObjectId>, CallError>| {
        let mut script = scripted();
        script
            .world()
            .object_ids(el("o"), held(0))
            .object_focus(el("o"), answer);
        msaa(&mut script, &[PropertyId::FocusInside])
    };
    let flag = |inside| [Ok(Some(PropertyValue::Flag(inside)))];
    assert_eq!(inside(Ok(Some(el("field")))), flag(true));
    assert_eq!(inside(Ok(Some(el("o")))), flag(false));
    assert_eq!(inside(Ok(None)), flag(false));
    let timed_out = AppFailure::TimedOut;
    assert_eq!(inside(Err(CallError::Failed(timed_out))), [Err(timed_out)]);
    let gone = CallError::Gone(GoneBy::Check);
    let mut script = scripted();
    script
        .world()
        .object_ids(el("o"), held(0))
        .object_focus(el("o"), Err::<Option<ObjectId>, _>(gone));
    let object = Object::Msaa(script.world().object_of(el("o")));
    let set = ReadSet::<NodeRef>::of(&[PropertyId::FocusInside]);
    let whole = read(&mut script, WINDOW, Source::Object(&object, &set));
    assert!(matches!(whole, Err(CallError::Gone(_))), "{whole:?}");
    let mut script = scripted();
    script.world().object_ids(el("o"), held(3));
    assert_eq!(msaa(&mut script, &[PropertyId::FocusInside]), flag(false));
}
