//! What a path from a node answers: each of NVDA's relations, in each API.

use super::super::calls_tests::{DESKTOP, NOTEPAD, Reader, facts, place};
use super::{along, always, at, moved, read_of};
use crate::platform::{Ancestor, Condition, Step};
use crate::platform::{CallError, GoneBy, Stepped, Value};
use crate::scripted::{Script, el};
use crate::values::uia::{NAME, NATIVE_WINDOW, SELECTED_ITEMS};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, ReadSet, Redirect, StepOutcome, Subject,
};
use verbatim_protocol::peer::walk::{
    NamedChild, NodeReads, PathFrom, RawPath, Relation, StepMove, UiaControllerFor,
};
use verbatim_protocol::peer::walk_answers::{ReaderNodeAnswer, ReaderPathAnswer};
use verbatim_protocol::peer::{CoreRef, MsaaNodeRef};
use verbatim_protocol::peer::{NodeRef, UiaNode};
use verbatim_windows_calls::api::msaa::{NavDir, Reached};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::object::ObjectId;

/// The node the one path a batch answered leads to.
fn reached(outcomes: &[StepOutcome]) -> &ReaderNodeAnswer<NodeRef> {
    let [StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(node)))] = outcomes else {
        panic!("{outcomes:?}");
    };
    node
}

/// A UI Automation child that is its own window's root, in another window,
/// is read in that window's API, as NVDA's `correctAPIForRelation` gives it
/// (`nvda/source/NVDAObjects/UIA/__init__.py` 2130 to 2134): here an edit
/// window read through MSAA, so its window object, as `IAccessible` gives a
/// relation other than the parent
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 572 to 575).
#[test]
fn a_ui_automation_child_that_is_another_windows_root_changes_api() {
    let mut reader = Reader::new();
    let script = reader.script();
    let pane = (WindowHandle::of::<34>(), "Fruit", NOTEPAD);
    script.window(WindowHandle::of::<34>(), facts("Fruit", NOTEPAD));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    place(script, pane, true);
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Raw,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("inner"))),
    );
    script.caches("inner", NATIVE_WINDOW, &Value::I4(35));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<35>(), false);
    script.window(WindowHandle::of::<35>(), facts("Edit", NOTEPAD));
    script.ancestor(
        WindowHandle::of::<35>(),
        Ancestor::Root,
        Some(WindowHandle::of::<35>()),
    );
    script.window(WindowHandle::of::<35>(), facts("Edit", NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<35>(),
            object: objid::WINDOW,
            child: 0,
        },
        Ok::<_, CallError>(el("window")),
    );
    place(script, (WindowHandle::of::<35>(), "Edit", NOTEPAD), false);
    let start = Subject::<CoreRef<UiaNode>>::window(WindowHandle::of::<34>()).into();
    let first_child = moved(start, StepMove::FirstChild, &[]);
    let outcomes = reader.ask(vec![first_child]);
    let window = reached(&outcomes);
    assert_eq!(at(window).handle, WindowHandle::of::<35>());
    assert!(reader.worker.platform.world().done());
}

/// The relation `relation` of the list item at child `child` of window
/// 52's client, its object `item`, scripted by `steps` after the subject's
/// own read: the child id of the object it reached.
fn msaa_related(child: i32, step: StepMove, steps: impl FnOnce(&mut Script)) -> Option<i32> {
    msaa_reached(child, Relation::Move(step), steps)
}

/// [`msaa_related`] along any relation.
fn msaa_reached(child: i32, relation: Relation, steps: impl FnOnce(&mut Script)) -> Option<i32> {
    let list = MsaaIds {
        window: WindowHandle::of::<52>(),
        object: objid::CLIENT,
        child,
    };
    let mut reader = Reader::new();
    let script = reader.script();
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: objid::CLIENT,
            child,
        },
        Ok::<_, CallError>(el("item")),
    );
    script.object_window(el("item"), Ok::<_, CallError>(WindowHandle::of::<52>()));
    place(
        script,
        (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
        true,
    );
    steps(script);
    let item = Subject::<MsaaNodeRef>::event(list, Redirect::No).into();
    let related = along(item, relation, &[PropertyId::MsaaAddress]);
    let outcomes = reader.ask(vec![related]);
    assert!(
        reader.worker.platform.world().done(),
        "every scripted call made"
    );
    let read = match outcomes.as_slice() {
        [StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(read)))] => read,
        [StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Missed { at: 0 }))] => return None,
        _ => panic!("{outcomes:?}"),
    };
    match read.values.0.as_slice() {
        [
            verbatim_protocol::peer::PropertyRead {
                value: Ok(Some(verbatim_model::property::PropertyValue::MsaaAddress(ids))),
                ..
            },
        ] => Some(ids.held_child),
        values => panic!("{values:?}"),
    }
}

