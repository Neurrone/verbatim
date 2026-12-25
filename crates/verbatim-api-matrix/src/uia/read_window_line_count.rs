//! `read WindowLineCount` through UI Automation, of the element that is a window:
//! `msaa::read_window_line_count`'s cells, and none for an element that is no
//! window.

use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, answer_alone, path, path_name, property, window};

/// The lines of the window whose caret blinks in it, and 0 for one with none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start(Api::Uia);
    for lines in [3, 0] {
        app.apply(&format!("host-caret {lines}"));
        let read = path(window(&app), &[], &[PropertyId::WindowLineCount]);
        let count = Some(PropertyValue::Count(lines));
        assert_eq!(path_name(&answer_alone(read)), Ok(count));
    }
}

/// An element that is no window, in the window whose caret blinks, and the window
/// with its caret hidden.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("host-caret 3");
    let inside = property(&app, Child::Level, PropertyId::WindowLineCount);
    assert_eq!(inside, None);
    app.apply("host-caret hidden");
    let read = path(window(&app), &[], &[PropertyId::WindowLineCount]);
    assert_eq!(path_name(&answer_alone(read)), Ok(None));
}
