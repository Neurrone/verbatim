//! `read PositionInSet` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, count, property};

/// The fixture's place among its siblings.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Level, PropertyId::PositionInSet),
        count(2)
    );
}

/// UI Automation's own answer for an element that gives none is 0, which is
/// no value.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::PositionInSet),
        None
    );
}
