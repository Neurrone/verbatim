//! Which node a step names: by its reference, by the focus it follows, and
//! by NVDA's equality of two nodes.

use super::super::calls_tests::{
    IN_EDIT, IN_TREE, NOTEPAD, Reader, facts, fruit, node, place, read, values,
};
use super::{element, focus, focuses_document, read_of, read_text, units};
use crate::arena::Names;
use crate::platform::{CallError, GoneBy, Value};
use crate::platform::{Field, TextField};
use crate::scripted::{Script, el, most};
use crate::values::uia::NATIVE_WINDOW;
use crate::worker::{Job, Outcome};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::{
    BatchStep, Candidates, Done, IsOneOf, Missing, Op, Point, Redirect, StepOutcome, Subject,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::{AppFailure, FromOutpost};
use verbatim_protocol::peer::{
    Id, Keeper, MsaaNodeRef, NonEmpty, ReaderMsaaNodeRef, ReaderNodeRef, ReaderRef,
};
use verbatim_windows_calls::api::msaa::Ia2Call;
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as UiaTextUnit};
use verbatim_windows_calls::object::ObjectId;

/// A reference to what another reader keeps, or to what this one released,
/// is not there, with no call. A kept thing named as the wrong sort, a
/// place in a text named as a node or a node named as a place, is a defect
/// of Core's or the reader's, never an object gone: an id names only what
/// its keeper holds, of the sort it was given as.
#[test]
fn a_reference_to_what_is_not_kept_here_is_not_there_and_as_another_sort_a_defect() {
    let mut reader = Reader::new();
    let elsewhere = ReaderNodeRef::Uia(ReaderRef::sent(Id::mint(Keeper::Elsewhere, 0), None));
    let place = Point::Held {
        anchor: ReaderRef::sent(elsewhere.id(), None),
        offset: 0,
    };
    focuses_document(reader.script(), true, &[]);
    focuses_document(reader.script(), false, &[NATIVE_WINDOW]);
    let outcomes = reader.ask(vec![
        read(Subject::from(&elsewhere), Vec::new()),
        read_text(focus_subject(), place),
        focus(),
    ]);
    let document_read = read_of(0, 31);
    let expected = format!("[NotThere(Id), NotThere(Id), Done(Read({document_read}))]");
    assert_eq!(format!("{outcomes:?}"), expected);
    let [_, _, StepOutcome::Done(document)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let document = node(document);
    let script = reader.script();
    script.document(el("document"), Ok::<_, CallError>(Some(el("whole"))));

    script.set_end(
        el("whole"),
        Endpoint::End,
        el("whole"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.expand(
        el("start"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("line")),
    );
    script.set_end(
        el("line"),
        Endpoint::End,
        el("line"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.set_end(
        el("start"),
        Endpoint::End,
        el("start"),
        Endpoint::Start,
        Ok::<_, CallError>(el("start")),
    );
    script.text(el("start"), most(65536), Ok::<_, CallError>(units("")));
    script.text(
        el("line"),
        most(65537),
        Ok::<_, CallError>(units("one two\r")),
    );
    script.set_end(
        el("line"),
        Endpoint::Start,
        el("line"),
        Endpoint::End,
        Ok::<_, CallError>(el("end")),
    );
    let line = reader.ask(vec![read_text(element(&document), Point::Start)]);
    let [StepOutcome::Done(Done::ReadText(line))] = line.as_slice() else {
        panic!("{line:?}");
    };
    let start = line.chunks.first().start();
    let place_as_node = ReaderNodeRef::Uia(ReaderRef::sent(start.id(), None));
    let node_as_place = Point::Held {
        anchor: ReaderRef::sent(document.id(), None),
        offset: 0,
    };
    let element_as_msaa = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(ReaderRef::sent(
        document.id(),
        None,
    )));
    let wrong = reader.ask(vec![
        read(Subject::from(&place_as_node), Vec::new()),
        read_text(element(&document), node_as_place),
        read(Subject::from(&element_as_msaa), Vec::new()),
    ]);
    assert_eq!(
        format!("{wrong:?}"),
        "[Failed(Defect), Failed(Defect), Failed(Defect)]"
    );
    let release = Job::<_, FromOutpost>::Release(vec![document.id()], Vec::new());
    let Outcome::Done = reader.worker.run(release, Names::new()) else {
        panic!("a release tells nothing");
    };
    let released = reader.ask(vec![read(Subject::from(&document), Vec::new())]);
    assert_eq!(format!("{released:?}"), "[NotThere(Id)]");
}

/// A focus that is another element with the same runtime id, as a text
/// editor replaced by one like it, is another object: the element gone is
/// not there, and the new one is read under a new id. An element is kept
/// as the platform gave it, never matched by its runtime id.
#[test]
fn an_element_with_anothers_runtime_id_is_another_object() {
    let mut reader = Reader::new();
    focuses_document(reader.script(), true, &[NATIVE_WINDOW]);
    let old = reader.ask(vec![focus()]);
    let script = reader.script();
    script.focused(&[NATIVE_WINDOW], Ok::<_, CallError>(el("later")));
    script.caches("later", NATIVE_WINDOW, &Value::I4(31));
    place(script, IN_EDIT, true);
    let new = reader.ask(vec![focus()]);
    let ([StepOutcome::Done(old)], [StepOutcome::Done(new)]) = (old.as_slice(), new.as_slice())
    else {
        panic!("{old:?} {new:?}");
    };
    let (old, new) = (node(old), node(new));
    let script = reader.script();
    script.refresh(
        el("document"),
        &[NATIVE_WINDOW],
        Err::<ObjectId, _>(CallError::Gone(GoneBy::Check)),
    );
    script.refresh(
        el("later"),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("later")),
    );
    let outcomes = reader.ask(vec![
        read(Subject::from(&old), Vec::new()),
        read(Subject::from(&new), Vec::new()),
    ]);
    let [
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Done(Done::Read(read)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    // A read names what it kept by the worker's next number.
    assert_eq!(
        format!("{:?}", [old.id(), new.id(), read.node.id()]),
        "[Id { keeper: Worker(WorkerId(1)), number: 0 }, \
         Id { keeper: Worker(WorkerId(1)), number: 1 }, \
         Id { keeper: Worker(WorkerId(1)), number: 2 }]"
    );
}

/// A read of a list's client object at child 0 that Core redirects reads
/// the list's focused item, at its own child id; one not redirected reads
/// the list itself (`nvda/source/IAccessibleHandler/__init__.py` 740 to
/// 758).
#[test]
fn a_focus_on_a_list_at_child_0_is_read_as_its_focused_item() {
    let list = MsaaIds {
        window: WindowHandle::of::<52>(),
        object: objid::CLIENT,
        child: 0,
    };
    let in_list = (WindowHandle::of::<52>(), "SysListView32", NOTEPAD);
    let subject = |redirect| Subject::<MsaaNodeRef>::event(list, redirect).into();
    let set = || vec![PropertyId::Name, PropertyId::MsaaAddress];
    let mut reader = Reader::new();
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("list")),
    );
    script.field(
        el("list"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(role::LIST)),
    );
    script.window(WindowHandle::of::<52>(), facts("SysListView32", NOTEPAD));
    let unaddressed = HeldIds {
        event: None,
        held_child: 1,
    };
    script.object_ids(el("focused"), unaddressed);
    script.object_focus(el("list"), Ok::<_, CallError>(Some(el("focused"))));
    script.object_child(el("list"), 1, el("bin"));
    script.object_window(el("bin"), Ok::<_, CallError>(WindowHandle::of::<52>()));
    place(script, in_list, true);
    let name = Value::Text("Recycle Bin".to_owned());
    script.field(
        el("bin"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(role::LISTITEM)),
    );
    script.field(
        el("bin"),
        Field::Text(TextField::Name),
        Ok::<_, CallError>(name),
    );
    let at = |child| HeldIds {
        event: Some(MsaaIds { child, ..list }.event_ids()),
        held_child: child,
    };
    script.object_ids(el("bin"), at(1));
    let redirected = reader.ask(vec![read(subject(Redirect::ListChild), set())]);
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("list")),
    );
    script.object_window(el("list"), Ok::<_, CallError>(WindowHandle::of::<52>()));
    place(script, in_list, true);
    let name = Value::Text("Desktop".to_owned());
    script.field(
        el("list"),
        Field::Role,
        Ok::<_, CallError>(Value::I4(role::LIST)),
    );
    script.field(
        el("list"),
        Field::Text(TextField::Name),
        Ok::<_, CallError>(name),
    );
    script.object_ids(el("list"), at(0));
    let plain = reader.ask(vec![read(subject(Redirect::No), set())]);
    let item = "PropertyReads([PropertyRead { id: Name, value: Ok(Some(Text(\"Recycle Bin\"))) }, \
                PropertyRead { id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds { event: \
                Some(EventIds { window: Some(WindowHandle(52)), object: -4, child: 1 }), held_child: 1 \
                }))) }])";
    assert_eq!(values(&redirected), item);
    let list = "PropertyReads([PropertyRead { id: Name, value: Ok(Some(Text(\"Desktop\"))) }, \
                PropertyRead { id: MsaaAddress, value: Ok(Some(MsaaAddress(HeldIds { event: \
                Some(EventIds { window: Some(WindowHandle(52)), object: -4, child: 0 }), held_child: 0 \
                }))) }])";
    assert_eq!(values(&plain), list);
}

/// An MSAA object is one of those Core names by NVDA's equality, though
/// the two are different COM objects: at the same window, with the same
/// event ids, location, role and name
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py`, `_isEqual`); and
/// at the same address, by its event ids alone. Another child is neither.
#[test]
fn an_msaa_object_is_one_of_those_core_names_by_nvdas_equality() {
    let mut reader = Reader::new();
    reader.fetches_fruit(true);
    let outcomes = reader.ask(vec![read(fruit(), Vec::new())]);
    let [StepOutcome::Done(kept)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let kept = node(kept);
    let is = |child, equal: bool| {
        let subject = Subject::<MsaaNodeRef>::event(
            MsaaIds {
                window: WindowHandle::of::<33>(),
                object: objid::CLIENT,
                child,
            },
            Redirect::No,
        )
        .into();
        let candidates = if equal {
            Candidates::Equal(kept.clone(), Vec::new())
        } else {
            Candidates::AtAddress(NonEmpty::one(kept.clone()))
        };
        Op::IsOneOf(BatchStep::boxed(IsOneOf {
            subject,
            candidates,
        }))
    };
    let at = |child| HeldIds {
        event: Some(
            MsaaIds {
                window: WindowHandle::of::<33>(),
                object: objid::CLIENT,
                child,
            }
            .event_ids(),
        ),
        held_child: child,
    };
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 5,
        },
        Ok::<_, CallError>(el("again")),
    );
    script.object_window(el("again"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, true);
    script.object_ids(el("again"), at(5));
    script.object_ids(el("fruit"), at(5));
    script.same_object(el("again"), el("fruit"), false);
    script.object_identity(el("again"), None::<Vec<u8>>);
    script.object_identity(el("fruit"), None::<Vec<u8>>);
    let fields = [
        (Field::Location, Value::I4s(vec![1, 2, 3, 4])),
        (Field::Role, Value::I4(role::OUTLINEITEM)),
        (
            Field::Text(TextField::Name),
            Value::Text("Fruit".to_owned()),
        ),
    ];
    for (field, value) in fields {
        for object in ["again", "fruit"] {
            script.field(el(object), field, Ok::<_, CallError>(value.clone()));
        }
    }
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 5,
        },
        Ok::<_, CallError>(el("again")),
    );
    script.object_window(el("again"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, false);
    script.object_ids(el("again"), at(5));
    script.object_ids(el("fruit"), at(5));
    let same = reader.ask(vec![is(5, true), is(5, false)]);
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 6,
        },
        Ok::<_, CallError>(el("veg")),
    );
    script.object_window(el("veg"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, true);
    script.object_ids(el("veg"), at(6));
    script.object_ids(el("fruit"), at(5));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 6,
        },
        Ok::<_, CallError>(el("veg")),
    );
    script.object_window(el("veg"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, false);
    script.object_ids(el("veg"), at(6));
    script.object_ids(el("fruit"), at(5));
    let other = reader.ask(vec![is(6, true), is(6, false)]);
    assert_eq!(
        format!("{same:?}"),
        "[Done(IsOneOf(Some(0))), Done(IsOneOf(Some(0)))]"
    );
    assert_eq!(
        format!("{other:?}"),
        "[Done(IsOneOf(None)), Done(IsOneOf(None))]"
    );
}

/// Two MSAA objects whose application hangs after both were read are one by
/// what is held of them, their window and ids, with neither's window asked
/// again: NVDA's window handle is fixed as an object is made, and a field it
/// cannot read is one the object lacks.
#[test]
fn two_msaa_objects_of_a_hung_application_are_one_by_what_is_held() {
    let mut reader = Reader::new();
    reader.fetches_fruit(true);
    let outcomes = reader.ask(vec![read(fruit(), Vec::new())]);
    let [StepOutcome::Done(kept)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let kept = node(kept);
    let ids = MsaaIds {
        window: WindowHandle::of::<33>(),
        object: objid::CLIENT,
        child: 5,
    };
    let step = Op::IsOneOf(BatchStep::boxed(IsOneOf {
        subject: Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
        candidates: Candidates::Equal(kept, Vec::new()),
    }));
    let at = HeldIds {
        event: Some(ids.event_ids()),
        held_child: 5,
    };
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 5,
        },
        Ok::<_, CallError>(el("again")),
    );
    script.object_window(el("again"), Ok::<_, CallError>(WindowHandle::of::<33>()));
    place(script, IN_TREE, true);
    script.object_ids(el("again"), at);
    script.object_ids(el("fruit"), at);
    script.same_object(el("again"), el("fruit"), false);
    script.object_identity(el("again"), None::<Vec<u8>>);
    script.object_identity(el("fruit"), None::<Vec<u8>>);
    for field in [Field::Location, Field::Role, Field::Text(TextField::Name)] {
        for object in ["again", "fruit"] {
            let hung = Err::<Value, _>(CallError::Failed(AppFailure::TimedOut));
            script.field(el(object), field, hung);
        }
    }
    let judged = reader.ask(vec![step]);
    assert_eq!(format!("{judged:?}"), "[Done(IsOneOf(Some(0)))]");
}

/// Two `IAccessible2` objects in one window are one by their unique ids, with
/// nothing else read, whatever ids reached them, once either has one
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 914 to 928); with
/// neither, by the comparison of any two MSAA objects, whose event ids differ
/// here.
#[test]
fn ia2_objects_are_one_by_their_unique_ids_alone() {
    let ids = |child| MsaaIds {
        window: WindowHandle::of::<33>(),
        object: objid::CLIENT,
        child,
    };
    let subject = |child| Subject::<MsaaNodeRef>::event(ids(child), Redirect::No);
    for (kept_id, again_id, again_at, one) in [
        (-5, -5, -9, true),
        (-5, -6, -5, false),
        (-5, 0, -5, false),
        (0, -5, -5, false),
        (0, 0, -9, false),
    ] {
        let mut reader = Reader::new();
        let mut asked = |object: &'static str, ia2: &'static str, child, id: i32, op: Op| {
            let script = reader.script();
            script.object(ids(child), Ok::<_, CallError>(el(object)));
            let held = HeldIds {
                event: Some(ids(child).event_ids()),
                held_child: 0,
            };
            script.object_ids(el(object), held);
            script.ia2(el(object), Ok(Some(el(ia2))));
            script.ia2_answers(Ia2Call::UniqueId { object: el(ia2) }, Ok(id));
            script.object_window(el(object), Ok::<_, CallError>(WindowHandle::of::<33>()));
            place(script, IN_TREE, object == "kept");
            reader.ask(vec![op])
        };
        let keeps = read(subject(-5).into(), Vec::new());
        let outcomes = asked("kept", "kept's ia2", -5, kept_id, keeps);
        let [StepOutcome::Done(kept)] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        let is = Op::IsOneOf(BatchStep::boxed(IsOneOf {
            subject: subject(again_at).into(),
            candidates: Candidates::Equal(node(kept), Vec::new()),
        }));
        let judged = asked("again", "again's ia2", again_at, again_id, is);
        let place = if one { "Some(0)" } else { "None" };
        assert_eq!(
            format!("{judged:?}"),
            format!("[Done(IsOneOf({place}))]"),
            "{kept_id} and {again_id}"
        );
    }
}

/// NVDA's `objectWithFocus` in an MSAA window: the client object's
/// `accFocus` is followed to the object that names itself, which is read
/// (`NVDAObjects/IAccessible/__init__.py` 549 to 557), each compared by its
/// COM object, so two objects held by the same ids with no identity string
/// are two; and a chain that comes back to an object already taken stops
/// at the last new one.
#[test]
fn a_focus_chain_follows_acc_focus_to_its_end_and_stops_on_a_repeat() {
    let client = MsaaIds {
        window: WindowHandle::of::<52>(),
        object: objid::CLIENT,
        child: 0,
    };
    let subject = || Subject::<MsaaNodeRef>::event(client, Redirect::FocusChain).into();
    // Every object here is held by the client's ids, with no identity.
    let held = HeldIds {
        event: Some(client.event_ids()),
        held_child: 0,
    };
    let in_window = (WindowHandle::of::<52>(), "Edit", NOTEPAD);
    let chain = |reader: &mut Reader, back_to: &'static str| {
        let script = reader.script();
        script.object(
            MsaaIds {
                window: WindowHandle::of::<52>(),
                object: objid::CLIENT,
                child: 0,
            },
            Ok::<_, CallError>(el("client")),
        );
        let focus = |script: &mut Script, object: &'static str, focused: &'static str| {
            let named = Ok::<_, CallError>(Some(el(focused)));
            script.object_focus(el(object), named);
        };
        let compared = |script: &mut Script,
                        taken: &[&'static str],
                        focus: &'static str,
                        same: Option<&str>| {
            for was in taken {
                let is = same == Some(*was);
                script.same_object(el(was), el(focus), is);
                if is {
                    script.object_ids(el(was), held);
                    script.object_ids(el(focus), held);
                    return;
                }
            }
        };
        focus(script, "client", "pane");
        compared(script, &["client"], "pane", None);
        focus(script, "pane", back_to);
        let ended = if back_to == "client" {
            compared(script, &["client"], "client", Some("client"));
            "pane"
        } else {
            compared(script, &["client", "pane"], back_to, None);
            focus(script, back_to, back_to);
            compared(script, &["client", "pane", back_to], back_to, Some(back_to));
            back_to
        };
        script.object_window(el(ended), Ok::<_, CallError>(WindowHandle::of::<52>()));
        place(script, in_window, true);
        let name = Value::Text(ended.to_owned());
        script.field(
            el(ended),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::CLIENT)),
        );
        script.field(
            el(ended),
            Field::Text(TextField::Name),
            Ok::<_, CallError>(name),
        );
        let read = reader.ask(vec![read(subject(), vec![PropertyId::Name])]);
        values(&read)
    };
    let mut reader = Reader::new();
    let named = |name: &str| {
        format!("PropertyReads([PropertyRead {{ id: Name, value: Ok(Some(Text({name:?}))) }}])")
    };
    assert_eq!(chain(&mut reader, "edit"), named("edit"));
    let mut reader = Reader::new();
    assert_eq!(chain(&mut reader, "client"), named("pane"));
}
