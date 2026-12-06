//! `read Role` through MSAA: one read of the property per outcome, over
//! mockapp's fixture.

use verbatim_model::Role;
use verbatim_model::peer::batch::{Missing, StepOutcome};
use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, after_gone, property, read, role};

/// The value the fixture gives the node.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Role),
        role(Role::EditableText)
    );
}

/// A role the object answers as empty parses to the unknown role, never
/// to a role the node does not have.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let mut app = MockApp::start(Api::Msaa);
    app.apply("answer-acc-role empty");
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Role),
        role(Role::Unknown)
    );
}

/// A node gone where it stands is not there, its read made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::Role])
    });
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}
