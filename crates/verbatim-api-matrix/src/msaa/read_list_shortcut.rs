//! `read ListShortcut` through MSAA: one read of the property per outcome of
//! its own, over mockapp's fixture of details. Its `gone` is `step_read`'s:
//! the read is a call to the object, which fails as every such call does once
//! the object has gone.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// A list's shortcut.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ListShortcut),
        text("Alt+F")
    );
}

/// A shortcut of a control that is no list is not read, as NVDA says an
/// entered list's alone.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Msaa);
    assert_eq!(property(&app, Child::Level, PropertyId::ListShortcut), None);
}