/// NVDA's MSAA relations (`nvda/source/NVDAObjects/IAccessible/__init__.py`
/// 1263 to 1369): one `accNavigate` from the object's child id, a child id
/// it answers kept only past the object's own for the next sibling, and
/// none for a simple child's first child; at child 0 a first child that
/// `accNavigate` does not give is `AccessibleChildren`'s.
#[test]
fn an_msaa_relation_is_one_navigation_from_the_objects_child_id() {
    let next = msaa_related(2, StepMove::Next, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 2,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Next),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(3)),
        );
        script.object_child(el("item"), 3, el("third"));
        place(
            script,
            (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
            false,
        );
        script.object_ids(
            el("third"),
            HeldIds {
                event: None,
                held_child: 3,
            },
        );
    });
    assert_eq!(next, Some(3));
    let backwards = msaa_related(2, StepMove::Next, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 2,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Next),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(1)),
        );
    });
    assert_eq!(backwards, None);
    let simple = msaa_related(2, StepMove::FirstChild, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 2,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::FirstChild),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(1)),
        );
    });
    assert_eq!(simple, None);
    let by_children = msaa_related(0, StepMove::FirstChild, |script| {
        script.object_ids(
            el("item"),
            HeldIds {
                event: None,
                held_child: 0,
            },
        );
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::FirstChild),
            Ok::<_, CallError>(Stepped::<ObjectId>::Nothing),
        );
        script.object_step(
            el("item"),
            Step::FirstOfChildren,
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(1)),
        );
        script.object_child(el("item"), 1, el("first"));
        place(
            script,
            (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
            false,
        );
        script.object_ids(
            el("first"),
            HeldIds {
                event: None,
                held_child: 1,
            },
        );
    });
    assert_eq!(by_children, Some(1));
}

/// NVDA's MSAA relations that reach an object rather than a child id
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1263 to 1369): a
/// previous sibling in the object's own window is read there; a child in a
/// window not below the object's, where the object is not the desktop's,
/// is none (1329 to 1333); a previous sibling's child id not before the
/// object's own is none; and at child 0 a last child neither
/// `accNavigate` nor `AccessibleChildren` gives is none.
#[test]
fn an_msaa_relation_to_an_object_is_read_in_its_window() {
    let at = |child| HeldIds {
        event: None,
        held_child: child,
    };
    let previous = msaa_related(2, StepMove::Previous, |script| {
        script.object_ids(el("item"), at(2));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Previous),
            Ok::<_, CallError>(Stepped::Object(el("before"))),
        );
        script.object_window(el("before"), Ok::<_, CallError>(WindowHandle::of::<52>()));
        place(
            script,
            (WindowHandle::of::<52>(), "SysListView32", NOTEPAD),
            false,
        );
        script.object_ids(el("before"), at(0));
    });
    assert_eq!(previous, Some(0));
    let elsewhere = msaa_related(0, StepMove::FirstChild, |script| {
        script.object_ids(el("item"), at(0));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::FirstChild),
            Ok::<_, CallError>(Stepped::Object(el("popup"))),
        );
        script.object_window(el("popup"), Ok::<_, CallError>(WindowHandle::of::<60>()));
        script.ancestor(WindowHandle::of::<60>(), Ancestor::Parent, None);
    });
    assert_eq!(elsewhere, None);
    let after = msaa_related(2, StepMove::Previous, |script| {
        script.object_ids(el("item"), at(2));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::Previous),
            Ok::<_, CallError>(Stepped::<ObjectId>::Child(3)),
        );
    });
    assert_eq!(after, None);
    let no_last = msaa_related(0, StepMove::LastChild, |script| {
        script.object_ids(el("item"), at(0));
        script.object_step(
            el("item"),
            Step::Navigate(NavDir::LastChild),
            Ok::<_, CallError>(Stepped::<ObjectId>::Nothing),
        );
        script.object_step(
            el("item"),
            Step::LastOfChildren,
            Ok::<_, CallError>(Stepped::<ObjectId>::Nothing),
        );
    });
    assert_eq!(no_last, None);
}

