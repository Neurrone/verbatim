//! `read WindowClass` through UI Automation: the class of the node's
//! window, read from Windows. It cannot miss while the node is there, so it
//! has no `missing` outcome. Its `gone` is `step_read`'s: UI Automation
//! fills the element's cache in one call whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// The class of mockapp's window.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::WindowClass),
        text("VerbatimMockAppWindow")
    );
}
