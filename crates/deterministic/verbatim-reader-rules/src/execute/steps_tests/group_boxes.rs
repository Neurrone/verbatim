//! The container of a window's own object, NVDA's `findGroupboxObject`
//! (`nvda/source/IAccessibleHandler/__init__.py` 1137 to 1164): the group box
//! a walk by container finds among the windows before it, and what each
//! window costs. A call no test scripted fails the test, and so does one
//! scripted that is not made.

use super::super::calls_tests::{NOTEPAD, Reader};
use super::ancestors::{goes_to_form, walked, walks_on_from_form, walks_to_box_window};
use super::{BOX, WHOLE, always, at, msaa_ids, msaa_verdict, place_in};
use crate::platform::{Ancestor, CallError, Field, Value};
use crate::scripted::{Script, el};
use crate::worker::Outcome;
use verbatim_model::WindowHandle;
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::batch::{BatchStep, Op, Redirect, Subject};
use verbatim_protocol::peer::walk::{Ancestors, Steps, UpBy, WalkStop};
use verbatim_protocol::peer::{MsaaNodeRef, NodeRef};
use verbatim_windows_calls::api::msaa::numbers::role;

/// A static text before the edit box.
const LABEL: WindowHandle = WindowHandle::of::<61>();
/// A button before the static text.
const NEAR: WindowHandle = WindowHandle::of::<62>();
/// A button before that one.
const FAR: WindowHandle = WindowHandle::of::<63>();

/// `WS_CHILD`, `WS_VISIBLE` and `BS_GROUPBOX`.
const GROUP_BOX: isize = 0x5000_0007;

/// `WS_CHILD`, `WS_VISIBLE` and `BS_AUTOCHECKBOX`, which shares two bits with
/// `BS_GROUPBOX`.
const CHECK_BOX: isize = 0x5000_0003;

/// Where the edit box is.
const PLACE: [i32; 4] = [20, 30, 100, 20];
/// A place that holds it.
const AROUND: [i32; 4] = [10, 10, 200, 80];

/// What the search meets of a button that may be a group box.
struct Button {
    window: WindowHandle,
    object: &'static str,
    style: isize,
    role: i32,
    place: [i32; 4],
}

/// The two objects above the edit box's client, by `up`.
fn two_above(up: UpBy) -> Op {
    above::<2>(client_of(BOX.0), up)
}

/// The `MOST` objects above the object at `start`, by `up`.
fn above<const MOST: u8>(start: MsaaIds, up: UpBy) -> Op {
    let start: Subject<NodeRef> = Subject::<MsaaNodeRef>::event(start, Redirect::No).into();
    Op::Ancestors(BatchStep::boxed(Ancestors::Raw {
        start,
        up,
        include_start: false,
        stop: WalkStop {
            most: Some(Steps::of::<MOST>()),
            ..WalkStop::default()
        },
        reads: always(&[]),
    }))
}

/// The window of the box's container, its siblings as `siblings` scripts
/// them after the walk reached its window object.
fn container(siblings: impl FnOnce(&mut Script)) -> WindowHandle {
    let mut reader = Reader::new();
    walks_to_box_window(reader.script(), msaa_ids(51, objid::WINDOW, 0));
    siblings(reader.script());
    let outcomes = reader.ask_judged(vec![two_above(UpBy::Container)], vec![msaa_verdict(50)]);
    let [window, above] = walked(&outcomes).nodes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(at(window).handle, BOX.0);
    at(above).handle
}

/// The box's container is its parent, the form's client object.
fn is_in_none(script: &mut Script) {
    goes_to_form(script);
    let form = WindowHandle::of::<50>();
    script.hung(form, false);
    script.window(form, super::facts(super::FORM.1, NOTEPAD));
    script.ancestor(form, Ancestor::Root, Some(form));
    script.ancestor(form, Ancestor::RootOwner, Some(form));
    let client = MsaaIds {
        window: form,
        object: objid::CLIENT,
        child: 0,
    };
    script.object(client, Ok::<_, CallError>(el("form")));
}

/// A place, as an object answers it.
fn rect(place: [i32; 4]) -> Value {
    Value::I4s(place.to_vec())
}

fn client_of(window: WindowHandle) -> MsaaIds {
    MsaaIds {
        window,
        object: objid::CLIENT,
        child: 0,
    }
}

/// The static text before the box, and `near` before the text, a visible
/// button that may be a group box, its object made and both places read.
fn after_a_label(script: &mut Script, near: &Button) {
    script.previous(BOX.0, Some(LABEL));
    script.class(LABEL, "Static");
    script.previous(LABEL, Some(near.window));
    box_is_at(script, PLACE);
    may_be(script, near);
}

