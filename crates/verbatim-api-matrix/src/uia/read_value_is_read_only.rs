//! `read ValueIsReadOnly` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture. Its `gone` is `step_read`'s: UI
//! Automation fills the element's cache in one call whatever property it
//! names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, flag, property};

/// What the Value pattern of the node says.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Level, PropertyId::ValueIsReadOnly),
        flag(false)
    );
}

/// A node with no Value pattern, which so does not say.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::ValueIsReadOnly),
        None
    );
}
