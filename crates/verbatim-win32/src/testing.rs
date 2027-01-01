//! A window for another crate's test.

// Only a test's build has it.
#![allow(clippy::expect_used)]

use std::sync::mpsc::channel;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
};
use windows::core::w;

/// Makes a hidden top-level window, on a thread of its own that serves it until the
/// process ends, and gives its handle.
///
/// # Panics
///
/// The window cannot be made.
#[must_use]
pub fn served_window() -> isize {
    let (made, window) = channel();
    std::thread::spawn(move || {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("VerbatimTestServed"),
            ..WNDCLASSW::default()
        };
        // SAFETY: the class names a static string and a procedure that lives for the
        // process; registering it twice fails harmlessly.
        let _ = unsafe { RegisterClassW(&raw const class) };
        // SAFETY: a hidden top-level window of that class, with no parent, menu or
        // creation data.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.lpszClassName,
                w!("Verbatim test"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .expect("a window");
        let _ = made.send(super::window::handle_value(window));
        let mut message = MSG::default();
        // SAFETY: this thread's own queue, each message dispatched as taken; nothing
        // posts it a quit.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
            // SAFETY: a message just taken from this thread's queue.
            unsafe { DispatchMessageW(&raw const message) };
        }
    });
    window.recv().expect("the window")
}

/// Leaves each message to Windows.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the arguments this procedure was called with.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
