//! The objects a call and its answer name, by their shapes.

use std::num::NonZeroU32;

use crate::object::{ObjectId, ThreadNo};

/// The object `n` of the first thread.
fn object(n: u32) -> ObjectId {
    ObjectId {
        thread: ThreadNo(NonZeroU32::MIN),
        n: NonZeroU32::new(n).unwrap(),
    }
}

/// The ids an answer of `S` names, in order, then renumbered by ten.
fn ids_of<S: crate::api::Shape>(at: &mut S::At<crate::api::Ids>) -> Vec<ObjectId> {
    let mut named = Vec::new();
    S::ids(at, &mut named);
    S::ids_mut(at, &mut |id| *id = object(id.n.get() + 10));
    let mut blobs = Vec::new();
    S::blobs(at, &mut blobs);
    assert_eq!(blobs, [], "an answer of objects names no blob");
    named
}

/// An answer names the objects it holds, in order, and renumbers each of
/// them, whatever its shape: an optional element, a pair, the elements a
/// property names (a value names none), and the object an MSAA move
/// reached (a child or nothing names none). Each is replayed as it is.
#[test]
fn an_answer_names_and_renumbers_its_objects_by_its_shape() {
    use crate::api::msaa::Reached;
    use crate::api::uia::ElementsOr;
    use crate::api::{El, Named, Ob, Reach, Shape};
    let mut some = Some(object(1));
    assert_eq!(ids_of::<Option<El>>(&mut some), [object(1)]);
    assert_eq!(some, Some(object(11)));
    assert_eq!(ids_of::<Option<El>>(&mut None), []);
    let mut pair = (object(2), Some(object(3)));
    assert_eq!(
        ids_of::<(El, Option<Ob>)>(&mut pair),
        [object(2), object(3)]
    );
    assert_eq!(pair, (object(12), Some(object(13))));
    let mut named = ElementsOr::Elements(vec![object(4), object(5)]);
    assert_eq!(ids_of::<Named>(&mut named), [object(4), object(5)]);
    assert_eq!(named, ElementsOr::Elements(vec![object(14), object(15)]));
    let mut value = ElementsOr::Value(crate::raw::Raw::Bool(true));
    assert_eq!(ids_of::<Named>(&mut value), []);
    let mut reached = Reached::Object(object(6));
    assert_eq!(ids_of::<Reach>(&mut reached), [object(6)]);
    assert_eq!(reached, Reached::Object(object(16)));
    for mut none in [Reached::Child(3), Reached::Nothing, Reached::Other] {
        let before = none.clone();
        assert_eq!(ids_of::<Reach>(&mut none), []);
        assert_eq!(none, before);
    }
    let mut no_blob = |_| None;
    assert_eq!(
        <(El, Option<Ob>)>::resolved::<()>(pair, &mut no_blob),
        Some((object(12), Some(object(13))))
    );
    assert_eq!(
        <Reach>::resolved::<()>(reached, &mut no_blob),
        Some(Reached::Object(object(16)))
    );
    assert_eq!(
        <Named>::resolved::<()>(named.clone(), &mut no_blob),
        Some(named)
    );
}

/// A list names its objects in order and renumbers each; a result names
/// those of whichever side it holds, and a failure's code names none. Each
/// is replayed as it is.
#[test]
fn a_list_or_a_result_names_and_renumbers_its_objects() {
    use crate::api::{El, P, Shape};
    let mut list = vec![object(1), object(2), object(3)];
    assert_eq!(
        ids_of::<Vec<El>>(&mut list),
        [object(1), object(2), object(3)]
    );
    assert_eq!(list, [object(11), object(12), object(13)]);
    let mut found: Result<ObjectId, i32> = Ok(object(4));
    assert_eq!(ids_of::<Result<El, P<i32>>>(&mut found), [object(4)]);
    assert_eq!(found, Ok(object(14)));
    let mut failed: Result<ObjectId, i32> = Err(-5);
    assert_eq!(ids_of::<Result<El, P<i32>>>(&mut failed), []);
    assert_eq!(failed, Err(-5));
    let mut no_blob = |_| None;
    assert_eq!(
        <Vec<El>>::resolved::<()>(list.clone(), &mut no_blob),
        Some(list)
    );
    assert_eq!(
        <Result<El, P<i32>>>::resolved::<()>(found, &mut no_blob),
        Some(Ok(object(14)))
    );
    assert_eq!(
        <Result<El, P<i32>>>::resolved::<()>(failed, &mut no_blob),
        Some(Err(-5))
    );
}

