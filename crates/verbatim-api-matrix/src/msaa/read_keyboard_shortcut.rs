//! `read KeyboardShortcut` through MSAA: one read of the property per outcome
//! of its own, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: the read is a call to the object, which fails as every such
//! call does once the object has gone.

use verbatim_model::property::PropertyId;

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, property, text};

/// The fixture's shortcut; and a real button's and check box's access key,
/// which its text marks.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::KeyboardShortcut),
        text("Alt+F")
    );
    drop(app);
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let read = |own| control::own(Api::Msaa, own, PropertyId::KeyboardShortcut);
    assert_eq!(
        [read(on.save), read(on.history)],
        [text("Alt+s"), text("Alt+k")]
    );
}

/// An object with no shortcut.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Msaa);
    assert_eq!(
        property(&app, Child::Bare, PropertyId::KeyboardShortcut),
        None
    );
}
