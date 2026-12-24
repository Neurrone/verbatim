//! `event Foreground`: `EVENT_SYSTEM_FOREGROUND`, heard by the listener's
//! hooks.
//!
//! Windows raises neither this event nor a focus event for a window its own
//! thread still holds as active as it comes to the front. That happens for a
//! window that was refused the foreground as it started and is then brought to
//! the front, by a user's click too, and for one left and returned to before
//! its thread notices. It was observed on both runners, by a plain
//! `SetWinEventHook` as by the listener's (runs 51584431223 and 51585592500),
//! so no window here is its thread's active one before it comes to the front.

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
