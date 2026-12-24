//! `read ControlType` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, integer, property};

/// `UIA_ListControlTypeId`, and `UIA_TreeItemControlTypeId`.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ControlType),
        integer(50008)
    );
    assert_eq!(
        property(&app, Child::Level, PropertyId::ControlType),
        integer(50024)
    );
}

/// An element whose provider gives none is UI Automation's default, a custom
/// control (`UIA_CustomControlTypeId`), as NVDA's `cachedControlType` answers
/// (`NVDAObjects/UIA/wordDocument.py` 561 tests for it).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::ControlType),
        integer(50025)
    );
}
