//! A walk up where the application gives no parent: it goes on by window, as
//! NVDA's does (`nvda/source/NVDAObjects/window/__init__.py` 287 to 293), and
//! ends only at an application that did not answer in time.

use super::super::calls_tests::{DESKTOP, NOTEPAD, Reader, facts, notepad, place};
use super::ancestors::{walk_from_box, walked, walks_on_from_form};
use super::paths::reached;
use super::{BOX, FORM, OWN, WHOLE, always, at, moved, msaa_ids, place_in, up_from};
use crate::platform::Value;
use crate::platform::{Ancestor, CallError, Condition, GoneBy};
use crate::scripted::{Script, el};
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Backend, Pid, StateSet, ThreadId, WindowHandle};
use verbatim_protocol::peer::batch::{BatchStep, Known, Op, Subject, Verdict};
use verbatim_protocol::peer::walk::{Ancestors, StepMove, Steps, UpBy, WalkStop};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd as WalkEnd,
};
use verbatim_protocol::peer::{
    AppFailure, CoreRef, MsaaNodeRef, NoAnswer, NodeRef, ReaderNodeRef, UiaNode,
};
use verbatim_window_facts::{PlainFacts, PlainRead, WindowNow};
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::gone::RPC_E_CALL_CANCELED;
use verbatim_windows_calls::object::ObjectId;

const E_FAIL: i32 = 0x8000_4005_u32.cast_signed();

/// Every way a parent is not given but in time.
fn not_given() -> [CallError; 3] {
    [
        CallError::Failed(AppFailure::of_code(E_FAIL)),
        CallError::Failed(AppFailure::Unreadable),
        CallError::Gone(GoneBy::Check),
    ]
}

/// The handles of the windows the walk's nodes are in, `true` for a plain one.
fn windows(walked: &ReaderCrossingWalkAnswer) -> Vec<(WindowHandle, bool)> {
    let nodes = walked.nodes.iter();
    let window = |node: &_| matches!(node, ReaderNodeRef::Window(_));
    nodes
        .map(|read| (at(read).handle, window(&read.node)))
        .collect()
}

/// Scripts the edit box's client object, and its `accParent`'s answer.
fn box_whose_parent(script: &mut Script, parent: Result<Option<ObjectId>, CallError>) {
    let client = msaa_ids(51, objid::CLIENT, 0).expect("ids");
    script.object(client, Ok::<_, CallError>(el("box")));
    script.object_window(el("box"), Ok::<_, CallError>(BOX.0));
    place_in(script, BOX, 50);
    script.program(Pid::of::<8120>(), notepad());
    script.object_ids(el("box"), WHOLE);
    script.object_address(el("box"), msaa_ids(51, objid::CLIENT, 0));
    script.object_parent(el("box"), parent);
}

/// Scripts the step from window `from` to its parent window, `to`.
fn goes_up(script: &mut Script, from: WindowHandle, to: WindowHandle) {
    script.ancestor(from, Ancestor::Parent, Some(to));
    script.desktop(Some(DESKTOP));
}

/// Scripts `window`, of `class`, whose own object the step into it fails to
/// fetch with `error`, up to that fetch.
fn unfetched(script: &mut Script, (window, class, _): (WindowHandle, &str, Pid), error: CallError) {
    script.hung(window, false);
    script.window(window, facts(class, NOTEPAD));
    let client = msaa_ids(window.get(), objid::CLIENT, 0).expect("ids");
    script.object(client, Err::<ObjectId, _>(error));
}

/// A visible window titled `title`.
fn titled(title: &str) -> PlainRead {
    PlainRead::Found(PlainFacts {
        text: title.to_owned(),
        visible: true,
        disabled: false,
        multiline: false,
    })
}

/// The verdicts that both windows are read through MSAA.
fn judged() -> Vec<verbatim_protocol::peer::batch::Verdict> {
    vec![super::msaa_verdict(50), super::msaa_verdict(51)]
}

