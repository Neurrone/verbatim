//! `event MenuEnd`: `EVENT_SYSTEM_MENUEND`, a menu over, heard by the listener's
//! hooks, as Windows raises it for a real popup menu.

use verbatim_protocol::peer::EventKind::MenuEnd;

use crate::common::menu::{MENU_KINDS, close, heard, kinds, open};
use crate::common::{CLIENT, Listener, MockApp};

/// The event names the window that opened the menu, as its start did.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    open(&mut app);
    close(&app);
    let ids = heard(&listener, &app, &[MenuEnd], 1)[0].ids;
    assert_eq!(
        (ids.window, ids.object, ids.child),
        (app.window(), CLIENT, 0)
    );
}

/// It is the last of the four events of a menu opened and closed.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    open(&mut app);
    let mut four = heard(&listener, &app, &MENU_KINDS, 2);
    close(&app);
    four.extend(heard(&listener, &app, &MENU_KINDS, 2));
    assert_eq!(kinds(&four), MENU_KINDS);
}
