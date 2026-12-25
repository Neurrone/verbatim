//! `event ValueChange`: `EVENT_OBJECT_VALUECHANGE`, heard by the listener's
//! hooks, as Windows' own controls raise it when a user changes one.

use verbatim_model::WindowHandle;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::EventKind::{StateChange, ValueChange};
use windows::Win32::UI::Controls::PBM_SETPOS;
use windows::Win32::UI::WindowsAndMessaging::{CB_SETCURSEL, WM_USER};

use crate::common::control::{Controls, DOWN, RIGHT, key, send};
use crate::common::{Listener, MockApp, msaa_child, property_after, text};

/// `TBM_SETPOS`, which the `windows` crate has not.
const TBM_SETPOS: u32 = WM_USER + 5;

/// The child of a slider that is the part past its thumb.
const PAST_THE_THUMB: i32 = 3;

/// The value now read of `control`.
fn value(control: WindowHandle) -> Option<PropertyValue> {
    property_after(Vec::new(), msaa_child(control, 0), PropertyId::Value)
}

/// Each control names itself, and a read then answers the new value. A combo
/// box whose choice its own program sets (`CB_SETCURSEL`) raises none, so the
/// one event is the key's. A slider first says that the part past its thumb
/// changed, which is another object than the slider. A progress bar says each
/// new position.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();

    assert_eq!(value(on.combo_box), text("Home"));
    send(on.combo_box, CB_SETCURSEL, 1, 0);
    assert_eq!(value(on.combo_box), text("This PC"));
    key(on.combo_box, DOWN, None);
    assert_eq!(on.changes(&listener, 1), [(ValueChange, on.combo_box, 0)]);
    assert_eq!(value(on.combo_box), text("Downloads"));

    let moved = [
        (StateChange, on.slider, PAST_THE_THUMB),
        (ValueChange, on.slider, 0),
    ];
    assert_eq!(value(on.slider), text("40"));
    send(on.slider, TBM_SETPOS, 1, 50);
    assert_eq!(on.changes(&listener, 2), moved);
    assert_eq!(value(on.slider), text("50"));
    key(on.slider, RIGHT, None);
    assert_eq!(on.changes(&listener, 2), moved);
    assert_eq!(value(on.slider), text("51"));

    assert_eq!(value(on.progress), text("43%"));
    send(on.progress, PBM_SETPOS, 50, 0);
    assert_eq!(on.changes(&listener, 1), [(ValueChange, on.progress, 0)]);
    assert_eq!(value(on.progress), text("50%"));
}

/// Changes of two controls are heard in the order they were made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();
    key(on.combo_box, DOWN, None);
    key(on.slider, RIGHT, None);
    key(on.combo_box, DOWN, None);
    let heard = on.changes(&listener, 4);
    let combo_box = (ValueChange, on.combo_box, 0);
    let part = (StateChange, on.slider, PAST_THE_THUMB);
    assert_eq!(
        heard,
        [combo_box, part, (ValueChange, on.slider, 0), combo_box]
    );
}
