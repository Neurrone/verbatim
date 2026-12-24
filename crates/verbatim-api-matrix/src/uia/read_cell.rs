//! `read Cell` through UI Automation: one read of the property per outcome of
//! its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::CellPosition;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, property};

/// The place in its grid, counted from one.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Level, PropertyId::Cell),
        Some(PropertyValue::Cell(CellPosition { row: 3, column: 2 }))
    );
}

/// An element that is no cell of a grid.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::Cell), None);
}
