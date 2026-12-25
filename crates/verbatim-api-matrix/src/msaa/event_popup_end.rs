//! `event PopupEnd`: `EVENT_SYSTEM_MENUPOPUPEND`, a popup menu closed, heard by
//! the listener's hooks, as Windows raises it.

use verbatim_protocol::peer::EventKind::{MenuEnd, PopupEnd, PopupStart};

use crate::common::menu::{close, heard, kinds, menu_window, open};
use crate::common::{Listener, MockApp};

/// The event names the menu's own window, or the desktop's once that is gone,
/// which it can be before the hook's thread hears of its end.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    open(&mut app);
    let menu = menu_window(&heard(&listener, &app, &[PopupStart], 1)[0]);
    close(&app);
    let ended = isize::from(heard(&listener, &app, &[PopupEnd], 1)[0].ids.window);
    let desktop = verbatim_win32::window::desktop_window();
    assert!(
        ended == isize::from(menu) || Some(ended) == desktop,
        "{ended} is neither the menu {menu:?} nor the desktop {desktop:?}"
    );
}

/// It ends after it was shown, and before its menu ends.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_controls();
    let listener = Listener::hooks();
    open(&mut app);
    close(&app);
    let three = heard(&listener, &app, &[PopupStart, PopupEnd, MenuEnd], 3);
    assert_eq!(kinds(&three), [PopupStart, PopupEnd, MenuEnd]);
}
