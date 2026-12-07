//! `read Role` through UI Automation: one read of the property per outcome
//! of its own, over mockapp's fixture. Its `gone` is `step_read`'s: UI
//! Automation fills the element's cache in one call whatever property it
//! names. Its `value` is `step_read`'s too, which reads and asserts the
//! property.

use verbatim_model::Role;
use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, role};

/// A control type the provider answers as empty parses to the unknown
/// role, never to a role the node does not have.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("answer-property 30003 empty");
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Role),
        role(Role::Unknown)
    );
}
