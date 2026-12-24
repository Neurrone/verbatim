//! `read Description` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture. Its `gone` is `step_read`'s:
//! UI Automation fills the element's cache in one call whatever property it
//! names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// The value the fixture gives the node.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Description),
        text("What to remember")
    );
}

/// A node with no description has an empty one, as no text but the value is
/// missing in UI Automation.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::Description),
        text("")
    );
}
