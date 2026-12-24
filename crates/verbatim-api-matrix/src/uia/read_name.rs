//! `read Name` through UI Automation: one read of the property per outcome
//! of its own, over mockapp's fixture. Its `gone` is `step_read`'s: UI
//! Automation fills the element's cache in one call whatever property it
//! names. Its `value` is `step_read`'s too, which reads and asserts the
//! property.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// A node with no name has an empty one, as no text but the value is missing
/// in UI Automation.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::Name), text(""));
}
