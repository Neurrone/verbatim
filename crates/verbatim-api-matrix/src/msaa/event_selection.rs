//! `event Selection`: `EVENT_OBJECT_SELECTION`, one item selected and no other,
//! heard by the listener's hooks, as Windows' own controls raise it.

use verbatim_protocol::peer::EventKind::{MsaaFocus, Selection, SelectionRemove};

use crate::common::control::{Controls, DOWN, key, selected};
use crate::common::{Listener, MockApp};

/// An arrow key selects the item it moves to in a list view, a tree view and a
/// list box: the event has the item's child id, and the item is then read
/// selected.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.apply("focus-item 0");
    let listener = Listener::hooks();
    for (control, next) in [(on.files, 2), (on.days, 2)] {
        app.focus(control);
        key(control, DOWN, None);
        assert_eq!(
            on.heard(&listener, &[Selection], 1),
            [(Selection, control, next)]
        );
        assert_eq!(
            [1, next].map(|child| selected(control, child)),
            [false, true]
        );
    }
    // A tree view selects its first item as it takes the focus.
    app.focus(on.tree);
    key(on.tree, DOWN, None);
    let both = [(Selection, on.tree, 1), (Selection, on.tree, 4)];
    assert_eq!(on.heard(&listener, &[Selection], 2), both);
    assert_eq!([1, 4].map(|child| selected(on.tree, child)), [false, true]);
}

/// Two arrow keys in a list view: the focus of each item comes before its
/// selection, and the item left is told as no longer selected before both.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.apply("focus-item 0");
    app.focus(on.files);
    let listener = Listener::hooks();
    key(on.files, DOWN, None);
    key(on.files, DOWN, None);
    let kinds = [MsaaFocus, Selection, SelectionRemove];
    let expected = [
        (MsaaFocus, on.files, 2),
        (Selection, on.files, 2),
        (SelectionRemove, on.files, 2),
        (MsaaFocus, on.files, 3),
        (Selection, on.files, 3),
    ];
    assert_eq!(on.heard(&listener, &kinds, 5), expected);
}
