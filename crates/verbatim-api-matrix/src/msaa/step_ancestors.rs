//! `step Ancestors` through MSAA: the walk up from a node of
//! mockapp's fixture.

use verbatim_model::Role;
use verbatim_model::property::PropertyValue;
use verbatim_protocol::peer::walk::UpBy;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use crate::common::{
    Api, Child, MockApp, Reader, above, after_gone, ancestors, ancestry, answer, answer_alone,
    hung, msaa_child, place_under, reached, role, text,
};

/// Above the fixture's node: its client area, then the window's own object, then
/// the desktop. By container, a real button inside a real group box has the box
/// between its window's object and the host window, as NVDA's
/// `findGroupboxObject` finds it, and one outside the box does not; by
/// parent, neither has (`nvda/source/IAccessibleHandler/__init__.py` 1137 to
/// 1164). A node whose parent cannot be placed, since that one's `accParent`
/// fails and Windows finds its window by it, goes on by window, leaving out
/// what is in its own.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    let outcome = answer(&app, Child::Notes, ancestors);
    assert_eq!(
        ancestry(&outcome),
        (
            vec![
                vec![text("Matrix Window"), role(Role::Window)],
                vec![text("Matrix Window"), role(Role::Window)],
            ],
            ReaderCrossingWalkEnd::Exhausted
        )
    );
    drop(app);
    let app = MockApp::start_group_box();
    let [_, red, close] = app.natives("Button")[..] else {
        panic!("mockapp made other buttons");
    };
    let window = |name| vec![text(name), role(Role::Window)];
    let host = || [window("Matrix Window"), window("Matrix Window")];
    let group = vec![vec![text("Colour"), role(Role::Group)], window("Colour")];
    for (button, name, up, group) in [
        (red, "Red", UpBy::Container, group),
        (red, "Red", UpBy::Parent, Vec::new()),
        (close, "Close", UpBy::Container, Vec::new()),
    ] {
        let outcome = answer_alone(above(msaa_child(button, 0), up));
        let expected = [vec![window(name)], group, host().into()].concat();
        let end = ReaderCrossingWalkEnd::Exhausted;
        assert_eq!(ancestry(&outcome), (expected, end), "{name} by {up:?}");
    }
    drop(app);
    let mut app = MockApp::start(Api::Msaa);
    // No window has this handle, so its client object is a failure.
    app.apply("answer-acc-parent 1");
    let walked = |app: &MockApp| ancestry(&answer(app, Child::Notes, ancestors));
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(walked(&app), (Vec::new(), end));
    let above = app.thread_window();
    place_under(isize::from(app.window()), above);
    assert_eq!(walked(&app), (window_above(), end));
}

/// What is above mockapp's window once it is in Windows' own `STATIC`, which
/// has no title: that window's client area and its own object.
fn window_above() -> Vec<Vec<Option<PropertyValue>>> {
    let untitled = |is| vec![None, role(is)];
    vec![untitled(Role::StaticText), untitled(Role::Window)]
}

/// Past the edge of the program, where a walk by parent ends, one by
/// [`UpBy::ParentPastEdge`] goes on by window from what Windows holds: it answers the
/// other program's window though that program has stopped answering, and the same
/// window from an element.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn past_the_edge() {
    for api in [Api::Msaa, Api::Uia] {
        let app = MockApp::start(api);
        let mut host = MockApp::start_beside(&app);
        place_under(isize::from(app.window()), isize::from(host.window()));
        let mut reader = Reader::new();
        let (start, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
        let mut walked = |up| {
            let outcomes = reader.keep(vec![above(start.clone(), up)]);
            let walked = ancestry(&outcomes[0]);
            kept.extend(outcomes);
            walked
        };
        let (own, end) = walked(UpBy::Parent);
        assert_eq!(end, ReaderCrossingWalkEnd::ProcessBoundary, "{api:?}");
        // UI Automation itself asks a window's parent as it answers an element in the
        // window, so a hung host is one whose walk ends below the edge there.
        if matches!(api, Api::Msaa) {
            host.hang();
        }
        let hosts = vec![text("Matrix Window"), role(Role::Window)];
        let expected = [own, vec![hosts]].concat();
        let end = ReaderCrossingWalkEnd::Exhausted;
        assert_eq!(walked(UpBy::ParentPastEdge), (expected, end), "{api:?}");
        reader.release(&mut kept);
    }
}

/// A walk from a node gone where it stands goes on from the window above its
/// own (`nvda/source/IAccessibleHandler/__init__.py` 472 to 490,
/// `nvda/source/NVDAObjects/IAccessible/__init__.py` 1242 to 1261): for a
/// top-level window the desktop, the top.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, ancestors);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(ancestry(&outcome), (Vec::new(), end));
    drop(app);
    let mut app = MockApp::start(Api::Msaa);
    let above = app.thread_window();
    place_under(isize::from(app.window()), above);
    let outcome = after_gone(&mut app, Child::Notes, ancestors);
    assert_eq!(ancestry(&outcome), (window_above(), end));
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Msaa);
    let (held, outcome) = hung(&mut app, Child::Notes, ancestors);
    assert_eq!(held, "GetObject");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
