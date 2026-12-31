//! How a window that has gone is judged, over the live calls.
// Test code may panic, index, cast and compute freely.
#![allow(clippy::expect_used)]
#![expect(unsafe_code, reason = "the test makes a window and destroys it")]

use verbatim_model::WindowHandle;
use verbatim_reader_rules::answers::windows::{Readability, readability};
use verbatim_recording::recorder::unrecorded;
use verbatim_win32::window::handle_value;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::w;

/// A destroyed window is gone, never hung: a call into it fails by itself.
#[test]
fn a_destroyed_window_is_judged_gone_and_not_hung() {
    // SAFETY: a message-only window of a system class, with no parameter that
    // points anywhere, on this thread.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    }
    .expect("a window");
    let judged = || {
        let window = WindowHandle::new(handle_value(window)).expect("a window");
        let Ok(judged) = readability(&mut verbatim_live::system(unrecorded()), window);
        judged
    };
    assert_eq!(judged(), Readability::Readable);
    // SAFETY: made on this thread, destroyed once.
    unsafe { DestroyWindow(window) }.expect("destroyed");
    assert_eq!(judged(), Readability::Gone);
    assert!(!judged().is_hung());
}
