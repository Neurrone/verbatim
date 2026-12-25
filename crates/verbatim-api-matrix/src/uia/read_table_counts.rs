//! `read TableCounts` through UI Automation: how many rows and columns a grid
//! has. Its `gone` is `step_read`'s: UI
//! Automation fills the element's cache in one call whatever property it
//! names.

use verbatim_model::TableCounts;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, property};

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
const fn counts(rows: u32, columns: u32) -> Option<PropertyValue> {
    Some(PropertyValue::TableCounts(TableCounts { rows, columns }))
}

/// A table's, whose one cell reaches its fourth row and its fourth column; and
/// a real list view's of four files and one column.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::TableCounts),
        counts(4, 4)
    );
    drop(app);
    let app = MockApp::start_controls();
    let files = Controls::of(&app).files;
    assert_eq!(
        control::own(Api::Uia, files, PropertyId::TableCounts),
        counts(4, 1)
    );
}

/// An element that is no grid.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::TableCounts), None);
}
