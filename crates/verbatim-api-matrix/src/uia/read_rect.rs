//! `read Rect` through UI Automation: where an element is on the screen. Its
//! `gone` is `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, property};

/// Real controls are where Windows says their windows are, and an item of a
/// list box where MSAA says it is.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    for own in [on.check_box, on.slider, on.tree] {
        let read = control::own(Api::Uia, own, PropertyId::Rect);
        assert_eq!(read, control::place(own));
    }
    let item = |api| control::of_item(api, on.days, 2, PropertyId::Rect);
    assert!(matches!(item(Api::Uia), Some(PropertyValue::Rect(_))));
    assert_eq!(item(Api::Uia), item(Api::Msaa));
}

/// An element whose provider answers an empty place, which UI Automation tells
/// as none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::Rect), None);
}
