//! `read LocalizedControlType` through UI Automation: one read of the property per outcome
//! of its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// The name the element gives its control type.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::LocalizedControlType),
        text("file list")
    );
}

/// An element that gives none, whose name for it is empty: UI Automation makes
/// none up.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::LocalizedControlType),
        text("")
    );
}
