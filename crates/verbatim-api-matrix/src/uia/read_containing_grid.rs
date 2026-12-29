//! `read ContainingGrid` through UI Automation: one read of the property per outcome
//! of its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property};

/// The runtime id of the grid the cell names.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    let grid = property(&app, Child::Notes, PropertyId::RuntimeId);
    assert!(grid.is_some());
    assert_eq!(
        property(&app, Child::Level, PropertyId::ContainingGrid),
        grid
    );
}

/// An element that is no cell of a grid.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::ContainingGrid),
        None
    );
}