/// A number `accNavigate` answers for the sibling of an object at child 0 is a
/// child of the object's parent (`nvda/source/IAccessibleHandler/__init__.py`
/// 500 to 506), read in the parent's window; with no parent, or a parent read
/// that fails, there is none; and a number for a simple child is its own
/// object's.
#[test]
fn a_number_for_an_objects_sibling_is_a_child_of_its_parent() {
    const LIST: WindowHandle = WindowHandle::of::<52>();
    let at = |child| HeldIds {
        event: None,
        held_child: child,
    };
    let sibling = |step, direction, parent: Result<Option<ObjectId>, CallError>| {
        msaa_related(0, step, |script| {
            script.object_ids(el("item"), at(0));
            script.object_step(
                el("item"),
                Step::Navigate(direction),
                Ok::<_, CallError>(Stepped::<ObjectId>::Child(4)),
            );
            let named = matches!(parent, Ok(Some(_)));
            script.object_parent(el("item"), parent);
            if named {
                script.object_child(el("above"), 4, el("fourth"));
                script.object_window(el("fourth"), Ok::<_, CallError>(LIST));
                place(script, (LIST, "SysListView32", NOTEPAD), false);
                script.object_ids(el("fourth"), at(4));
            }
        })
    };
    for (step, direction) in [
        (StepMove::Next, NavDir::Next),
        (StepMove::Previous, NavDir::Previous),
    ] {
        assert_eq!(sibling(step, direction, Ok(Some(el("above")))), Some(4));
        assert_eq!(sibling(step, direction, Ok(None)), None);
        let failed = CallError::Failed(AppFailure::Unreadable);
        assert_eq!(sibling(step, direction, Err(failed)), None);
    }
}

/// An `accNavigate` that fails, or answers the number 0, names nothing: a
/// first or last child is then `AccessibleChildren`'s, whose failure is none,
/// and a sibling is none
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1263 to 1347).
#[test]
fn a_failed_navigation_leaves_the_child_to_the_children() {
    const LIST: WindowHandle = WindowHandle::of::<52>();
    let at = |child| HeldIds {
        event: None,
        held_child: child,
    };
    let failed = || Err::<Stepped<ObjectId>, _>(CallError::Failed(AppFailure::Unreadable));
    for navigated in [failed(), Ok(Stepped::Child(0))] {
        for (step, direction, one) in [
            (
                StepMove::FirstChild,
                NavDir::FirstChild,
                Step::FirstOfChildren,
            ),
            (StepMove::LastChild, NavDir::LastChild, Step::LastOfChildren),
        ] {
            let reached = msaa_related(0, step, |script| {
                script.object_ids(el("item"), at(0));
                script.object_step(el("item"), Step::Navigate(direction), navigated.clone());
                script.object_step(
                    el("item"),
                    one,
                    Ok::<_, CallError>(Stepped::<ObjectId>::Child(1)),
                );
                script.object_child(el("item"), 1, el("only"));
                place(script, (LIST, "SysListView32", NOTEPAD), false);
                script.object_ids(el("only"), at(1));
            });
            assert_eq!(reached, Some(1), "{step:?} {navigated:?}");
            let neither = msaa_related(0, step, |script| {
                script.object_ids(el("item"), at(0));
                script.object_step(el("item"), Step::Navigate(direction), navigated.clone());
                script.object_step(el("item"), one, failed());
            });
            assert_eq!(neither, None, "{step:?} {navigated:?}");
        }
        let sibling = msaa_related(0, StepMove::Next, |script| {
            script.object_ids(el("item"), at(0));
            script.object_step(el("item"), Step::Navigate(NavDir::Next), navigated.clone());
        });
        assert_eq!(sibling, None, "{navigated:?}");
    }
}

