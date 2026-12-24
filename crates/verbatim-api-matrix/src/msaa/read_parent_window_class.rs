//! `read ParentWindowClass` through MSAA: the class of the parent of the
//! object's window, read from Windows.

use verbatim_model::WindowHandle;
use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, after_gone, answer_alone, msaa_child, property, read, text, values,
};

/// The desktop's class for mockapp's window, and that window's for the list view
/// in it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ParentWindowClass),
        text("#32769")
    );
    drop(app);
    let app = MockApp::start_native();
    let list = msaa_child(app.native("SysListView32"), 1);
    let item = values(&answer_alone(read(list, &[PropertyId::ParentWindowClass])));
    assert_eq!(item, [text("VerbatimMockAppWindow")]);
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so its window is read as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::ParentWindowClass])
    });
    assert_eq!(values(&outcome), [text("#32769")]);
}

/// The desktop window, the one window with no parent.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let desktop = verbatim_win32::window::desktop_window().and_then(WindowHandle::new);
    let desktop = Api::Msaa.window(desktop.expect("a desktop window"));
    let read = answer_alone(read(desktop, &[PropertyId::ParentWindowClass]));
    assert_eq!(values(&read), [None]);
}
