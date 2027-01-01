//! A node's reads: its failures, its identity, `IAccessible2` and its children.

use crate::values::uia;
use verbatim_model::WindowHandle;
use verbatim_model::objects::{EventIds, HeldIds, MsaaIds, objid};
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::{Done, Op, ReadSet, Redirect, StepOutcome, Subject};
use verbatim_protocol::peer::fixtures::{element_key, focus_subject};
use verbatim_protocol::peer::{AppFailure, MsaaNodeRef, ReaderMsaaNodeRef, ReaderNodeRef, Time};
use verbatim_window_facts::answers::AskedProvider;
use verbatim_windows_calls::api::msaa::numbers::role;

use super::{
    CLIENT, IN_EDIT, IN_TREE, NOTEPAD, Reader, TREE, facts, fruit, node, place, read,
    replaces_tree, tree, values,
};
use crate::platform::{CallError, Field, GoneBy, TextField, Value};
use crate::scripted::{el, scripted};
use crate::values::cache_for;
use crate::worker::Progress;
use verbatim_test_log::{kinds, logged};

/// Each node is sent under a reference of its object's API, read off the
/// object the reader keeps, so Core never asks which: a kept window's own
/// object, not fetched, is a plain MSAA node; an MSAA object that answers
/// `IAccessible2` is an `IAccessible2` node; one at a simple child is a
/// plain one.
#[test]
fn a_node_is_sent_under_its_objects_api() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    assert!(
        matches!(tree, ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(_))),
        "{tree:?}"
    );
    reader.fetches_fruit(true);
    let client = MsaaIds {
        window: TREE,
        object: objid::CLIENT,
        child: 0,
    };
    let script = reader.script();
    script
        .object(client, Ok::<_, CallError>(el("folders")))
        .ia2(el("folders"), Ok(Some(el("folders' ia2"))));
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, false);
    let folders = Subject::<MsaaNodeRef>::event(client, Redirect::No).into();
    let outcomes = reader.ask(vec![read(fruit(), Vec::new()), read(folders, Vec::new())]);
    let nodes: Vec<ReaderNodeRef> = outcomes
        .iter()
        .map(|outcome| {
            let StepOutcome::Done(done) = outcome else {
                panic!("{outcome:?}");
            };
            node(done)
        })
        .collect();
    assert!(
        matches!(
            nodes.as_slice(),
            [
                ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(_)),
                ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(_))
            ]
        ),
        "{nodes:?}"
    );
}

/// Core's provider ask, with the identity every node read carries, needs
/// no object: the window's object is addressed by the ids it is named at,
/// which a fetched object answers alike.
#[test]
fn a_windows_provider_and_identity_are_read_with_no_object() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.window(WindowHandle::of::<33>(), facts("SysTreeView32", NOTEPAD));
    place(script, IN_TREE, true);
    script.now(Time(0));
    script.provider(
        WindowHandle::of::<33>(),
        Ok::<_, CallError>(AskedProvider::NoProvider),
    );
    script.window(WindowHandle::of::<33>(), facts("SysTreeView32", NOTEPAD));
    let set = vec![
        PropertyId::UiaProvider,
        PropertyId::RuntimeId,
        PropertyId::MsaaAddress,
    ];
    let unfetched = reader.ask(vec![read(tree(), set)]);
    let script = reader.script();
    script.window(WindowHandle::of::<33>(), facts("SysTreeView32", NOTEPAD));
    place(script, IN_TREE, true);
    replaces_tree(script, NOTEPAD);
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    let name = Value::Text("Folders".to_owned());
    script.field(
        el("folders"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(role::OUTLINE)),
    );
    script.field(
        el("folders"),
        Field::Text(TextField::Name),
        Ok::<_, CallError>(name),
    );
    script.object_ids(el("folders"), CLIENT);
    let set = vec![PropertyId::Name, PropertyId::MsaaAddress];
    let fetched = reader.ask(vec![read(tree(), set)]);
    let address = "PropertyRead { id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds { \
                   event: Some(EventIds { window: Some(WindowHandle(33)), object: -4, child: 0 }), \
                   held_child: 0 }))) }";
    let probe = "PropertyRead { id: UiaProvider, value: Ok(Some(Probe(Probe { \
                 window: WindowHandle(33), thread: ThreadId(8124), answer: NoProvider, began_us: 0 }))) }";
    let unfetched_values = format!("PropertyReads([{probe}, {address}])");
    assert_eq!(values(&unfetched), unfetched_values);
    let name = "PropertyRead { id: Name, value: Ok(Some(Text(\"Folders\"))) }";
    assert_eq!(
        values(&fetched),
        format!("PropertyReads([{name}, {address}])")
    );
}

