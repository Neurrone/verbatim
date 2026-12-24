//! `event SystemCaret`: `EVENT_OBJECT_LOCATIONCHANGE` of the system caret,
//! which Windows raises as an edit control moves its caret, heard by the
//! listener's hooks.

use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::EventKind;

use crate::common::{Api, Listener, MockApp, OwnWindow, bring_to_front};

/// The caret's object id, `OBJID_CARET`.
const CARET: i32 = -8;

/// The caret of an edit control that has the focus moves, and the event names
/// that control's caret.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let _own = OwnWindow::show_in_front();
    bring_to_front(app.window());
    let edit = app.native("Edit");
    app.apply("focus-edit");
    let listener = Listener::hooks();
    app.apply("caret notes 3");
    let heard = listener.win_events(&[edit], &[EventKind::SystemCaret], 1);
    let caret = MsaaIds {
        window: edit,
        object: CARET,
        child: 0,
    };
    assert_eq!(heard[0].ids, caret);
}

/// The caret's moves and the window's name changes between them are heard in
/// the order they happened.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let _own = OwnWindow::show_in_front();
    bring_to_front(app.window());
    let edit = app.native("Edit");
    app.apply("focus-edit");
    let listener = Listener::hooks();
    for command in [
        "set-name notes One",
        "caret notes 3",
        "set-name notes Two",
        "caret notes 6",
    ] {
        app.apply(command);
    }
    let kinds = [EventKind::NameChange, EventKind::SystemCaret];
    let heard = listener.win_events(&[app.window(), edit], &kinds, 4);
    let heard: Vec<EventKind> = heard.iter().map(|tell| tell.event.kind()).collect();
    let [name, caret] = kinds;
    assert_eq!(heard, [name, caret, name, caret]);
}
