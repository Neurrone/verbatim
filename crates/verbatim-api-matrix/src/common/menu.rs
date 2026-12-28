//! A real popup menu of mockapp's, opened, moved in and closed as its user does,
//! and the events Windows raises for it.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::{EventKind, WinEventTell};

use super::control::{DOWN, ESCAPE, post_key};
use super::{CLIENT, Listener, MockApp};

/// The class of a menu's window.
const MENU_CLASS: &str = "#32768";

/// The events of a menu's start and end.
pub const MENU_KINDS: [EventKind; 4] = [
    EventKind::MenuStart,
    EventKind::PopupStart,
    EventKind::PopupEnd,
    EventKind::MenuEnd,
];

/// Opens a menu of two items over `app`'s window, "Open" and "Copy path".
pub fn open(app: &mut MockApp) {
    app.apply(r#"popup-menu ["Open", "Copy path"]"#);
}

/// Moves to the next item of `app`'s open menu.
pub fn next_item(app: &MockApp) {
    post_key(app.window(), DOWN);
}

/// Closes `app`'s open menu with no item chosen. A test that expects its
/// `PopupStart` hears that first: the listener drops the event once the menu's
/// window is gone.
pub fn close(app: &MockApp) {
    post_key(app.window(), ESCAPE);
}

/// The next `count` events of `kinds` that `app`'s thread raises.
pub fn heard(
    listener: &Listener,
    app: &MockApp,
    kinds: &[EventKind],
    count: usize,
) -> Vec<WinEventTell> {
    listener.thread_events(app.window(), kinds, count)
}

/// The kinds of `heard`, in its order.
pub fn kinds(heard: &[WinEventTell]) -> Vec<EventKind> {
    heard.iter().map(|tell| tell.event.kind()).collect()
}

/// The window of the open menu that `started`, its `PopupStart`, names.
///
/// # Panics
///
/// When that names another window, or not the menu itself.
pub fn menu_window(started: &WinEventTell) -> WindowHandle {
    let ids = started.ids;
    let class = verbatim_win32::window::window_class_name(isize::from(ids.window));
    assert_eq!(
        (class.as_str(), ids.object, ids.child),
        (MENU_CLASS, CLIENT, 0)
    );
    ids.window
}
