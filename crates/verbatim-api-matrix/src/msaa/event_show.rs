//! `event Show`: `EVENT_OBJECT_SHOW` of the system caret, the one Core follows,
//! which Windows raises as an edit control shows its caret, heard by the
//! listener's hooks.

use verbatim_protocol::peer::EventKind::{MsaaFocus, Show, SystemCaret};

use crate::common::control::{RIGHT, key};
use crate::common::{Api, CARET, CLIENT, Listener, MockApp};

/// An edit control given the focus tells of it, and then shows its caret,
/// named by the caret's object id in that control.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let edit = app.native("Edit");
    let listener = Listener::hooks();
    app.focus(edit);
    let heard = listener.win_events(&[edit], &[MsaaFocus, Show], 2);
    let heard = [0, 1].map(|event: usize| (heard[event].event.kind(), heard[event].ids.object));
    assert_eq!(heard, [(MsaaFocus, CLIENT), (Show, CARET)]);
}

/// A key moves the caret, and its show comes after its move; a second key's
/// come after both.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let edit = app.native("Edit");
    app.focus(edit);
    let listener = Listener::hooks();
    key(edit, RIGHT, None);
    key(edit, RIGHT, None);
    let heard = listener.win_events(&[edit], &[Show, SystemCaret], 4);
    let heard: Vec<_> = heard
        .iter()
        .map(|tell| (tell.event.kind(), tell.ids.object))
        .collect();
    let moved = (SystemCaret, CARET);
    let shown = (Show, CARET);
    assert_eq!(heard, [moved, shown, moved, shown]);
}