/// A runtime id is read by a call of its own, which UI Automation answers
/// live, told as the element gives it: one that failed, or whose element has
/// gone, is no identity, the rest of the read as read, and a failure is logged
/// once, as handled.
#[test]
fn a_runtime_id_whose_call_failed_is_no_identity() {
    let cases = [
        (
            Ok(element_key(&[42, 7])),
            "Some(RuntimeId(RuntimeId([42, 7])))",
            0,
        ),
        (Err(CallError::Failed(AppFailure::TimedOut)), "None", 1),
        (Err(CallError::Gone(GoneBy::Check)), "None", 0),
    ];
    for (answer, told, lines_logged) in cases {
        let mut reader = Reader::new();
        let script = reader.script();
        script.focused(&[uia::NATIVE_WINDOW], Ok::<_, CallError>(el("document")));
        script.caches("document", uia::NATIVE_WINDOW, &Value::I4(31));
        place(script, IN_EDIT, true);
        let kept = reader.ask(vec![read(focus_subject(), Vec::new())]);
        let [StepOutcome::Done(document)] = kept.as_slice() else {
            panic!("{kept:?}");
        };
        let document = node(document);
        let set = vec![PropertyId::RuntimeId, PropertyId::Name];
        let cache = cache_for(&ReadSet::of(&set).of_uia());
        let script = reader.script();
        let refreshed = Ok::<_, CallError>(el("document"));
        script.refresh(el("document"), &cache, refreshed);
        script.runtime_id(el("document"), answer);
        script.caches("document", uia::NAME, &Value::Text("fruit".to_owned()));
        let (outcomes, lines) = logged(|| reader.ask(vec![read(Subject::from(&document), set)]));
        let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        assert_eq!(
            format!("{:?}", read.values),
            format!(
                r#"PropertyReads([PropertyRead {{ id: Name, value: Ok(Some(Text("fruit"))) }}, PropertyRead {{ id: RuntimeId, value: Ok({told}) }}])"#
            )
        );
        assert_eq!(lines.len(), lines_logged, "{told}: {lines:?}");
    }
}

/// Scripts the read of "Fruit"'s name and description, its name's call
/// answered `name`.
fn reads_fruit(reader: &mut Reader, name: Result<Value, CallError>) -> Vec<Op> {
    reader.fetches_fruit(true);
    let script = reader.script();
    script.field(
        el("fruit"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(role::OUTLINEITEM)),
    );
    if name == Err(CallError::Refused) {
        // The name's read follows the object's, its window's and its role's.
        script.refuse_from(3);
    } else {
        script.field(el("fruit"), Field::Text(TextField::Name), name);
    }
    vec![read(
        fruit(),
        vec![PropertyId::Name, PropertyId::Description],
    )]
}

/// A property whose call failed is sent as failed, with its kind, logged
/// once as handled where the read takes it; the rest of the read is sent as
/// read.
#[test]
fn a_failed_property_is_sent_failed_and_logged_once() {
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Failed(AppFailure::TimedOut)));
    let described = Ok::<_, CallError>(Value::Text("ripe".to_owned()));
    reader
        .script()
        .field(el("fruit"), Field::Text(TextField::Description), described);
    let (outcomes, lines) = logged(|| reader.ask(steps));
    let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(
        format!("{:?}", read.values),
        r#"PropertyReads([PropertyRead { id: Name, value: Err(TimedOut) }, PropertyRead { id: Description, value: Ok(Some(Text("ripe"))) }])"#
    );
    assert_eq!(kinds(&lines), [verbatim_log::LineKind::DebugWarning]);
}

