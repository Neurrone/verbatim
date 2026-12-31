//! A top-level window for a test, never shown.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
};
use windows::core::w;

/// A popup of this thread's, never shown, destroyed on drop.
pub(crate) struct TestWindow(pub(crate) HWND);

impl TestWindow {
    /// Makes one of the extended style `style`.
    pub(crate) fn new(style: WINDOW_EX_STYLE) -> Self {
        // SAFETY: a class of Windows' own and static strings.
        let window = unsafe {
            CreateWindowExW(
                style,
                w!("STATIC"),
                w!("made by a test"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        };
        Self(window.expect("creates a window"))
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: a live window of this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
