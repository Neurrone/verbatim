//! `read RawWindow` through MSAA: the class and the control id of the object's
//! window, read from Windows. It cannot miss while the window is there, so it
//! has no `missing` outcome.

use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, after_gone, answer_alone, msaa_child, property, raw_window, read, values,
};

/// The class of mockapp's window, which has no control id, as Windows' 0 says, and
/// those the list view in it was made with.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::RawWindow),
        raw_window("VerbatimMockAppWindow", 0)
    );
    drop(app);
    let app = MockApp::start_native();
    let list = msaa_child(app.native("SysListView32"), 1);
    let item = values(&answer_alone(read(list, &[PropertyId::RawWindow])));
    assert_eq!(item, [raw_window("SysListView32", 1001)]);
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so its window is read as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::RawWindow])
    });
    let window = raw_window("VerbatimMockAppWindow", 0);
    assert_eq!(values(&outcome), [window]);
}
