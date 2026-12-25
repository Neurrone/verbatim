//! `event MenuStart`: `EVENT_SYSTEM_MENUSTART`, a menu beginning, heard by the
//! listener's hooks, as Windows raises it for a real popup menu.

use verbatim_protocol::peer::EventKind::{MenuEnd, MenuStart};

use crate::common::menu::{close, heard, kinds, open};
use crate::common::{CLIENT, Listener, MockApp};

/// The event names the window that opened the menu, not the menu, and its
/// client area, by which the listener tells of a window's own object.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    open(&mut app);
    let ids = heard(&listener, &app, &[MenuStart], 1)[0].ids;
    assert_eq!(
        (ids.window, ids.object, ids.child),
        (app.window(), CLIENT, 0)
    );
    close(&app);
}

/// Two menus in turn: the first has ended before the second starts.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    for _ in 0..2 {
        open(&mut app);
        close(&app);
    }
    let four = heard(&listener, &app, &[MenuStart, MenuEnd], 4);
    assert_eq!(kinds(&four), [MenuStart, MenuEnd, MenuStart, MenuEnd]);
}
