//! `read States` through UI Automation: one read of the property per
//! outcome, over mockapp's fixture.

use verbatim_model::State;
use verbatim_model::peer::batch::{Missing, StepOutcome};
use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, after_gone, property, read, states};

/// The value the fixture gives the node.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::States),
        states(&[State::Focused, State::Focusable])
    );
}

/// A node with no state, whose set is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::States), states(&[]));
}

/// A node gone where it stands is not there, its read made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::States])
    });
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}
