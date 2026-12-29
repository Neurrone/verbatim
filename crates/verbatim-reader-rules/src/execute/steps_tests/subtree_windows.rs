//! What a walk down answers of a child in another window, which NVDA's
//! `correctAPIForRelation` and `IAccessible._get_children` decide.

use verbatim_model::objects::{EventIds, MsaaIds, objid};
use verbatim_model::{Backend, Pid, WindowHandle};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, Redirect, StepOutcome, Subject, Verdict,
};
use verbatim_protocol::peer::walk::{Budget, Depth, DepthAndPause, Subtree, WalkOrder, WalkStop};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkEnd, ReaderTreeAnswer, ReaderTreeEnd, StopWhy, SubtreeAnswer,
};
use verbatim_protocol::peer::{CoreRef, MsaaNodeRef, NodeRef, Time, UiaNode};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::object::ObjectId;

use super::super::calls_tests::{DESKTOP, NOTEPAD, Reader, facts, notepad};
use super::ancestors::{walk_from_box, walked, walks_on_from_form, walks_to_form_from};
use super::{BOX, FORM, WHOLE, always, at, identified, msaa_ids, msaa_verdict, place_in};
use crate::platform::{Ancestor, CallError, Condition, GoneBy, Value};
use crate::scripted::{Script, el};
use crate::values::uia::NATIVE_WINDOW;

/// The children of `start`, as NVDA's `children` gives them.
fn children_of(start: Subject<NodeRef>) -> Op {
    Op::Subtree(BatchStep::boxed(Subtree::Raw {
        start,
        enter: None,
        levels: DepthAndPause::down_to(Depth::of::<1>()),
        order: WalkOrder::Depth,
        reads: always(&[]),
        budget: Budget::MAX,
    }))
}

/// Every node below the form's client object.
fn walk_below_form() -> Op {
    let client = MsaaIds {
        window: FORM.0,
        object: objid::CLIENT,
        child: 0,
    };
    Op::Subtree(BatchStep::boxed(Subtree::Raw {
        start: Subject::<MsaaNodeRef>::event(client, Redirect::No).into(),
        enter: None,
        levels: DepthAndPause::default(),
        order: WalkOrder::Depth,
        reads: always(&[]),
        budget: Budget::MAX,
    }))
}

/// The children of the form's client object.
fn walk_down_form() -> Op {
    let client = MsaaIds {
        window: FORM.0,
        object: objid::CLIENT,
        child: 0,
    };
    children_of(Subject::<MsaaNodeRef>::event(client, Redirect::No).into())
}

/// The one walk down a batch answered.
fn descended(outcomes: &[StepOutcome]) -> &ReaderTreeAnswer {
    let [StepOutcome::Done(Done::Subtree(SubtreeAnswer::Tree(walked)))] = outcomes else {
        panic!("{outcomes:?}");
    };
    walked
}

/// The windows of the nodes a walk down answered, in order.
fn windows_of(walked: &ReaderTreeAnswer) -> Vec<WindowHandle> {
    let windows = walked.nodes.iter().map(|each| at(&each.node).handle);
    windows.collect()
}