/// An object whose `accParent` fails goes on from its window's parent window
/// (`nvda/source/IAccessibleHandler/__init__.py` 472 to 490,
/// `nvda/source/NVDAObjects/IAccessible/__init__.py` 1242 to 1261), past its
/// own window's object, and so does one whose parent names no window.
#[test]
fn a_failed_msaa_parent_goes_on_from_the_window_above() {
    for error in not_given() {
        for in_no_window in [false, true] {
            let mut reader = Reader::new();
            let script = reader.script();
            if in_no_window {
                box_whose_parent(script, Ok(Some(el("stray"))));
                script.object_window(el("stray"), Err::<WindowHandle, _>(error));
            } else {
                box_whose_parent(script, Err(error));
            }
            goes_up(script, BOX.0, FORM.0);
            walks_on_from_form(script, false);
            let walk = walk_from_box(WalkStop::default(), &[]);
            let outcomes = reader.ask_judged(vec![walk], judged());
            let walked = walked(&outcomes);
            assert_eq!(windows(walked), [(FORM.0, false); 2], "{error:?}");
            assert_eq!(walked.end, WalkEnd::Exhausted);
        }
    }
}

/// An application that did not answer in time is asked nothing more: the walk
/// ends, naming the window above, where NVDA goes on by window. An MSAA call
/// has no time limit, and one that hangs ends cancelled.
#[test]
fn a_parent_not_answered_in_time_ends_the_walk() {
    let above = Some(FORM.0);
    let ended = |error, why| {
        let mut reader = Reader::new();
        let script = reader.script();
        box_whose_parent(script, Err(error));
        script.ancestor(BOX.0, Ancestor::Parent, above);
        let outcomes = reader.ask(vec![walk_from_box(WalkStop::default(), &[])]);
        let walked = walked(&outcomes);
        assert_eq!(windows(walked), []);
        assert_eq!(walked.end, WalkEnd::ParentFailed { why, from: above });
    };
    let cancelled = AppFailure::of_code(RPC_E_CALL_CANCELED);
    for failure in [cancelled, AppFailure::TimedOut] {
        ended(CallError::Failed(failure), NoAnswer::Failed(failure));
    }

    let mut reader = Reader::new();
    let timed_out = CallError::Failed(AppFailure::TimedOut);
    let start = pane_whose_parent(reader.script(), PANE, Err(timed_out));
    reader.script().ancestor(PANE, Ancestor::Parent, above);
    let outcomes = reader.ask(vec![up_from(start, WalkStop::default(), &[])]);
    let end = WalkEnd::ParentFailed {
        why: NoAnswer::Failed(AppFailure::TimedOut),
        from: above,
    };
    assert_eq!(walked(&outcomes).end, end);
}

const PANE: WindowHandle = WindowHandle::of::<34>();

/// Scripts the element of `window`, a pane, and its parent's answer, and gives
/// it as a walk's start.
fn pane_whose_parent(
    script: &mut Script,
    window: WindowHandle,
    parent: Result<Option<ObjectId>, CallError>,
) -> Subject<NodeRef> {
    script.window(window, facts("Fruit", NOTEPAD));
    script.window_element(window, OWN, Ok::<_, CallError>(el("pane")));
    place(script, (window, "Fruit", NOTEPAD), true);
    let cache = crate::values::cache_for(&super::ReadSet::of(&[]).of_uia());
    script.walk(
        el("pane"),
        TreeStep::Parent,
        &Condition::Raw,
        &cache,
        parent,
    );
    Subject::<CoreRef<UiaNode>>::window(window).into()
}

/// An element whose parent read fails, or gives none, goes on from its
/// window's parent window (`nvda/source/NVDAObjects/UIA/__init__.py` 2136 to
/// 2145), in that window's API.
#[test]
fn an_element_with_no_parent_goes_on_from_the_window_above() {
    let failed = not_given().map(Err);
    for parent in failed.into_iter().chain([Ok(None)]) {
        let mut reader = Reader::new();
        let script = reader.script();
        let start = pane_whose_parent(script, PANE, parent);
        goes_up(script, PANE, FORM.0);
        walks_on_from_form(script, false);
        let walk = up_from(start, WalkStop::default(), &[]);
        let outcomes = reader.ask_judged(vec![walk], judged());
        let walked = walked(&outcomes);
        assert_eq!(windows(walked), [(FORM.0, false); 2], "{parent:?}");
        assert_eq!(walked.end, WalkEnd::Exhausted);
    }
}

