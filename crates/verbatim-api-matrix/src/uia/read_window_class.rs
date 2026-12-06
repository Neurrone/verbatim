//! `read WindowClass` through UI Automation: the class of the node's window,
//! read from Windows. It cannot miss while the node is there, so it has no
//! `missing` outcome.

use verbatim_model::peer::batch::{Missing, StepOutcome};
use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, after_gone, property, read, text};

/// The class of mockapp's window.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::WindowClass),
        text("VerbatimMockAppWindow")
    );
}

/// A node gone where it stands is not there, its read made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::WindowClass])
    });
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}
