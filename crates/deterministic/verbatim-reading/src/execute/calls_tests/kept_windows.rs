//! A kept window's object: which steps fetch it, and what its error answers.

use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_protocol::peer::batch::{
    BatchStep, Check, Condition, Earlier, Known, Op, Read, ReadSet, Redirect, StepHolds,
    StepOutcome, StepPlace, Subject,
};
use verbatim_protocol::peer::walk::{
    Ancestors, NodeReads, PathFrom, RawPath, Relation, StepMove, UpBy, WalkStop,
};
use verbatim_protocol::peer::{AppFailure, MsaaNodeRef};
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::object::ObjectId;

use super::{
    CLIENT, IN_TREE, NOTEPAD, REUSER, Reader, TREE, facts, fruit, is_one_of, node, place, read,
    replaces_tree, tree,
};
use crate::platform::{CallError, Field, GoneBy, TextField, Value};
use crate::scripted::el;
use crate::worker::Progress;

/// A window kept with an empty read makes no call into its application:
/// its client object is fetched only by a step that compares it, and an
/// answer reads its process's program once however many of its windows it
/// places.
#[test]
fn a_kept_window_is_fetched_only_by_a_step_that_needs_its_object() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    reader.fetches_fruit(true);
    replaces_tree(reader.script(), NOTEPAD);
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    let fruit_ids = HeldIds {
        event: Some(
            MsaaIds {
                window: TREE,
                object: objid::CLIENT,
                child: 5,
            }
            .event_ids(),
        ),
        held_child: 5,
    };
    script.object_ids(el("fruit"), fruit_ids);
    script.object_ids(el("folders"), CLIENT);
    let outcomes = reader.ask(vec![is_one_of(fruit(), tree)]);
    assert_eq!(format!("{outcomes:?}"), "[Done(IsOneOf(None))]");
}

/// A kept window's client object that is gone is not the subject; one
/// whose fetch failed compared nothing, so it fails the step, with the
/// failure's kind, rather than answering "not that one"; one refused stops
/// the run, which no step answers.
#[test]
fn a_kept_windows_fetch_error_is_its_steps() {
    let cases = [
        (
            CallError::Gone(GoneBy::Check),
            Some("[Done(IsOneOf(None))]"),
        ),
        (
            CallError::Failed(AppFailure::TimedOut),
            Some("[Failed(Call(TimedOut))]"),
        ),
        (CallError::Refused, None),
    ];
    for (error, answer) in cases {
        let mut reader = Reader::new();
        let tree = reader.keep_tree();
        reader.fetches_fruit(true);
        replaces_tree(reader.script(), NOTEPAD);
        if error == CallError::Refused {
            // The kept window's fetch follows the fruit's and its window's.
            reader.script().refuse_from(2);
        } else {
            reader.script().object(
                MsaaIds {
                    window: WindowHandle::of::<33>(),
                    object: objid::CLIENT,
                    child: 0,
                },
                Err::<ObjectId, _>(error),
            );
        }
        match (reader.outcome(vec![is_one_of(fruit(), tree)], None), answer) {
            (Progress::Ran(run), Some(answer)) => {
                assert_eq!(format!("{:?}", run.finish()), answer, "{error:?}");
            }
            (Progress::Abandoned(_), None) => {}
            (outcome, answer) => panic!("{error:?}: {outcome:?}, not {answer:?}"),
        }
    }
}

/// A step on a window kept in its own batch fetches the window's object,
/// and the fetch's error is the step's: gone is not there, and a failure
/// fails it with its kind. No fetch answers a defect.
#[test]
fn a_fetch_for_a_step_on_a_window_kept_in_its_batch_answers_its_error() {
    let cases = [
        (CallError::Gone(GoneBy::Check), "NotThere(Object)"),
        (
            CallError::Failed(AppFailure::Unreadable),
            "Failed(Call(Unreadable))",
        ),
    ];
    for (error, answer) in cases {
        let mut reader = Reader::new();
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
            Err::<ObjectId, _>(error),
        );
        let first_child = Op::PathFrom(BatchStep::boxed(PathFrom::Raw {
            start: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
            path: RawPath::of([Relation::Move(StepMove::FirstChild)]),
            reads: NodeReads::always(ReadSet::new()),
        }));
        let outcomes = reader.ask(vec![read(tree(), Vec::new()), first_child]);
        let [StepOutcome::Done(_), child] = outcomes.as_slice() else {
            panic!("{error:?}: {outcomes:?}");
        };
        assert_eq!(format!("{child:?}"), answer, "{error:?}");
    }
}

/// A kept window whose handle Windows gave to a window of another process
/// is not the subject, with no fetch, though the client object at its
/// handle would compare equal; named again, it is gone by its id.
#[test]
fn a_kept_window_whose_handle_was_reused_is_gone_with_no_fetch() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, (TREE, "SysTreeView32", REUSER), true);
    replaces_tree(script, REUSER);
    let client = Subject::<MsaaNodeRef>::event(
        MsaaIds {
            window: TREE,
            object: objid::CLIENT,
            child: 0,
        },
        Redirect::No,
    )
    .into();
    let outcomes = reader.ask(vec![is_one_of(client, tree.clone())]);
    assert_eq!(format!("{outcomes:?}"), "[Done(IsOneOf(None))]");
    // The subject alone, which is at the kept window's ids.
    assert_eq!(reader.script().fetches(TREE, objid::CLIENT), 1);
    reader.worker.platform.take_counts();
    place(reader.script(), (TREE, "SysTreeView32", REUSER), true);
    let outcomes = reader.ask(vec![read(Subject::from(&tree), Vec::new())]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Id)]");
    assert_eq!(reader.worker.platform.take_counts().msaa, 0);
}

