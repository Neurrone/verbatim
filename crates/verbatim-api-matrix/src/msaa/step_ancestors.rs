//! `step Ancestors` through MSAA: the walk up from a node of
//! mockapp's fixture.

use verbatim_model::Role;
use verbatim_protocol::peer::batch::{Missing, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use crate::common::{
    Api, Child, MockApp, after_gone, ancestors, ancestry, answer, hung, role, text,
};

/// Above the fixture's node: its client area, then the window's own object, then the desktop.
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