/// A gone object fails the whole read as not there, logging nothing; a
/// refused call stops the run, which no step answers. No MSAA call answers
/// a defect.
#[test]
fn a_read_gone_refused_or_broken_fails_whole() {
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Gone(GoneBy::Check)));
    let (outcomes, lines) = logged(|| reader.ask(steps));
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]");
    assert_eq!(lines, []);
    let mut reader = Reader::new();
    let steps = reads_fruit(&mut reader, Err(CallError::Refused));
    let (outcome, lines) = logged(|| reader.outcome(steps, None));
    assert!(matches!(outcome, Progress::Abandoned(_)), "{outcome:?}");
    assert_eq!(lines, []);
}

/// An MSAA object's identity read is two calls into the application, as
/// NVDA's is (`nvda/source/IAccessibleHandler/__init__.py` 1110 to 1112):
/// the query for `IAccIdentity`, which crosses the first time its proxy is
/// asked, and the string; an object with no interface is the query alone.
#[test]
fn an_identity_read_counts_its_query_and_its_string() {
    let event = Some(
        MsaaIds {
            window: WindowHandle::of::<1>(),
            object: objid::CLIENT,
            child: 0,
        }
        .event_ids(),
    );
    let held = HeldIds {
        event,
        held_child: 0,
    };
    let mut platform = scripted();
    platform
        .world()
        .object_identity(el("named"), Some(b"named".to_vec()));
    let named = crate::platform::MsaaObject::held(el("named"), held, Vec::new());
    assert_eq!(
        platform.object_identity(&named),
        Ok(Some(b"named".to_vec()))
    );
    assert_eq!(platform.take_counts().msaa, 2);
    let none = crate::platform::MsaaObject::held(el("none"), held, Vec::new());
    assert_eq!(platform.object_identity(&none), Ok(None));
    assert_eq!(platform.take_counts().msaa, 1);
}

/// An MSAA object an event names at its own child id is asked for its
/// `IAccessible2`, one call into the application, as NVDA's
/// `normalizeIAccessible` asks at child 0, and is `IAccessible2` when it
/// has one; one at a simple child is never asked (#2558,
/// `nvda/source/IAccessibleHandler/__init__.py` 335 to 337).
#[test]
fn only_an_object_at_its_own_child_id_is_asked_for_ia2() {
    let ids = |child| MsaaIds {
        window: WindowHandle::of::<1>(),
        object: objid::CLIENT,
        child,
    };
    let mut platform = scripted();
    platform
        .world()
        .object(ids(objid::WINDOW), Ok(el("document")))
        .ia2(el("document"), Ok(Some(el("document's ia2"))))
        .object(ids(3), Ok(el("item")));
    let document = platform.object(ids(objid::WINDOW)).expect("the document");
    assert!(document.is_ia2(), "{document:?}");
    // The object, its `IAccessible2` and that one's unique id.
    assert_eq!(platform.take_counts().msaa, 3);
    let item = platform.object(ids(3)).expect("the item");
    assert!(!item.is_ia2(), "{item:?}");
    assert_eq!(item.child().get(), 3);
    assert_eq!(platform.take_counts().msaa, 1);
}

/// An `IAccessible2` ask that fails, or answers a null pointer, makes a
/// plain object, as NVDA takes any failure of its `QueryService`, and a
/// null answer, as no `IAccessible2`
/// (`nvda/source/IAccessibleHandler/__init__.py` 340 to 346); the failure
/// is logged where it is taken.
#[test]
fn a_failed_or_null_ia2_ask_is_a_plain_object() {
    let ids = |object| MsaaIds {
        window: WindowHandle::of::<1>(),
        object,
        child: 0,
    };
    let mut platform = scripted();
    platform
        .world()
        .object(ids(objid::CLIENT), Ok(el("failed")))
        .ia2(el("failed"), Err(CallError::Failed(AppFailure::TimedOut)))
        .object(ids(-5), Ok(el("null")))
        .ia2(el("null"), Ok(None));
    let (failed, lines) = logged(|| platform.object(ids(objid::CLIENT)).expect("the object"));
    assert!(!failed.is_ia2(), "{failed:?}");
    assert_eq!(lines.len(), 1, "{lines:?}");
    let null = platform.object(ids(-5)).expect("the object");
    assert!(!null.is_ia2(), "{null:?}");
}

