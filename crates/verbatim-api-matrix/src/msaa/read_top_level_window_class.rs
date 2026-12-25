//! `read TopLevelWindowClass` through MSAA: the class of the top-level window of
//! the object's window, read from Windows.

use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, after_gone, answer_alone, msaa_child, read, text, values,
};

/// Mockapp's window's class for an item of the list view in it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_native();
    let list = msaa_child(app.native("SysListView32"), 1);
    let item = values(&answer_alone(read(
        list,
        &[PropertyId::TopLevelWindowClass],
    )));
    assert_eq!(item, [text("VerbatimMockAppWindow")]);
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so its window is read as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::TopLevelWindowClass])
    });
    assert_eq!(values(&outcome), [text("VerbatimMockAppWindow")]);
}
