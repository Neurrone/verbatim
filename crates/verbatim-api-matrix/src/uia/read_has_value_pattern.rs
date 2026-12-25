//! `read HasValuePattern` through UI Automation: one read of the property
//! per outcome of its own, over mockapp's fixture. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, property};

/// A node whose fixture gives it a value.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Level, PropertyId::HasValuePattern),
        Some(PropertyValue::Flag(true))
    );
}

/// A node with no value pattern.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::HasValuePattern),
        None
    );
}