/// Each registration of a group or a focus handler is written with its
/// objects' ids and read back as it was, names those objects in order,
/// renumbers each, and says the objects it gives: one that takes a sink its
/// own id, in its line, a group's answer the group's, none for one refused,
/// and none for an addition or removal, which makes no object.
#[test]
fn a_registrations_objects_are_its_arguments_and_its_answers() {
    use crate::api::{Asked, Registration};
    use crate::json::Json;
    let add = Registration::UiaAddGroup {
        element: object(1),
        group: object(2),
    };
    let remove = Registration::UiaRemoveGroup {
        element: object(3),
        group: object(4),
    };
    let focus = Registration::Sink {
        asked: Asked::UiaFocus { request: object(5) },
        id: object(7),
    };
    let group = Registration::UiaGroup {};
    let unfocus = Registration::UiaRemoveFocus { handler: object(6) };
    let hook = Registration::Sink {
        asked: Asked::WinEvent {
            event: 0x8005,
            process: crate::api::HookScope::AllProcesses,
        },
        id: object(8),
    };
    let registrations = [add, remove, focus, unfocus, hook];
    let calls = registrations.clone().map(crate::api::Call::Registration);
    let texts = calls
        .iter()
        .map(|call| serde_json::to_string(call).unwrap());
    let thread = |n: u32| format!(r#""o1.{n}""#);
    let expected = [
        format!(
            r#"["registration uia_add_group",{},{}]"#,
            thread(1),
            thread(2)
        ),
        format!(
            r#"["registration uia_remove_group",{},{}]"#,
            thread(3),
            thread(4)
        ),
        format!(r#"["registration uia_focus",{},{}]"#, thread(5), thread(7)),
        format!(r#"["registration uia_remove_focus",{}]"#, thread(6)),
        format!(
            r#"["registration win_event",32773,"all_processes",{}]"#,
            thread(8)
        ),
    ];
    assert_eq!(texts.collect::<Vec<_>>(), expected);
    for (call, text) in calls.iter().zip(&expected) {
        assert_eq!(
            &serde_json::from_str::<crate::api::Call>(text).unwrap(),
            call
        );
    }
    let [add, remove, focus, unfocus, hook] = registrations;
    assert_eq!(add.objects(), [object(1), object(2)]);
    assert_eq!(remove.objects(), [object(3), object(4)]);
    assert_eq!(focus.objects(), [object(5)]);
    assert_eq!(unfocus.objects(), [object(6)]);
    assert_eq!(hook.objects(), []);
    let gives = [&add, &remove, &focus, &unfocus, &hook].map(Registration::gives);
    let ids = [None, None, Some(object(7)), None, Some(object(8))];
    assert_eq!(gives, ids);
    let mut renumbered = [add, remove, focus.clone(), unfocus, hook.clone()];
    for registration in &mut renumbered {
        registration.objects_mut(&mut |id| *id = object(id.n.get() + 10));
    }
    assert_eq!(
        renumbered.each_ref().map(Registration::objects),
        [
            vec![object(11), object(12)],
            vec![object(13), object(14)],
            vec![object(15)],
            vec![object(16)],
            vec![],
        ]
    );
    let [.., focus_too, _, hook_too] = &renumbered;
    let gives = [focus_too, hook_too].map(Registration::gives);
    assert_eq!(gives, [Some(object(17)), Some(object(18))]);
    let answer = |text: &str| Json::parse(text.as_bytes()).unwrap();
    let made = answer(&format!(r#"{{"Ok":{}}}"#, thread(7)));
    assert_eq!(group.answered(&made).unwrap(), [object(7)]);
    assert_eq!(group.answered(&answer(r#"{"Err":-5}"#)).unwrap(), []);
    assert_eq!(focus.answered(&answer(r#"{"Ok":null}"#)).unwrap(), []);
    assert_eq!(focus.answered(&answer(r#"{"Err":-5}"#)).unwrap(), []);
    let [add, .., unfocus, _] = renumbered;
    assert_eq!(add.answered(&answer(r#"{"Ok":null}"#)).unwrap(), []);
    assert_eq!(unfocus.answered(&answer(r#"{"Err":-5}"#)).unwrap(), []);
    assert_eq!(hook.answered(&answer("true")).unwrap(), []);
    assert_eq!(hook.answered(&answer("false")).unwrap(), []);
    // An answer of another registration's kind is refused.
    assert_eq!(
        add.answered(&made).unwrap_err().to_string(),
        r#"invalid type: string "o1.7", expected unit at line 1 column 12"#
    );
}
