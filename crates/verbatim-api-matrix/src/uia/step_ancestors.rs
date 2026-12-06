//! `step Ancestors` through UI Automation: the walk up from a node of
//! mockapp's fixture.

use verbatim_model::peer::batch::WalkEnd;
use verbatim_model::{Role, WindowHandle};

use crate::common::{
    Api, Child, MockApp, after_gone, ancestors, ancestry, answer, hung, role, text,
};

/// Above the fixture's node: its window's element, then the desktop.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    let outcome = answer(&app, Child::Notes, ancestors);
    assert_eq!(
        ancestry(&outcome),
        (
            vec![vec![text("Matrix Window"), role(Role::Window)]],
            WalkEnd::Top
        )
    );
}

/// A walk from a node gone where it stands.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, ancestors);
    // UI Automation answers a parent its provider fails to give as none,
    // so the walk ends at the top with nothing above, as NVDA's parent of
    // such an element is none.
    assert_eq!(ancestry(&outcome), (Vec::new(), WalkEnd::Top));
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, ancestors);
    assert_eq!(held, "FragmentRoot");
    // The held call was the first parent's; the call after it is refused,
    // and the walk ends there, going on by the window's parent.
    let desktop = WindowHandle::from(verbatim_win32::window::desktop_window());
    assert_eq!(
        ancestry(&outcome),
        (
            vec![vec![text("Matrix Window"), role(Role::Window)]],
            WalkEnd::ContinueFrom(desktop)
        )
    );
}