/// UI Automation's root element, the desktop window's, has no parent, and its
/// window none above it: the walk ends at the top.
#[test]
fn the_root_element_has_nothing_above_it() {
    let mut reader = Reader::new();
    let script = reader.script();
    let start = pane_whose_parent(script, DESKTOP, Ok(None));
    script.ancestor(DESKTOP, Ancestor::Parent, None);
    let outcomes = reader.ask(vec![up_from(start, WalkStop::default(), &[])]);
    let walked = walked(&outcomes);
    assert_eq!((windows(walked), walked.end), (vec![], WalkEnd::Exhausted));
}

/// A second window, between the box's and the form.
const PANEL: (WindowHandle, &str, Pid) = (
    WindowHandle::of::<52>(),
    "WindowsForms10.Window.8.app.0.2",
    NOTEPAD,
);

/// A window whose application is asked for its element may go meanwhile, and its handle
/// name another's: the element is placed in the window as it is after that call.
#[test]
fn a_window_is_read_again_once_its_element_is_fetched() {
    let mut reader = Reader::new();
    let script = reader.script();
    let start = pane_whose_parent(script, PANE, Ok(None));
    goes_up(script, PANE, PANEL.0);
    script.hung(PANEL.0, false);
    // As it is judged, with its top-level window; the changed one below is as it is once
    // its element was fetched.
    place_in(script, PANEL, 50);
    script.window(FORM.0, facts(FORM.1, NOTEPAD));
    script.window_element(PANEL.0, OWN, Ok::<_, CallError>(el("panel")));
    let thread = ThreadId::new(8200).expect("a thread");
    let changed = facts(PANEL.1, NOTEPAD).map(|now| WindowNow { thread, ..now });
    script.window(PANEL.0, changed);
    let by_element = Verdict {
        window: PANEL.0,
        backend: Backend::Uia,
    };
    let parent = moved(start, StepMove::Parent, &[]);
    let outcomes = reader.ask_judged(vec![parent], vec![by_element]);
    let panel = at(reached(&outcomes));
    assert_eq!((panel.handle, panel.thread), (PANEL.0, thread));
    assert!(reader.worker.platform.world().done());
}

/// A window whose own object cannot be fetched is NVDA's plain `Window`
/// (`nvda/source/NVDAObjects/__init__.py` 262 to 270), named by its title, and
/// the windows above it follow, each in its own API. One met among the walk's
/// `before` ends the walk, by its handle.
#[test]
fn a_window_whose_object_is_not_fetched_is_plain_and_the_walk_goes_on() {
    let set = [PropertyId::Name];
    for error in not_given() {
        let mut reader = Reader::new();
        let script = reader.script();
        box_whose_parent(script, Ok(None));
        goes_up(script, BOX.0, PANEL.0);
        unfetched(script, PANEL, error);
        // Whose process it is, for the edge of the walk's.
        script.window(PANEL.0, facts(PANEL.1, NOTEPAD));
        script.plain(PANEL.0, titled("Fruit"));
        place_in(script, PANEL, 50);
        goes_up(script, PANEL.0, FORM.0);
        walks_on_from_form(script, false);
        for (object, role) in [("form", role::CLIENT), ("form_window", role::WINDOW)] {
            use crate::platform::{Field, TextField};
            script.field(el(object), Field::Role, Ok::<_, CallError>(Value::I4(role)));
            let name = Value::Text("Form".to_owned());
            script.field(
                el(object),
                Field::Text(TextField::Name),
                Ok::<_, CallError>(name),
            );
        }
        let mut verdicts = judged();
        verdicts.push(super::msaa_verdict(52));
        let walk = walk_from_box(WalkStop::default(), &set);
        let outcomes = reader.ask_judged(vec![walk], verdicts.clone());
        let first = walked(&outcomes);
        let expected = [(PANEL.0, true), (FORM.0, false), (FORM.0, false)];
        assert_eq!(windows(first), expected, "{error:?}");
        assert_eq!(first.end, WalkEnd::Exhausted);
        let read = "PropertyReads([PropertyRead { id: Name, value: Ok(Some(Text(\"Fruit\"))) }])";
        let [panel, ..] = first.nodes.as_slice() else {
            panic!("{first:?}");
        };
        assert_eq!(format!("{:?}", panel.values), read);

        let stop = WalkStop {
            before: vec![Known::Node(panel.node.clone())],
            ..WalkStop::default()
        };
        let script = reader.script();
        box_whose_parent(script, Ok(None));
        goes_up(script, BOX.0, PANEL.0);
        unfetched(script, PANEL, error);
        script.window(PANEL.0, facts(PANEL.1, NOTEPAD));
        script.plain(PANEL.0, titled("Fruit"));
        place_in(script, PANEL, 50);
        let outcomes = reader.ask_judged(vec![walk_from_box(stop, &set)], verdicts);
        let again = walked(&outcomes);
        assert_eq!((windows(again), again.end), (vec![], WalkEnd::Before(0)));
    }
}

