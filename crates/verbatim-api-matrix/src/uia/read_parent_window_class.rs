//! `read ParentWindowClass` through UI Automation: the class of the parent of the
//! element's nearest window, read from Windows. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::WindowHandle;
use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, answer_alone, property, read, text, values};

/// The desktop window's class, whose child mockapp's window is.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ParentWindowClass),
        text("#32769")
    );
}

/// The desktop window, the one window with no parent.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let desktop = verbatim_win32::window::desktop_window().and_then(WindowHandle::new);
    let desktop = Api::Uia.window(desktop.expect("a desktop window"));
    let read = answer_alone(read(desktop, &[PropertyId::ParentWindowClass]));
    assert_eq!(values(&read), [None]);
}