/// A walk that meets an earlier stop before it would compare a kept
/// window fetches no object for the window: from "Fruit", its parent is
/// met as the kept client object by NVDA's equality of MSAA objects, the
/// same window, identity, location, role and name
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py`, `_isEqual`).
#[test]
fn a_walk_that_meets_an_earlier_stop_fetches_no_kept_window() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<33>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("folders")),
    );
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, true);
    let client = Subject::<MsaaNodeRef>::event(
        MsaaIds {
            window: TREE,
            object: objid::CLIENT,
            child: 0,
        },
        Redirect::No,
    )
    .into();
    let outcomes = reader.ask(vec![read(client, Vec::new())]);
    let [StepOutcome::Done(client)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let client = node(client);
    reader.fetches_fruit(true);
    let script = reader.script();
    let at = Some(
        MsaaIds {
            window: TREE,
            object: objid::CLIENT,
            child: 5,
        }
        .event_ids(),
    );
    let held = HeldIds {
        event: at,
        held_child: 5,
    };
    // A simple child's parent is its object at child 0, with no call.
    script.object_ids(el("fruit"), held);
    script.object_child(el("fruit"), 0, el("parent"));
    replaces_tree(script, NOTEPAD);
    let unaddressed = HeldIds {
        event: None,
        held_child: 0,
    };
    script.object_ids(el("parent"), unaddressed);
    script.object_ids(el("folders"), CLIENT);
    script.same_object(el("parent"), el("folders"), false);
    script.object_identity(el("parent"), None::<Vec<u8>>);
    script.object_identity(el("folders"), None::<Vec<u8>>);
    let fields = [
        (Field::Location, Value::I4s(vec![1, 2, 3, 4])),
        (Field::Role, Value::I4(role::OUTLINE)),
        (
            Field::Text(TextField::Name),
            Value::Text("Folders".to_owned()),
        ),
    ];
    for (field, value) in fields {
        for object in ["parent", "folders"] {
            script.field(el(object), field, Ok::<_, CallError>(value.clone()));
        }
    }
    let walk = Ancestors::Raw {
        start: fruit(),
        up: UpBy::Parent,
        include_start: false,
        stop: WalkStop {
            before: vec![Known::Node(client), Known::Node(tree)],
            ..WalkStop::default()
        },
        reads: NodeReads::always(ReadSet::new()),
    };
    // A walk that met a node Core knows found it, with no node read, so a
    // later step whose condition is that it found none is skipped.
    let unless_met = Op::from(BatchStep {
        step: Read {
            subject: super::tree(),
            set: ReadSet::new(),
        },
        when: Some(Condition {
            test: StepHolds {
                on: StepPlace(0),
                check: Check::Found,
            },
            negated: true,
        }),
    });
    let outcomes = reader.ask(vec![Op::Ancestors(BatchStep::boxed(walk)), unless_met]);
    let ended = "[Done(Ancestors(ReaderCrossingWalkAnswer { nodes: [], end: Before(0), probes: [] })), Skipped]";
    assert_eq!(format!("{outcomes:?}"), ended);
    // The client object alone, which was read first and is at the window's ids.
    assert_eq!(reader.script().fetches(TREE, objid::CLIENT), 1);
}

/// A walk that includes its subject compares the subject first: a client
/// object that is the kept one, by NVDA's equality of their COM objects,
/// is met at once, with nothing walked.
#[test]
fn a_walk_whose_subject_is_a_known_node_meets_it_with_nothing_walked() {
    let mut reader = Reader::new();
    let client_ids = MsaaIds {
        window: TREE,
        object: objid::CLIENT,
        child: 0,
    };
    let client = || Subject::<MsaaNodeRef>::event(client_ids, Redirect::No).into();
    let script = reader.script();
    script.object(client_ids, Ok::<_, CallError>(el("folders")));
    script.object_window(el("folders"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, true);
    let outcomes = reader.ask(vec![read(client(), Vec::new())]);
    let [StepOutcome::Done(kept)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let kept = node(kept);
    let script = reader.script();
    script.object(client_ids, Ok::<_, CallError>(el("folders again")));
    script.object_window(el("folders again"), Ok::<_, CallError>(TREE));
    place(script, IN_TREE, false);
    script.object_ids(el("folders again"), CLIENT);
    script.object_ids(el("folders"), CLIENT);
    script.same_object(el("folders again"), el("folders"), true);
    let walk = Ancestors::Raw {
        start: client(),
        up: UpBy::Parent,
        include_start: true,
        stop: WalkStop {
            before: vec![Known::Node(kept)],
            ..WalkStop::default()
        },
        reads: NodeReads::always(ReadSet::new()),
    };
    let outcomes = reader.ask(vec![Op::Ancestors(BatchStep::boxed(walk))]);
    let ended =
        "[Done(Ancestors(ReaderCrossingWalkAnswer { nodes: [], end: Before(0), probes: [] }))]";
    assert_eq!(format!("{outcomes:?}"), ended);
}