/// The edit box's window is at `place`.
fn box_is_at(script: &mut Script, place: [i32; 4]) {
    script.field(el("box_window"), Field::Location, Ok(rect(place)));
}

/// A visible button that may be a group box, with its object, place and
/// role.
fn may_be(script: &mut Script, button: &Button) {
    is_shown(script, button.window, button.style);
    script.hung(button.window, false);
    let object = el(button.object);
    script.object(client_of(button.window), Ok::<_, CallError>(object));
    script.field(object, Field::Location, Ok(rect(button.place)));
    script.field(
        object,
        Field::Role,
        Ok::<_, CallError>(Value::I4(button.role)),
    );
}

/// `window` is a visible button of style `style`.
fn is_shown(script: &mut Script, window: WindowHandle, style: isize) {
    script.class(window, "Button");
    script.style(window, style);
    script.window_visible(window, true);
}

/// The container found is `button`, placed in its window.
fn is_in(script: &mut Script, button: &Button) {
    place_in(script, (button.window, "Button", NOTEPAD), 50);
}

const NEAR_BOX: Button = Button {
    window: NEAR,
    object: "near",
    style: GROUP_BOX,
    role: role::GROUPING,
    place: AROUND,
};
const FAR_BOX: Button = Button {
    window: FAR,
    object: "far",
    style: GROUP_BOX,
    role: role::GROUPING,
    place: AROUND,
};

/// The nearest group box before the box whose place holds the box's, an
/// edge shared included, is its container; a window of another class costs
/// its class alone.
#[test]
fn a_windows_container_is_the_nearest_group_box_that_holds_it() {
    for place in [AROUND, PLACE] {
        let near = Button { place, ..NEAR_BOX };
        let found = container(|script| {
            after_a_label(script, &near);
            is_in(script, &near);
        });
        assert_eq!(found, NEAR, "{place:?}");
    }
}

/// A button that is no group box by its role, as a check box shares a bit
/// of `BS_GROUPBOX`, and a group box that does not hold the box by any one
/// edge, are passed over for the one before.
#[test]
fn a_button_that_is_no_group_box_or_does_not_hold_the_window_is_passed_over() {
    let [left, top, width, height] = PLACE;
    let passed = [
        (CHECK_BOX, 44, AROUND),
        (GROUP_BOX, 20, [left + 1, top, width - 1, height]),
        (GROUP_BOX, 20, [left, top, width - 1, height]),
        (GROUP_BOX, 20, [left, top + 1, width, height - 1]),
        (GROUP_BOX, 20, [left, top, width, height - 1]),
    ];
    for (style, role, place) in passed {
        let near = Button {
            style,
            role,
            place,
            ..NEAR_BOX
        };
        let found = container(|script| {
            after_a_label(script, &near);
            script.previous(NEAR, Some(FAR));
            may_be(script, &FAR_BOX);
            is_in(script, &FAR_BOX);
        });
        assert_eq!(found, FAR, "{role} {place:?}");
    }
}

/// A button whose role cannot be read is no group box, as NVDA's
/// `IAccessibleRole` is 0 when its read fails.
#[test]
fn a_button_whose_role_fails_is_passed_over() {
    let found = container(|script| {
        script.previous(BOX.0, Some(NEAR));
        is_shown(script, NEAR, GROUP_BOX);
        script.hung(NEAR, false);
        script.object(client_of(NEAR), Ok::<_, CallError>(el("near")));
        script.field(el("box_window"), Field::Location, Ok(rect(PLACE)));
        script.field(el("near"), Field::Location, Ok(rect(AROUND)));
        let failed = Err(CallError::Failed(AppFailure::Unreadable));
        script.field(el("near"), Field::Role, failed);
        script.previous(NEAR, None);
        is_in_none(script);
    });
    assert_eq!(found, super::FORM.0);
}

/// A window in no group box has its parent: no window before it costs a
/// call into the application, whether no button, a push button, whose style
/// has no bit of `BS_GROUPBOX`, or one not shown. The search ends at the
/// first sibling, or at a window that is its own previous one.
#[test]
fn a_window_in_no_group_box_has_its_parent_and_calls_no_application() {
    for last in [None, Some(FAR)] {
        let found = container(|script| {
            script.previous(BOX.0, Some(LABEL));
            script.class(LABEL, "Static");
            script.previous(LABEL, Some(NEAR));
            script.class(NEAR, "Button");
            script.style(NEAR, 0x5000_0000);
            script.previous(NEAR, Some(FAR));
            script.class(FAR, "Button");
            script.style(FAR, GROUP_BOX);
            script.window_visible(FAR, false);
            script.previous(FAR, last);
            is_in_none(script);
        });
        assert_eq!(found, super::FORM.0, "{last:?}");
    }
}

