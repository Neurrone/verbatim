//! `read LiveSetting` through UI Automation: how urgent a live region is, over
//! mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::LiveSetting;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, property};

/// The live setting the element gives.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::LiveSetting),
        Some(PropertyValue::LiveSetting(LiveSetting::Assertive))
    );
}

/// An element that gives none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::LiveSetting), None);
}
