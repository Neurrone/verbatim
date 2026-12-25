//! `event SelectionRemove`: `EVENT_OBJECT_SELECTIONREMOVE`, an item no longer
//! selected, heard by the listener's hooks, as a list view raises it.

use verbatim_protocol::peer::EventKind::{Selection, SelectionAdd, SelectionRemove};

use crate::common::control::{Controls, selected};
use crate::common::{Listener, MockApp};

/// One of two selected items is cleared, and the event has its child id; it
/// alone is then read not selected. The last cleared is told so too.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.apply("select-item 0 on");
    app.apply("select-item 2 on");
    let listener = Listener::hooks();
    for (row, child, left) in [(2, 3, [true, false]), (0, 1, [false, false])] {
        app.apply(&format!("select-item {row} off"));
        assert_eq!(
            on.heard(&listener, &[SelectionRemove], 1),
            [(SelectionRemove, on.files, child)]
        );
        assert_eq!([1, 3].map(|child| selected(on.files, child)), left);
    }
}

/// Items cleared and selected in turn are told in that order.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.apply("select-item all on");
    let listener = Listener::hooks();
    for command in ["3 off", "0 off", "3 on", "1 off"] {
        app.apply(&format!("select-item {command}"));
    }
    let kinds = [Selection, SelectionAdd, SelectionRemove];
    let expected = [
        (SelectionRemove, on.files, 4),
        (SelectionRemove, on.files, 1),
        (SelectionAdd, on.files, 4),
        (SelectionRemove, on.files, 2),
    ];
    assert_eq!(on.heard(&listener, &kinds, 4), expected);
}
