//! `event Foreground`: `EVENT_SYSTEM_FOREGROUND`, heard by the listener's
//! hooks.
//!
//! No window here is its own thread's active one before it comes to the front.
//! Windows raises neither this event nor a focus event for one that is: a
//! window shown behind the others because its process was refused the
//! foreground, even when a user then clicks in it, or one brought back before
//! its thread has taken that it was left (Claude, 2026-12-24: a plain
//! `SetWinEventHook` heard as little as the listener's).

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::EventKind;

use crate::common::{CLIENT, Listener, MockApp, OwnWindow, bring_to_front};

/// An application's window comes to the front of the test's own, and the event
/// names it, as its client area.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let app = MockApp::start_group_box();
    let _own = OwnWindow::show_in_front();
    let listener = Listener::hooks();
    bring_to_front(app.window());
    let heard = listener.win_events(&[app.window()], &[EventKind::Foreground], 1);
    let client = MsaaIds {
        window: app.window(),
        object: CLIENT,
        child: 0,
    };
    assert_eq!(heard[0].ids, client);
    let front = verbatim_win32::window::foreground_window_handle();
    assert_eq!(front, Some(isize::from(app.window())));
}

/// Two windows that come to the front straight after each other are both
/// heard, in that order.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let app = MockApp::start_group_box();
    let _own = OwnWindow::show_in_front();
    let next = OwnWindow::show();
    let listener = Listener::hooks();
    let both = [app.window(), next.window()];
    for window in both {
        bring_to_front(window);
    }
    let heard = listener.win_events(&both, &[EventKind::Foreground], 2);
    let heard: Vec<WindowHandle> = heard.iter().map(|tell| tell.ids.window).collect();
    assert_eq!(heard, both);
}
