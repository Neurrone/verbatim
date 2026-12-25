//! `read Offscreen` through UI Automation: whether an element is off screen.
//! An element always answers, so it has no `missing`
//! outcome. Its `gone` is `step_read`'s: UI Automation fills the element's
//! cache in one call whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, flag, property};

/// An element is on screen unless it says it is not.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Offscreen),
        flag(false)
    );
    assert_eq!(
        property(&app, Child::Bare, PropertyId::Offscreen),
        flag(true)
    );
}
