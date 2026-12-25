//! `read Rect` through MSAA: where an object is on the screen. Its `gone` is
//! `step_read`'s: the read is a call to the object, which fails as every such
//! call does once the object has gone.

use verbatim_model::Rect;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, property};

/// Real controls are where Windows says their windows are, and a list box's
/// second item below its first, as wide as the list.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    for own in [on.check_box, on.slider, on.tree] {
        let read = control::own(Api::Msaa, own, PropertyId::Rect);
        assert_eq!(read, control::place(own));
    }
    let item = |nth| match control::of_item(Api::Msaa, on.days, nth, PropertyId::Rect) {
        Some(PropertyValue::Rect(rect)) => rect,
        other => panic!("no place: {other:?}"),
    };
    let first = item(1);
    assert_eq!(
        item(2),
        Rect {
            top: first.top + first.height,
            ..first
        }
    );
    assert_eq!((first.width, first.height > 0), (200, true));
}

/// An object that answers no place, all 0.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Msaa);
    let none = Rect {
        left: 0,
        top: 0,
        width: 0,
        height: 0,
    };
    assert_eq!(
        property(&app, Child::Bare, PropertyId::Rect),
        Some(PropertyValue::Rect(none))
    );
}