/// The search is given up when the button's object, its place or the
/// window's own place cannot be read, with the windows before it untried,
/// as NVDA's bare `except` returns.
#[test]
fn a_place_that_cannot_be_read_gives_up_the_search() {
    let failed = || Err(CallError::Failed(AppFailure::TimedOut));
    for fails in ["object", "window", "button"] {
        let found = container(|script| {
            script.previous(BOX.0, Some(NEAR));
            is_shown(script, NEAR, GROUP_BOX);
            script.hung(NEAR, false);
            let near = match fails {
                "object" => Err(CallError::Failed(AppFailure::Unreadable)),
                _ => Ok(el("near")),
            };
            script.object(client_of(NEAR), near);
            match fails {
                "window" => {
                    script.field(el("box_window"), Field::Location, failed());
                }
                "button" => {
                    script.field(el("box_window"), Field::Location, Ok(rect(PLACE)));
                    script.field(el("near"), Field::Location, failed());
                }
                _ => {}
            }
            is_in_none(script);
        });
        assert_eq!(found, super::FORM.0, "{fails}");
    }
}

/// A walk by parent looks for no group box: the parent of the box's window
/// is the form, with no sibling read.
#[test]
fn a_walk_by_parent_looks_for_no_group_box() {
    let mut reader = Reader::new();
    let script = reader.script();
    walks_to_box_window(script, msaa_ids(51, objid::WINDOW, 0));
    is_in_none(script);
    let outcomes = reader.ask_judged(vec![two_above(UpBy::Parent)], vec![msaa_verdict(50)]);
    let handles: Vec<_> = walked(&outcomes)
        .nodes
        .iter()
        .map(|it| at(it).handle)
        .collect();
    assert_eq!(handles, [BOX.0, super::FORM.0]);
}

/// The walk's step from the near group box to its window object.
fn goes_to_window_of_near(script: &mut Script) {
    script.object_ids(el("near"), WHOLE);
    script.object_address(el("near"), msaa_ids(62, objid::CLIENT, 0));
    let parent = Ok::<_, CallError>(Some(el("near_window")));
    script.object_parent(el("near"), parent);
    script.object_window(el("near_window"), Ok::<_, CallError>(NEAR));
    is_in(script, &NEAR_BOX);
    script.object_ids(el("near_window"), WHOLE);
    script.object_address(el("near_window"), msaa_ids(62, objid::WINDOW, 0));
    let window = Ok::<_, CallError>(Value::I4(role::WINDOW));
    script.field(el("near_window"), Field::Role, window);
}

/// The walk goes on from a group box as from any window: its client
/// object's parent is its own window object, whose container is searched
/// for in turn, here the form.
#[test]
fn a_walk_goes_on_from_a_group_box_to_what_holds_it() {
    let mut reader = Reader::new();
    let script = reader.script();
    walks_to_box_window(script, msaa_ids(51, objid::WINDOW, 0));
    after_a_label(script, &NEAR_BOX);
    is_in(script, &NEAR_BOX);
    goes_to_window_of_near(script);
    script.previous(NEAR, None);
    script.ancestor(NEAR, Ancestor::Parent, Some(super::FORM.0));
    walks_on_from_form(script, false);
    script.previous(super::FORM.0, None);
    let walk = two_above(UpBy::Container);
    let Op::Ancestors(mut step) = walk else {
        panic!("{walk:?}");
    };
    let Ancestors::Raw { stop, .. } = &mut step.step;
    stop.most = None;
    let outcomes = reader.ask_judged(vec![Op::Ancestors(step)], vec![msaa_verdict(50)]);
    let handles: Vec<_> = walked(&outcomes)
        .nodes
        .iter()
        .map(|it| at(it).handle)
        .collect();
    let form = super::FORM.0;
    assert_eq!(handles, [BOX.0, NEAR, NEAR, form, form]);
}

/// A group box in a group box: the inner one's window object is searched for
/// in turn, by its own place, so the outer one is above it.
#[test]
fn a_group_box_in_a_group_box_is_in_it() {
    let inner = Button {
        place: [15, 25, 120, 40],
        ..NEAR_BOX
    };
    let mut reader = Reader::new();
    let script = reader.script();
    walks_to_box_window(script, msaa_ids(51, objid::WINDOW, 0));
    after_a_label(script, &inner);
    is_in(script, &inner);
    goes_to_window_of_near(script);
    script.previous(NEAR, Some(FAR));
    script.field(el("near_window"), Field::Location, Ok(rect(inner.place)));
    may_be(script, &FAR_BOX);
    is_in(script, &FAR_BOX);
    let walk = above::<4>(client_of(BOX.0), UpBy::Container);
    let outcomes = reader.ask_judged(vec![walk], vec![msaa_verdict(50)]);
    let nodes = &walked(&outcomes).nodes;
    let handles: Vec<_> = nodes.iter().map(|it| at(it).handle).collect();
    assert_eq!(handles, [BOX.0, NEAR, NEAR, FAR]);
}

