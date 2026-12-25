//! `read NativeWindow` through MSAA: the window an object is in. It cannot miss
//! while the window is there, so it has no `missing` outcome.

use verbatim_model::WindowHandle;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, after_gone, property, read, values};

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
const fn window(window: WindowHandle) -> Option<PropertyValue> {
    Some(PropertyValue::Window(window))
}

/// mockapp's window, of an object in it; and of a real control and of an item
/// of one, the control's.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::NativeWindow),
        window(app.window())
    );
    drop(app);
    let app = MockApp::start_controls();
    let days = Controls::of(&app).days;
    let own = control::own(Api::Msaa, days, PropertyId::NativeWindow);
    let item = control::of_item(Api::Msaa, days, 1, PropertyId::NativeWindow);
    assert_eq!([own, item], [window(days), window(days)]);
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so its window is read as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::NativeWindow])
    });
    assert_eq!(values(&outcome), [window(app.window())]);
}
