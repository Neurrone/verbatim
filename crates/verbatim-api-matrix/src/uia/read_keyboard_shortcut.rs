//! `read KeyboardShortcut` through UI Automation: one read of the property
//! per outcome of its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, property, text};

/// The fixture's shortcut, a control's access key; and a real button's and
/// check box's, which its text marks.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::KeyboardShortcut),
        text("Alt+F")
    );
    drop(app);
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let read = |own| control::own(Api::Uia, own, PropertyId::KeyboardShortcut);
    assert_eq!(
        [read(on.save), read(on.history)],
        [text("Alt+s"), text("Alt+k")]
    );
}

/// A control with no shortcut, whose shortcut is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::KeyboardShortcut),
        text("")
    );
}