/// Each of an MSAA object's reads of its children counts every call into
/// the application it makes, as NVDA's reads make them
/// (`nvda/source/IAccessibleHandler/__init__.py`, `accessibleChildren`;
/// `nvda/source/NVDAObjects/IAccessible/__init__.py`, `_get_lastChild`):
/// the first child is one `AccessibleChildren`; the last child and the
/// children are `accChildCount` and then `AccessibleChildren`; a count of
/// none asks for no child, and a last child's failed count is none.
#[test]
fn each_read_of_an_objects_children_counts_every_call_it_makes() {
    use crate::platform::{MsaaObject, Step, Stepped};
    let held = HeldIds {
        event: Some(
            MsaaIds {
                window: WindowHandle::of::<1>(),
                object: objid::CLIENT,
                child: 0,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    let list = MsaaObject::held(el("list"), held, Vec::new());
    let mut platform = scripted();
    platform
        .world()
        .object_step(el("list"), Step::FirstOfChildren, Ok(Stepped::Child(1)))
        .object_step(el("list"), Step::LastOfChildren, Ok(Stepped::Child(3)))
        .object_children(el("list"), Ok(Vec::new()));
    let first = platform.object_step(&list, Step::FirstOfChildren);
    assert!(matches!(first, Ok(Stepped::Child(1))), "{first:?}");
    assert_eq!(platform.take_counts().msaa, 1);
    let final_child = platform.object_step(&list, Step::LastOfChildren);
    assert!(
        matches!(final_child, Ok(Stepped::Child(3))),
        "{final_child:?}"
    );
    assert_eq!(platform.take_counts().msaa, 2);
    let children = platform.object_children(&list);
    assert!(
        matches!(&children, Ok(children) if children.is_empty()),
        "{children:?}"
    );
    assert_eq!(platform.take_counts().msaa, 1);
    platform
        .world()
        .object_child_count(el("list"), Err(CallError::Failed(AppFailure::TimedOut)));
    let failed = platform.object_step(&list, Step::LastOfChildren);
    assert!(matches!(failed, Ok(Stepped::Nothing)), "{failed:?}");
    assert_eq!(platform.take_counts().msaa, 1);
    // NVDA's `_get_children` takes a failed count as no children too.
    platform
        .world()
        .object_child_count(el("list"), Err(CallError::Failed(AppFailure::TimedOut)));
    let none = platform.object_children(&list);
    assert!(
        matches!(&none, Ok(children) if children.is_empty()),
        "{none:?}"
    );
    assert_eq!(platform.take_counts().msaa, 1);
}

/// The parent of a child with no object of its own is the object that an event's ids
/// made and that named the child, at those ids, though its application gives no object
/// an identity string, as Qt gives none.
#[test]
fn the_parent_of_a_simple_child_keeps_its_events_ids() {
    use crate::platform::MsaaObject;
    let list = MsaaIds {
        window: WindowHandle::of::<1>(),
        object: objid::CLIENT,
        child: -5,
    }
    .event_ids();
    let held = |event, held_child| HeldIds { event, held_child };
    let mut platform = scripted();
    platform
        .world()
        .object_ids(el("simple"), held(None, 3))
        .object_address(el("simple"), None::<MsaaIds>)
        .object_children(el("list"), Ok(vec![el("simple")]))
        .object_child(el("simple"), 0, el("whole"));
    let from = MsaaObject::held(el("list"), held(Some(list), 0), Vec::new());
    let children = platform.object_children(&from).expect("its children");
    let ids = platform.object_ids(&children[0]);
    assert_eq!(ids, Ok(held(None, 3)));
    let parent = platform.object_child(&children[0], 0).expect("its parent");
    let ids = platform.object_ids(&parent);
    assert_eq!(ids, Ok(held(Some(list), 0)));
}

/// An object that an event's ids made and that names itself among its children is at
/// those ids there too, though it has no identity string.
#[test]
fn an_object_among_its_own_children_keeps_its_events_ids() {
    use crate::platform::MsaaObject;
    let ids = MsaaIds {
        window: WindowHandle::of::<1>(),
        object: objid::CLIENT,
        child: -5,
    };
    let held = HeldIds {
        event: Some(ids.event_ids()),
        held_child: 0,
    };
    let mut platform = scripted();
    platform
        .world()
        .object_children(el("list"), Ok(vec![el("list")]))
        .object_child(el("list"), 0, el("same"))
        .object_address(el("same"), None::<MsaaIds>);
    let from = MsaaObject::held(el("list"), held, Vec::new());
    let children = platform.object_children(&from).expect("its children");
    assert_eq!(platform.object_ids(&children[0]), Ok(held));
}

/// `AccessibleChildren` answering fewer children than `accChildCount`
/// reported, as Notepad's Open dialog sometimes does while it lays itself
/// out, keeps the children it gave and logs one handled line with both
/// counts; NVDA's `_get_children` makes the same two calls once
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1372 to 1380).
#[test]
fn children_cut_short_are_kept_and_logged() {
    use crate::platform::MsaaObject;
    let held = HeldIds {
        event: Some(
            MsaaIds {
                window: WindowHandle::of::<1>(),
                object: objid::CLIENT,
                child: 0,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    let dialog = MsaaObject::held(el("dialog"), held, Vec::new());
    let mut platform = scripted();
    platform
        .world()
        .object_children_cut(el("dialog"), 17, &[el("a"), el("b")]);
    let (children, lines) = logged(|| platform.object_children(&dialog));
    assert!(
        matches!(&children, Ok(children) if children.len() == 2),
        "{children:?}"
    );
    assert_eq!(
        kinds(&lines),
        [verbatim_log::LineKind::DebugWarning],
        "{lines:?}"
    );
    assert_eq!(
        lines[0].fields,
        [("reported", "17".to_owned()), ("obtained", "2".to_owned())]
    );
}

/// A window message is one call into the application; a send that failed
/// is the window's end only when `IsWindow`, a call to Windows alone, then
/// says the window is gone, and the application's failure otherwise.
#[test]
fn a_failed_message_is_gone_only_when_its_window_is() {
    use verbatim_windows_calls::api::msaa::IntegerMessage::ListViewItemCount;
    let window = WindowHandle::of::<256>();
    let failure = AppFailure::of_code(0x8000_4005_u32.cast_signed());
    let mut platform = scripted();
    platform
        .world()
        .message(
            window,
            ListViewItemCount,
            0,
            0,
            Err(CallError::Gone(GoneBy::Check)),
        )
        .message(
            window,
            ListViewItemCount,
            0,
            0,
            Err(CallError::Failed(failure)),
        )
        .message(window, ListViewItemCount, 0, 0, Ok(3));
    let sent = |platform: &mut crate::scripted::Scripted| {
        platform.message(window, ListViewItemCount, 0, 0)
    };
    assert_eq!(sent(&mut platform), Err(CallError::Gone(GoneBy::Check)));
    assert_eq!(sent(&mut platform), Err(CallError::Failed(failure)));
    assert_eq!(sent(&mut platform), Ok(3));
    assert_eq!(platform.take_counts().window_messages, 3);
}

/// An identity that names an object in window 0 keeps the object and child
/// ids it names, as NVDA takes all three
/// (`NVDAObjects/IAccessible/__init__.py` 802 to 807), its window told as
/// none.
#[test]
fn an_identity_in_window_0_keeps_its_object_and_child_ids() {
    let ids = MsaaIds {
        window: WindowHandle::of::<256>(),
        object: objid::CLIENT,
        child: 0,
    };
    let windowless = EventIds {
        window: None,
        object: objid::CLIENT,
        child: 3,
    };
    let mut platform = scripted();
    platform
        .world()
        .object(ids, Ok::<_, CallError>(el("windowed")))
        .object_address(el("windowed"), Some(ids))
        .object(ids, Ok::<_, CallError>(el("windowless")))
        .object_address(el("windowless"), Some(windowless));
    let mut address = || {
        let object = platform.object(ids).expect("the object is there");
        platform.object_address(&object)
    };
    assert_eq!(address(), Ok(Some(ids.event_ids())));
    assert_eq!(address(), Ok(Some(windowless)));
    // Two such objects hold equal ids, which is what puts them at one address.
    let reached = HeldIds {
        event: Some(windowless),
        held_child: 0,
    };
    let script = platform.world();
    script
        .object_ids(el("one"), reached)
        .object_ids(el("other"), reached);
    let (one, other) = (script.object_of(el("one")), script.object_of(el("other")));
    assert_eq!(platform.object_ids(&one), Ok(reached));
    assert_eq!(platform.object_ids(&other), Ok(reached));
}