/// A focus that is itself a window's own object has its group box as its
/// first ancestor.
#[test]
fn a_focus_that_is_a_windows_own_object_is_in_its_group_box() {
    let mut reader = Reader::new();
    let script = reader.script();
    let window = MsaaIds {
        object: objid::WINDOW,
        ..client_of(BOX.0)
    };
    script.object(window, Ok::<_, CallError>(el("box_window")));
    script.object_window(el("box_window"), Ok::<_, CallError>(BOX.0));
    script.window(BOX.0, super::facts(BOX.1, NOTEPAD));
    script.ancestor(BOX.0, Ancestor::Root, Some(super::FORM.0));
    script.ancestor(BOX.0, Ancestor::RootOwner, Some(super::FORM.0));
    script.program(NOTEPAD, super::super::calls_tests::notepad());
    script.desktop(Some(super::DESKTOP));
    script.object_ids(el("box_window"), WHOLE);
    script.object_address(el("box_window"), msaa_ids(51, objid::WINDOW, 0));
    let role = Ok::<_, CallError>(Value::I4(role::WINDOW));
    script.field(el("box_window"), Field::Role, role);
    after_a_label(script, &NEAR_BOX);
    is_in(script, &NEAR_BOX);
    let walk = above::<1>(window, UpBy::Container);
    let outcomes = reader.ask_judged(vec![walk], vec![msaa_verdict(50)]);
    let [group] = walked(&outcomes).nodes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(at(group).handle, NEAR);
}

/// A window that may be a group box is hung, so its program is asked nothing
/// and the search is given up, with the windows before it untried.
#[test]
fn a_hung_window_before_gives_up_the_search_and_is_asked_nothing() {
    let found = container(|script| {
        script.previous(BOX.0, Some(NEAR));
        is_shown(script, NEAR, GROUP_BOX);
        script.hung(NEAR, true);
        is_in_none(script);
    });
    assert_eq!(found, super::FORM.0);
}

/// A call refused at any point of the search ends the step, which answers
/// nothing: the group box's object, the window's own place, the group box's
/// place, or its role, with no call made after it.
#[test]
fn a_call_refused_in_the_search_ends_the_step() {
    // The calls let through before the refused one, and the answers scripted
    // for the search: the walk to the box's window object makes 11 calls, and
    // the group box's object two.
    for (through, answers) in [(11, 0), (13, 1), (14, 2), (15, 3)] {
        let mut reader = Reader::new();
        let script = reader.script();
        walks_to_box_window(script, msaa_ids(51, objid::WINDOW, 0));
        script.previous(BOX.0, Some(NEAR));
        is_shown(script, NEAR, GROUP_BOX);
        script.hung(NEAR, false);
        if answers > 0 {
            script.object(client_of(NEAR), Ok::<_, CallError>(el("near")));
        }
        if answers > 1 {
            box_is_at(script, PLACE);
        }
        if answers > 2 {
            script.field(el("near"), Field::Location, Ok(rect(AROUND)));
        }
        script.refuse_from(through);
        let outcome = reader.outcome(vec![two_above(UpBy::Container)], None);
        assert!(
            matches!(outcome, Outcome::Abandoned(_)),
            "{through}: {outcome:?}"
        );
    }
}

/// A place with no size or a negative one is compared by its edges as any
/// other, as NVDA's four comparisons do.
#[test]
fn an_empty_or_negative_place_is_compared_by_its_edges() {
    let cases = [
        // An empty window inside the group box, and one at the origin.
        ([20, 30, 0, 0], AROUND, true),
        ([0, 0, 0, 0], AROUND, false),
        // A negative size puts the right and bottom edges before the group
        // box's left and top, which are not compared with them.
        ([20, 30, -15, -25], AROUND, true),
        ([215, 30, -10, 5], AROUND, true),
        // An empty or negative group box holds no window with a size.
        (PLACE, [20, 30, 0, 0], false),
        (PLACE, [10, 10, -5, -5], false),
        // A window kept off the screen.
        ([-31990, -31990, 10, 10], [-32000, -32000, 40, 40], true),
    ];
    for (inner, outer, holds) in cases {
        let near = Button {
            place: outer,
            ..NEAR_BOX
        };
        let found = container(|script| {
            script.previous(BOX.0, Some(NEAR));
            box_is_at(script, inner);
            may_be(script, &near);
            if holds {
                is_in(script, &near);
            } else {
                script.previous(NEAR, None);
                is_in_none(script);
            }
        });
        let expected = if holds { NEAR } else { super::FORM.0 };
        assert_eq!(found, expected, "{inner:?} {outer:?}");
    }
}