/// The child an object names as focused or as selected is reached as the object
/// names it, by its child id or as an object of its own: itself or nothing is
/// no child, a simple child is not asked, and a call that fails gives none, as
/// HTML Help's index fails its focus and answers its selection
/// (`nvda/source/NVDAObjects/IAccessible/hh.py` 31 to 43).
#[test]
fn a_child_an_object_names_is_reached_as_it_names_it() {
    const LIST: WindowHandle = WindowHandle::of::<52>();
    let held = |held_child| HeldIds {
        event: None,
        held_child,
    };
    let focused = |answer: Result<Option<ObjectId>, CallError>| {
        msaa_reached(0, Relation::Names(NamedChild::Focused), |script| {
            let named = matches!(answer, Ok(Some(named)) if named != el("item"));
            script.object_ids(el("item"), held(0));
            script.object_focus(el("item"), answer);
            if named {
                script.object_window(el("row"), Ok::<_, CallError>(LIST));
                place(script, (LIST, "SysListView32", NOTEPAD), false);
                script.object_ids(el("row"), held(0));
            }
        })
    };
    assert_eq!(focused(Ok(Some(el("row")))), Some(0));
    assert_eq!(focused(Ok(Some(el("item")))), None);
    assert_eq!(focused(Ok(None)), None);
    let failed = CallError::Failed(AppFailure::Unreadable);
    assert_eq!(focused(Err(failed)), None);
    let selected = |answer| {
        msaa_reached(0, Relation::Names(NamedChild::Selected), |script| {
            script.object_ids(el("item"), held(0));
            script.object_selection(el("item"), Ok::<_, CallError>(answer));
        })
    };
    assert_eq!(selected(Reached::Nothing), None);
    assert_eq!(selected(Reached::Child(0)), None);
    let simple = msaa_reached(4, Relation::Names(NamedChild::Selected), |script| {
        script.object_ids(el("item"), held(4));
    });
    assert_eq!(simple, None);
}

/// Two paths of one request that go one way walk it once, whatever its relations are:
/// one that goes on from where the other ends, before it or after it, and one that ends
/// where both do. A relation that gives no node is not asked again either. Each script
/// answers every call once.
#[test]
fn paths_that_go_one_way_walk_it_once() {
    let held = HeldIds {
        event: None,
        held_child: 0,
    };
    let ask = |ways: &[&[Relation]], steps: &dyn Fn(&mut Script)| {
        let mut reader = Reader::new();
        let script = reader.script();
        let window = WindowHandle::of::<52>();
        let ids = MsaaIds {
            window,
            object: objid::CLIENT,
            child: 0,
        };
        script.object(ids, Ok::<_, CallError>(el("item")));
        script.object_window(el("item"), Ok::<_, CallError>(window));
        place(script, (window, "SysListView32", NOTEPAD), true);
        script.object_ids(el("item"), held);
        steps(script);
        let paths = ways.iter().map(|way| {
            let path = RawPath::try_from(way.to_vec()).expect("a path");
            Op::PathFrom(BatchStep::boxed(PathFrom::Raw {
                start: Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
                path,
                reads: always(&[]),
            }))
        });
        let outcomes = reader.ask(paths.collect());
        assert!(reader.worker.platform.world().done(), "{outcomes:?}");
        let counted = reader.worker.platform.take_counts().msaa;
        let ends = outcomes.iter().map(|outcome| match outcome {
            StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(_))) => None,
            StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Missed { at })) => Some(*at),
            other => panic!("{other:?}"),
        });
        (ends.collect::<Vec<_>>(), counted)
    };
    let step = Relation::Move(StepMove::FirstChild);
    for first in [step, Relation::Names(NamedChild::Selected)] {
        let to = |script: &mut Script, gives: bool| {
            if first == step {
                let to = if gives {
                    Stepped::Object(el("row"))
                } else {
                    Stepped::Nothing
                };
                script.object_step(
                    el("item"),
                    Step::Navigate(NavDir::FirstChild),
                    Ok(Stepped::Nothing),
                );
                script.object_step(el("item"), Step::FirstOfChildren, Ok(to));
            } else {
                let to = if gives {
                    Reached::Object(el("row"))
                } else {
                    Reached::Nothing
                };
                script.object_selection(el("item"), Ok::<_, CallError>(to));
            }
            if gives {
                let window = WindowHandle::of::<52>();
                script.object_window(el("row"), Ok::<_, CallError>(window));
                script.object_ids(el("row"), held);
            }
        };
        let further = |script: &mut Script| {
            to(script, true);
            script.object_step(
                el("row"),
                Step::Navigate(NavDir::Next),
                Ok(Stepped::Object(el("next"))),
            );
            script.object_window(el("next"), Ok::<_, CallError>(WindowHandle::of::<52>()));
            script.object_ids(el("next"), held);
        };
        let next = Relation::Move(StepMove::Next);
        let alone = ask(&[&[first, next]], &further);
        for ways in [
            &[&[first][..], &[first, next]][..],
            &[&[first, next], &[first]],
            &[&[first, next], &[first, next]],
        ] {
            let (ends, counted) = ask(ways, &further);
            assert_eq!(ends, [None, None], "{ways:?}");
            assert_eq!(counted, alone.1, "{ways:?}");
        }
        let nothing = |script: &mut Script| to(script, false);
        let alone = ask(&[&[first]], &nothing);
        let both = ask(&[&[first], &[first, next]], &nothing);
        assert_eq!((both.0, both.1), (vec![Some(0), Some(0)], alone.1));
    }
}

