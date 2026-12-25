//! `event Hide`: `EVENT_OBJECT_HIDE` of the system caret, the one Core follows,
//! which Windows raises as an edit control hides its caret, heard by the
//! listener's hooks.

use verbatim_protocol::peer::EventKind::{Hide, MsaaFocus, Show, SystemCaret};

use crate::common::control::{RIGHT, key};
use crate::common::{Api, CARET, CLIENT, Listener, MockApp};

/// An edit control that loses the focus hides its caret, named by the caret's
/// object id in that control, before the window that takes the focus tells of it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let edit = app.native("Edit");
    app.focus(edit);
    let listener = Listener::hooks();
    app.focus(app.window());
    let heard = listener.win_events(&[edit, app.window()], &[Hide, MsaaFocus], 2);
    let heard = [0, 1].map(|event: usize| {
        let tell = &heard[event];
        (tell.event.kind(), tell.ids.window, tell.ids.object)
    });
    let expected = [(Hide, edit, CARET), (MsaaFocus, app.window(), CLIENT)];
    assert_eq!(heard, expected);
}

/// A key hides the caret, moves it and shows it again, in that order, though the
/// user sees no change but its place.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let edit = app.native("Edit");
    app.focus(edit);
    let listener = Listener::hooks();
    key(edit, RIGHT, None);
    let heard = listener.win_events(&[edit], &[Hide, SystemCaret, Show], 3);
    let heard: Vec<_> = heard
        .iter()
        .map(|tell| (tell.event.kind(), tell.ids.object))
        .collect();
    assert_eq!(heard, [(Hide, CARET), (SystemCaret, CARET), (Show, CARET)]);
}
