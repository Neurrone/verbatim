//! `step Ancestors` through MSAA: the walk up from a node of
//! mockapp's fixture.

use verbatim_model::Role;
use verbatim_protocol::peer::batch::{Missing, StepOutcome};
use verbatim_protocol::peer::walk::UpBy;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use crate::common::{
    Api, Child, MockApp, above, after_gone, ancestors, ancestry, answer, answer_alone, hung,
    msaa_child, role, text,
};

/// Above the fixture's node: its client area, then the window's own object, then
/// the desktop. By container, a real button inside a real group box has the box
/// between its window's object and the host window, as NVDA's
/// `findGroupboxObject` finds it, and one outside the box does not; by
/// parent, neither has (`nvda/source/IAccessibleHandler/__init__.py` 1137 to
/// 1164).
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
}

/// A walk from a node gone where it stands.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, ancestors);
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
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
