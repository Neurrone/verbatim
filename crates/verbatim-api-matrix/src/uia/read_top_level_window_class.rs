//! `read TopLevelWindowClass` through UI Automation: the class of the top-level
//! window of the element's nearest window, read from Windows. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// The class of mockapp's window, which is top-level itself.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::TopLevelWindowClass),
        text("VerbatimMockAppWindow")
    );
}