/// A walk goes on from the listener's at a window: one whose object cannot be
/// fetched is plain there too, and one whose process the walk is of.
#[test]
fn a_walk_starts_at_a_window_whose_object_is_not_fetched() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.window(PANEL.0, facts(PANEL.1, NOTEPAD));
    place_in(script, PANEL, 50);
    script.program(Pid::of::<8120>(), notepad());
    // The window is still the one named.
    script.window(PANEL.0, facts(PANEL.1, NOTEPAD));
    let client = MsaaIds {
        window: PANEL.0,
        object: objid::CLIENT,
        child: 0,
    };
    let [failed, ..] = not_given();
    script.object(client, Err::<ObjectId, _>(failed));
    script.plain(PANEL.0, titled("Fruit"));
    place_in(script, PANEL, 50);
    goes_up(script, PANEL.0, FORM.0);
    walks_on_from_form(script, false);
    let walk = Op::Ancestors(BatchStep::boxed(Ancestors::Raw {
        start: Subject::<MsaaNodeRef>::window(PANEL.0).into(),
        up: UpBy::Parent,
        include_start: true,
        stop: WalkStop::default(),
        reads: always(&[]),
    }));
    let outcomes = reader.ask_judged(vec![walk], judged());
    let walked = walked(&outcomes);
    let expected = [(PANEL.0, true), (FORM.0, false), (FORM.0, false)];
    assert_eq!(windows(walked), expected);
    assert_eq!(walked.end, WalkEnd::Exhausted);
}

/// A plain window's states say nothing of the keyboard focus in a walk that ends at
/// the edge of its program, and its thread is not asked: only one past the edge
/// says it.
#[test]
fn an_ordinary_walks_plain_window_does_not_say_that_it_is_focused() {
    let mut reader = Reader::new();
    let script = reader.script();
    script.window(PANEL.0, facts(PANEL.1, NOTEPAD));
    place_in(script, PANEL, 50);
    script.program(Pid::of::<8120>(), notepad());
    script.window(PANEL.0, facts(PANEL.1, NOTEPAD));
    let client = msaa_ids(52, objid::CLIENT, 0).expect("ids");
    let [failed, ..] = not_given();
    script.object(client, Err::<ObjectId, _>(failed));
    script.plain(PANEL.0, titled("Fruit"));
    place_in(script, PANEL, 50);
    // Whether it is an edit field, by its class.
    script.window(PANEL.0, facts(PANEL.1, NOTEPAD));
    let walk = Op::Ancestors(BatchStep::boxed(Ancestors::Raw {
        start: Subject::<MsaaNodeRef>::window(PANEL.0).into(),
        up: UpBy::Parent,
        include_start: true,
        stop: WalkStop {
            most: Some(Steps::of::<1>()),
            ..WalkStop::default()
        },
        reads: always(&[PropertyId::States]),
    }));
    let outcomes = reader.ask_judged(vec![walk], judged());
    let walked = walked(&outcomes);
    assert_eq!(windows(walked), [(PANEL.0, true)]);
    let read = walked.nodes[0].values.answer(PropertyId::States);
    let states = PropertyValue::States(StateSet::new());
    assert_eq!(read.expect("the states").value, Ok(Some(states)));
}
