//! `read WindowLineCount` through MSAA: one read of the property per outcome of
//! its own, of a window's client object, over mockapp's host window with a caret
//! of its own. Its `hang` is the messages'.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::StepOutcome;

use crate::common::{
    Api, Child, MockApp, Reader, answer_alone, msaa_child, node_of, path, path_name, property, read,
};

/// The lines of the client of the window at `handle`.
fn lines(handle: verbatim_model::WindowHandle) -> Option<PropertyValue> {
    let read = path(msaa_child(handle, 0), &[], &[PropertyId::WindowLineCount]);
    path_name(&answer_alone(read)).expect("the client")
}

/// The lines of the window whose caret blinks in it, and 0 for one with none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start(Api::Msaa);
    for count in [3, 0] {
        app.apply(&format!("host-caret {count}"));
        assert_eq!(lines(app.window()), Some(PropertyValue::Count(count)));
    }
}

/// A window with no caret, one with its caret hidden, and an object inside a
/// window whose caret blinks.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let mut app = MockApp::start(Api::Msaa);
    assert_eq!(lines(app.window()), None);
    app.apply("host-caret 3");
    let inside = property(&app, Child::Level, PropertyId::WindowLineCount);
    assert_eq!(inside, None);
    app.apply("host-caret hidden");
    assert_eq!(lines(app.window()), None);
}

/// A client kept from before its window closed is not there, which is no window
/// without lines.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    app.apply("host-caret 3");
    let mut reader = Reader::new();
    let client = msaa_child(app.window(), 0);
    let (client, mut kept) = node_of(&mut |steps| reader.keep(steps), &client);
    app.quit();
    let mut outcomes = reader.keep(vec![read(&client, &[PropertyId::WindowLineCount])]);
    assert!(
        matches!(outcomes.first(), Some(StepOutcome::NotThere(_))),
        "{outcomes:?}"
    );
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}
