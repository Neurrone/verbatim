//! `read SystemMenu` through MSAA: whether the object's window has a system
//! menu, by its style, read from Windows. It cannot miss while the window is
//! there, so it has no `missing` outcome.

use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, after_gone, answer_alone, flag, msaa_child, property, read, values,
};

/// mockapp's window has one, and the list view in it, a child window, none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::SystemMenu),
        flag(true)
    );
    drop(app);
    let app = MockApp::start_native();
    let list = msaa_child(app.native("SysListView32"), 1);
    let item = values(&answer_alone(read(list, &[PropertyId::SystemMenu])));
    assert_eq!(item, [flag(false)]);
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so its window's style is read as
/// before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::SystemMenu])
    });
    assert_eq!(values(&outcome), [flag(true)]);
}
