//! `event SelectionAdd`: `EVENT_OBJECT_SELECTIONADD`, an item selected beside
//! others, heard by the listener's hooks, as a list view raises it.

use verbatim_protocol::peer::EventKind::{Selection, SelectionAdd};

use crate::common::control::{Controls, selected};
use crate::common::{Listener, MockApp};

/// The first item selected is told as the selection, and one beside it as
/// added, by its child id; both are then read selected.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();
    app.apply("select-item 0 on");
    app.apply("select-item 2 on");
    assert_eq!(
        on.heard(&listener, &[Selection, SelectionAdd], 2),
        [(Selection, on.files, 1), (SelectionAdd, on.files, 3)]
    );
    let now = [1, 2, 3].map(|child| selected(on.files, child));
    assert_eq!(now, [true, false, true]);
}

/// Every item selected at once is told item by item, from the first, the one
/// already selected left out.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.apply("select-item 1 on");
    let listener = Listener::hooks();
    app.apply("select-item all on");
    let added = [1, 3, 4].map(|child| (SelectionAdd, on.files, child));
    assert_eq!(on.heard(&listener, &[Selection, SelectionAdd], 3), added);
}
