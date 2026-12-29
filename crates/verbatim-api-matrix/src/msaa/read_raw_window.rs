//! `read RawWindow` through MSAA: what Windows tells of the object's window. It cannot miss while the window is there, so it
//! has no `missing` outcome.

use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, after_gone, answer_alone, list_window, msaa_child, own_window, property,
    read, values,
};

/// Mockapp's window, and a list view in it, each as it was made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::RawWindow),
        own_window()
    );
    drop(app);
    let app = MockApp::start_native();
    let list = msaa_child(app.native("SysListView32"), 1);
    let item = values(&answer_alone(read(list, &[PropertyId::RawWindow])));
    assert_eq!(item, [list_window()]);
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
    assert_eq!(values(&outcome), [own_window()]);
}
