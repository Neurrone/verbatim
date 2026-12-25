//! `read NativeWindow` through UI Automation: the window an element is, over
//! mockapp's fixture. Its `gone` is `step_read`'s: UI Automation fills the
//! element's cache in one call whatever property it names.

use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, answer_alone, path, property, values, window};

/// Mockapp's window, of the element that is it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    let read = answer_alone(path(window(&app), &[], &[PropertyId::NativeWindow]));
    assert_eq!(values(&read), [Some(PropertyValue::Window(app.window()))]);
}

/// An element inside it, which is no window.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Notes, PropertyId::NativeWindow), None);
}