/// Scripts the start of a walk down the form's client object, up to its
/// children, `children`.
fn starts_at_form(script: &mut Script, children: &[&'static str]) {
    script.object(
        MsaaIds {
            window: WindowHandle::of::<50>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("form")),
    );
    script.object_window(el("form"), Ok::<_, CallError>(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<50>(), Ancestor::Root, Some(FORM.0));
    script.ancestor(WindowHandle::of::<50>(), Ancestor::RootOwner, Some(FORM.0));
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(DESKTOP));
    let children: Vec<ObjectId> = children.iter().map(|&child| el(child)).collect();
    script.object_children(el("form"), Ok::<_, CallError>(children));
}

/// A walk down across windows takes a child window's own object as NVDA's
/// children take it, by its address alone: as what a step into that window
/// reaches, its client object; it keeps a child of the subject's own
/// window as it is; and it leaves out a child window gone as it is
/// crossed and one that does not descend from the subject's window
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1398 to 1417).
#[test]
fn a_walk_down_crosses_into_a_child_window_by_its_address() {
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(
        script,
        &["box_window", "label", "gone_window", "stray_window"],
    );
    // The edit box's window object: its client object instead.
    script.object_address(el("box_window"), msaa_ids(51, objid::WINDOW, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<51>(), false);
    script.window(WindowHandle::of::<51>(), facts(BOX.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Root, Some(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<51>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("box")),
    );
    place_in(script, BOX, 50);
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    // A child of the form's own window, kept as it is.
    script.object_address(el("label"), msaa_ids(50, objid::CLIENT, 1));
    script.object_window(el("label"), Ok::<_, CallError>(FORM.0));
    place_in(script, FORM, 50);
    // A child window gone as its client object is fetched.
    script.object_address(el("gone_window"), msaa_ids(52, objid::WINDOW, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<52>(), false);
    script.window(WindowHandle::of::<52>(), facts("Button", NOTEPAD));
    script.ancestor(WindowHandle::of::<52>(), Ancestor::Root, Some(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<52>(),
            object: objid::CLIENT,
            child: 0,
        },
        Err::<ObjectId, _>(CallError::Gone(GoneBy::Check)),
    );
    // A window object whose window is not below the form's.
    script.object_address(el("stray_window"), msaa_ids(60, objid::WINDOW, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<60>(), false);
    script.window(WindowHandle::of::<60>(), facts("Button", NOTEPAD));
    script.ancestor(
        WindowHandle::of::<60>(),
        Ancestor::Root,
        Some(WindowHandle::of::<60>()),
    );
    script.window(WindowHandle::of::<60>(), facts("Button", NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<60>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("stray")),
    );
    place_in(script, (WindowHandle::of::<60>(), "Button", NOTEPAD), 60);
    script.ancestor(WindowHandle::of::<60>(), Ancestor::Parent, Some(DESKTOP));
    script.ancestor(DESKTOP, Ancestor::Parent, None::<WindowHandle>);
    let outcomes = reader.ask_judged(
        vec![walk_down_form()],
        [51, 52, 60].map(msaa_verdict).to_vec(),
    );
    let walked = descended(&outcomes);
    // The box's client object, fetched in its window, then the label.
    assert_eq!(windows_of(walked), [BOX.0, FORM.0]);
    assert_eq!(walked.probes, []);
    assert!(reader.worker.platform.world().done());
}

/// A walk down ends at a window it has entered: here a group of the form's
/// window, which no identity tells from itself, holds the edit box's window
/// and itself, so the walk meets that window's own object twice, each
/// standing for the one client object its event ids name.
#[test]
fn a_walk_down_ends_at_a_window_it_has_entered() {
    let client = MsaaIds {
        window: BOX.0,
        object: objid::CLIENT,
        child: 0,
    };
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(script, &["group"]);
    place_in(script, FORM, 50);
    place_in(script, BOX, 50);
    script.hung(BOX.0, false);
    script.ancestor(BOX.0, Ancestor::Parent, Some(FORM.0));
    script.object(client, Ok::<_, CallError>(el("box")));
    script.object_ids(el("box"), WHOLE);
    script.object_children(el("box"), Ok(Vec::new()));
    for (group, window, again) in [
        ("group", "box_window", "group again"),
        ("group again", "box_window again", "group a third time"),
    ] {
        script.object_address(el(group), msaa_ids(50, objid::CLIENT, 7));
        script.object_window(el(group), Ok::<_, CallError>(FORM.0));
        script.object_ids(el(group), WHOLE);
        script.object_children(el(group), Ok(vec![el(window), el(again)]));
        script.object_address(el(window), msaa_ids(51, objid::WINDOW, 0));
    }
    let outcomes = reader.ask_judged(vec![walk_below_form()], vec![msaa_verdict(51)]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [FORM.0, BOX.0, FORM.0]);
    assert!(
        matches!(walked.end, ReaderTreeEnd::Stopped(StopWhy::Repeated)),
        "{:?}",
        walked.end
    );
}

/// A child that is a window's own object but names window 0 is taken as it
/// is, as NVDA takes it (`NVDAObjects/IAccessible/__init__.py` 1404 to
/// 1407), no window being crossed into; and a walk up from a window's own
/// object that names window 0 goes by its parent window (752 to 754).
#[test]
fn a_walk_meets_a_window_object_that_names_window_0() {
    let at_window_0 = EventIds {
        window: None,
        object: objid::WINDOW,
        child: 0,
    };
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(script, &["box_window"]);
    script.object_address(el("box_window"), Some(at_window_0));
    script.object_window(el("box_window"), Ok::<_, CallError>(BOX.0));
    place_in(script, BOX, 50);
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    let outcomes = reader.ask(vec![walk_down_form()]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [BOX.0]);
    assert!(reader.worker.platform.world().done());
    let mut reader = Reader::new();
    let script = reader.script();
    walks_to_form_from(script, Some(at_window_0));
    walks_on_from_form(script, true);
    let outcomes = reader.ask(vec![walk_from_box(WalkStop::default(), &[])]);
    assert_eq!(self::walked(&outcomes).nodes.len(), 3);
    assert_eq!(
        self::walked(&outcomes).end,
        ReaderCrossingWalkEnd::Exhausted
    );
}

/// A walk down across windows probes a child window no class or verdict
/// decides, and answers the probe for Core to write, as a walk up does.
#[test]
fn a_walk_down_answers_the_probe_it_made_crossing() {
    // A Windows Forms panel, whose class decides no API.
    const PANEL: (WindowHandle, &str, Pid) = (BOX.0, FORM.1, NOTEPAD);
    let mut reader = Reader::new();
    let script = reader.script();
    starts_at_form(script, &["box_window"]);
    script.object_address(el("box_window"), msaa_ids(51, objid::WINDOW, 0));
    script.desktop(Some(DESKTOP));
    script.hung(WindowHandle::of::<51>(), false);
    script.window(WindowHandle::of::<51>(), facts(PANEL.1, NOTEPAD));
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Root, Some(FORM.0));
    script.window(WindowHandle::of::<50>(), facts(FORM.1, NOTEPAD));
    script.now(Time(0));
    let none = verbatim_model::objects::ProviderAnswer::NoProvider;
    script.provider(WindowHandle::of::<51>(), Ok::<_, CallError>(none));
    script.window(WindowHandle::of::<51>(), facts(PANEL.1, NOTEPAD));
    script.object(
        MsaaIds {
            window: WindowHandle::of::<51>(),
            object: objid::CLIENT,
            child: 0,
        },
        Ok::<_, CallError>(el("box")),
    );
    place_in(script, PANEL, 50);
    script.ancestor(WindowHandle::of::<51>(), Ancestor::Parent, Some(FORM.0));
    let outcomes = reader.ask(vec![walk_down_form()]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [PANEL.0]);
    let probe = "[Probe { window: WindowHandle(51), thread: ThreadId(8124), answer: NoProvider, began_us: 0 }]";
    assert_eq!(format!("{:?}", walked.probes), probe);
    assert!(reader.worker.platform.world().done());
}

/// A walk down across windows reads a child element that is another
/// window's root in that window's API, here UI Automation's, as NVDA's
/// `correctAPIForRelation` does
/// (`nvda/source/NVDAObjects/UIA/__init__.py` 2130 to 2134), and leaves out
/// one whose window does not descend from its parent's; its own window is
/// read from the walk's cache, with no call.
#[test]
fn a_walk_down_reads_a_child_element_in_its_own_windows_api() {
    let mut reader = Reader::new();
    let script = reader.script();
    identified(script, &["pane", "inner"]);
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.window_element(
        WindowHandle::of::<34>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("pane")),
    );
    script.window(WindowHandle::of::<34>(), facts("Fruit", Pid::of::<8120>()));
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    script.ancestor(
        WindowHandle::of::<34>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    script.program(Pid::of::<8120>(), notepad());
    script.desktop(Some(DESKTOP));
    script.walk(
        el("pane"),
        TreeStep::FirstChild,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("inner"))),
    );
    script.walk(
        el("inner"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("popup"))),
    );
    script.walk(
        el("popup"),
        TreeStep::Next,
        &Condition::Control,
        &[NATIVE_WINDOW],
        Ok::<Option<ObjectId>, CallError>(None),
    );
    // Each child is read in its own window's API, as the verdicts say.
    let crosses = |script: &mut Script, element: &'static str, window: u64| {
        script.caches(
            element,
            NATIVE_WINDOW,
            &Value::I4(i32::try_from(window).unwrap()),
        );
        script.desktop(Some(DESKTOP));
        script.hung(WindowHandle::try_from(window).expect("a window"), false);
        script.window(
            WindowHandle::try_from(window).expect("a window"),
            facts("Fruit", Pid::of::<8120>()),
        );
        script.ancestor(
            WindowHandle::try_from(window).expect("a window"),
            Ancestor::Root,
            Some(WindowHandle::of::<30>()),
        );
        script.window(WindowHandle::of::<30>(), facts("Fruit", Pid::of::<8120>()));
        script.window(
            WindowHandle::try_from(window).expect("a window"),
            facts("Fruit", Pid::of::<8120>()),
        );
        script.ancestor(
            WindowHandle::try_from(window).expect("a window"),
            Ancestor::Root,
            Some(WindowHandle::of::<30>()),
        );
        script.ancestor(
            WindowHandle::try_from(window).expect("a window"),
            Ancestor::RootOwner,
            Some(WindowHandle::of::<30>()),
        );
        script.desktop(Some(DESKTOP));
    };
    // A pane in a child window of the subject's.
    crosses(script, "inner", 40);
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::Parent,
        Some(WindowHandle::of::<34>()),
    );
    // A popup in a window of its own, outside the subject's.
    crosses(script, "popup", 41);
    script.ancestor(WindowHandle::of::<41>(), Ancestor::Parent, Some(DESKTOP));
    script.ancestor(DESKTOP, Ancestor::Parent, None::<WindowHandle>);
    let uia = |window| Verdict {
        window: WindowHandle::try_from(window).expect("a window"),
        backend: Backend::Uia,
    };
    let walk = children_of(Subject::<CoreRef<UiaNode>>::window(WindowHandle::of::<34>()).into());
    let outcomes = reader.ask_judged(vec![walk], vec![uia(40), uia(41)]);
    let walked = descended(&outcomes);
    assert_eq!(windows_of(walked), [WindowHandle::of::<40>()]);
    assert_eq!(walked.probes, []);
    assert!(reader.worker.platform.world().done());
}
