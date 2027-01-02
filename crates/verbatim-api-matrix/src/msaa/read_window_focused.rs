//! `read WindowFocused` through MSAA: whether the object's window has the
//! keyboard focus of its own thread, read from Windows. It cannot miss while the
//! window is there, so it has no `missing` outcome.

use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, OwnWindow, answer_alone, bring_to_front, flag, msaa_child, property_gone,
    read, until_unfocused, values,
};

/// mockapp's edit control is given the focus, so its window has it and the
/// window around it has not. With another program's window in front neither has
/// it, once mockapp's thread has handled losing its place.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let own = OwnWindow::show_in_front();
    bring_to_front(app.window());
    app.apply("focus-edit");
    let focused = |window| {
        let set = [PropertyId::WindowFocused];
        values(&answer_alone(read(msaa_child(window, 0), &set)))
    };
    let edit = app.native("Edit");
    assert_eq!(focused(edit), [flag(true)]);
    assert_eq!(focused(app.window()), [flag(false)]);
    bring_to_front(own.window());
    until_unfocused(app.window());
    assert_eq!(focused(edit), [flag(false)]);
    assert_eq!(focused(app.window()), [flag(false)]);
}

/// The read makes no call into the application: an object gone where it stands
/// is named by its window and ids, so its window, which has the focus, is asked about
/// as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let _own = app.in_front();
    app.focus(app.window());
    let gone = property_gone(&mut app, Child::Notes, PropertyId::WindowFocused);
    assert_eq!(gone, flag(true));
}
