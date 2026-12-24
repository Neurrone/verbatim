//! `read WindowControlId` through MSAA: the control id of the object's
//! window, read from Windows. It cannot miss while the window is there, so it
//! has no `missing` outcome.

use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, after_gone, answer_alone, integer, msaa_child, property, read, values,
};

/// mockapp's window has none, which Windows answers as 0, and the list view in
/// it the one it was made with.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::WindowControlId),
        integer(0)
    );
    drop(app);
    let app = MockApp::start_native();
    let list = msaa_child(app.native("SysListView32"), 1);
    let item = values(&answer_alone(read(list, &[PropertyId::WindowControlId])));
    assert_eq!(item, [integer(1001)]);
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so its window is read as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::WindowControlId])
    });
    assert_eq!(values(&outcome), [integer(0)]);
}
