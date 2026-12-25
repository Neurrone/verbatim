//! `event SelectionWithin`: `EVENT_OBJECT_SELECTIONWITHIN`, many items selected
//! or cleared at once, heard by the listener's hooks, as Windows' list box
//! raises it.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::EventKind::{
    Selection, SelectionAdd, SelectionRemove, SelectionWithin,
};
use windows::Win32::UI::WindowsAndMessaging::{LB_SELITEMRANGE, LB_SETSEL};

use crate::common::control::{Controls, selected, send};
use crate::common::{Listener, MockApp};

/// Selects every item of the list box `list`, or clears them.
fn select_all(list: WindowHandle, on: bool) {
    send(list, LB_SETSEL, on.into(), -1);
}

/// Every day selected, and then two of them cleared: each is one event, of the
/// list itself and of no item, and the items are then read as they are.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();
    let kinds = [Selection, SelectionAdd, SelectionRemove, SelectionWithin];
    let within = [(SelectionWithin, on.days, 0)];
    let now = || [1, 2, 3].map(|child| selected(on.days, child));
    assert_eq!(now(), [false; 3]);
    select_all(on.days, true);
    assert_eq!(on.heard(&listener, &kinds, 1), within);
    assert_eq!(now(), [true; 3]);
    // The first and the last are the low and the high word.
    send(on.days, LB_SELITEMRANGE, 0, 1 << 16);
    assert_eq!(on.heard(&listener, &kinds, 1), within);
    assert_eq!(now(), [false, false, true]);
}

/// The changes of a list box and of a list view are heard in the order they
/// were made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();
    select_all(on.days, true);
    app.apply("select-item 0 on");
    select_all(on.days, false);
    app.apply("select-item 1 on");
    let kinds = [Selection, SelectionAdd, SelectionRemove, SelectionWithin];
    let expected = [
        (SelectionWithin, on.days, 0),
        (Selection, on.files, 1),
        (SelectionWithin, on.days, 0),
        (SelectionAdd, on.files, 2),
    ];
    assert_eq!(on.heard(&listener, &kinds, 4), expected);
}
