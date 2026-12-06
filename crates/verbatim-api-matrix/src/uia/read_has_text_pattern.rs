//! `read HasTextPattern` through UI Automation: one read of the property per
//! outcome, over mockapp's fixture.

use verbatim_model::peer::batch::{Missing, StepOutcome};
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, after_gone, property, read};

/// The value the fixture gives the node.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::HasTextPattern),
        Some(PropertyValue::Flag(true))
    );
}

/// A node with no text pattern.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Level, PropertyId::HasTextPattern),
        None
    );
}

/// A node gone where it stands is not there, its read made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::HasTextPattern])
    });
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}
