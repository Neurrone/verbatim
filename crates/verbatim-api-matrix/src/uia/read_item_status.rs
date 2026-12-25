//! `read ItemStatus` through UI Automation: one read of the property per outcome
//! of its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// The item status the element gives.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ItemStatus),
        text("3 new files")
    );
}

/// An element that gives no item status, whose item status is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::ItemStatus),
        text("")
    );
}