/// An element that two paths end at is asked for once and read for each of them, since
/// its cache holds what one of them reads.
#[test]
fn an_element_two_paths_end_at_is_read_for_each() {
    let mut reader = Reader::new();
    let start = from_pane(reader.script(), true);
    let again = Subject::<CoreRef<UiaNode>>::window(WindowHandle::of::<34>()).into();
    let script = reader.script();
    let two = || Ok::<_, CallError>(el("two"));
    script.elements(el("pane"), SELECTED_ITEMS, Ok(vec![el("two")]));
    script.refresh(el("two"), &[NATIVE_WINDOW], two());
    script.refresh(el("two"), &[NAME, NATIVE_WINDOW], two());
    script.caches("two", NATIVE_WINDOW, &Value::I4(34));
    script.caches("two", NAME, &Value::Text("b".to_owned()));
    let selected = Relation::Names(NamedChild::Selected);
    let outcomes = reader.ask(vec![
        along(start, selected, &[]),
        along(again, selected, &[PropertyId::Name]),
    ]);
    assert!(reader.worker.platform.world().done(), "{outcomes:?}");
    let named = format!("{:?}", outcomes[1]);
    assert!(named.contains("Text(\"b\")"), "{named}");
}

/// The child an element names as selected is the first its selection gives, read
/// in the API of its window as any relation is; one with none selected, or whose
/// selection or first selected element cannot be read, names none. An element
/// names no focused child and is not asked for one.
#[test]
fn a_child_an_element_names_as_selected_is_its_selections_first() {
    let named = |which, steps: &dyn Fn(&mut Script)| {
        let mut reader = Reader::new();
        let start = from_pane(reader.script(), true);
        steps(reader.script());
        let outcomes = reader.ask(vec![along(start, Relation::Names(which), &[])]);
        assert!(reader.worker.platform.world().done());
        format!("{outcomes:?}")
    };
    let selected = |answer: Result<Vec<_>, CallError>, first: Option<Result<_, CallError>>| {
        named(NamedChild::Selected, &|script| {
            script.elements(el("pane"), SELECTED_ITEMS, answer.clone());
            if let Some(first) = first {
                let given = first.is_ok();
                script.refresh(el("two"), &[NATIVE_WINDOW], first);
                if given {
                    script.caches("two", NATIVE_WINDOW, &Value::I4(34));
                }
            }
        })
    };
    let missed = "[Done(PathFrom(Missed { at: 0 }))]";
    let some = || Ok(["two", "three"].map(el).to_vec());
    let unread = || CallError::Failed(AppFailure::Unreadable);
    let node = format!("[Done(PathFrom(Node({})))]", read_of(0, 34));
    assert_eq!(selected(some(), Some(Ok(el("two")))), node);
    assert_eq!(selected(Ok(Vec::new()), None), missed);
    assert_eq!(selected(Err(unread()), None), missed);
    assert_eq!(selected(some(), Some(Err(unread()))), missed);
    assert_eq!(named(NamedChild::Focused, &|_| {}), missed);
}

/// Scripts Notepad's pane, window 34's element, `first` of the answer to
/// name Notepad, and gives it as a walk's start.
fn from_pane(script: &mut Script, first: bool) -> Subject<NodeRef> {
    let pane = WindowHandle::of::<34>();
    script.window(pane, facts("Fruit", NOTEPAD));
    script.window_element(pane, &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    place(script, (pane, "Fruit", NOTEPAD), first);
    Subject::<CoreRef<UiaNode>>::window(pane).into()
}

/// The elements a UI Automation element's controller-for names, each read
/// as a node, as NVDA's `controllerFor` gives them
/// (`nvda/source/NVDAObjects/UIA/__init__.py` 2349 to 2362); one that
/// cannot be read names none.
#[test]
fn a_controller_for_names_the_elements_it_controls() {
    let controls = || {
        Op::UiaControllerFor(BatchStep::boxed(UiaControllerFor {
            start: Subject::<CoreRef<UiaNode>>::window(WindowHandle::of::<34>()),
            reads: NodeReads::always(ReadSet::of_an_element(&[])),
        }))
    };
    let mut reader = Reader::new();
    from_pane(reader.script(), true);
    let script = reader.script();
    let named = Ok(["list", "menu"].map(el).to_vec());
    script.elements(el("pane"), crate::values::uia::CONTROLLER_FOR, named);
    for element in ["list", "menu"] {
        script.refresh(el(element), &[NATIVE_WINDOW], Ok(el(element)));
        script.caches(element, NATIVE_WINDOW, &Value::I4(34));
    }
    let outcomes = reader.ask(vec![controls()]);
    let [StepOutcome::Done(Done::UiaControllerFor(named))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(named.len(), 2);
    let mut reader = Reader::new();
    from_pane(reader.script(), true);
    let unread = Err(CallError::Failed(AppFailure::Unreadable));
    let script = reader.script();
    script.elements(el("pane"), crate::values::uia::CONTROLLER_FOR, unread);
    let outcomes = reader.ask(vec![controls()]);
    assert_eq!(format!("{outcomes:?}"), "[Done(UiaControllerFor([]))]");
}

/// A path takes its relations in order, reading nothing of the nodes
/// between, and says which of them gave none: at an edge, or where its call
/// failed. One that timed out fails the step. A path of none is its start.
#[test]
fn a_path_is_its_relations_in_order_and_says_which_gave_none() {
    let to = |script: &mut Script, from, step, answer| {
        script.walk(el(from), step, &Condition::Raw, &[NATIVE_WINDOW], answer);
    };
    let path = |start, relations: &[StepMove]| {
        let relations: Vec<_> = relations.iter().copied().map(Relation::Move).collect();
        Op::PathFrom(BatchStep::boxed(PathFrom::Raw {
            start,
            path: RawPath::try_from(relations).expect("ten at most"),
            reads: always(&[]),
        }))
    };
    let mut reader = Reader::new();
    let start = from_pane(reader.script(), true);
    let script = reader.script();
    to(script, "pane", TreeStep::LastChild, Ok(Some(el("last"))));
    script.caches("last", NATIVE_WINDOW, &Value::I4(34));
    to(script, "last", TreeStep::Previous, Ok(Some(el("before"))));
    script.caches("before", NATIVE_WINDOW, &Value::I4(34));
    let outcomes = reader.ask(vec![path(
        start,
        &[StepMove::LastChild, StepMove::Previous],
    )]);
    assert_eq!(format!("{:?}", reached(&outcomes)), read_of(0, 34));

    let ends = [
        (Ok(None), "Done(PathFrom(Missed { at: 1 }))"),
        (
            Err(CallError::Failed(AppFailure::Unreadable)),
            "Done(PathFrom(Missed { at: 1 }))",
        ),
        (
            Err(CallError::Gone(GoneBy::Check)),
            "Done(PathFrom(Missed { at: 1 }))",
        ),
        (
            Err(CallError::Failed(AppFailure::TimedOut)),
            "Failed(Call(TimedOut))",
        ),
    ];
    for (end, answer) in ends {
        let mut reader = Reader::new();
        let start = from_pane(reader.script(), true);
        let script = reader.script();
        to(script, "pane", TreeStep::LastChild, Ok(Some(el("last"))));
        script.caches("last", NATIVE_WINDOW, &Value::I4(34));
        to(script, "last", TreeStep::Next, end);
        let outcomes = reader.ask(vec![path(start, &[StepMove::LastChild, StepMove::Next])]);
        assert_eq!(format!("{:?}", outcomes[0]), answer, "{end:?}");
    }

    let mut reader = Reader::new();
    let start = from_pane(reader.script(), true);
    let outcomes = reader.ask(vec![path(start, &[])]);
    assert_eq!(format!("{:?}", reached(&outcomes)), read_of(0, 34));
}
