//! Windows of mockapp's that a test hides, or places under another.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, SW_HIDE, SW_SHOWNA, SetParent, SetWindowLongPtrW, ShowWindow, WS_CHILD,
};

/// Makes `child`, a top-level window, a shown child window of `parent`.
///
/// # Panics
///
/// When Windows does not make it one.
#[expect(unsafe_code, reason = "raw window calls on live windows")]
pub fn place_under(child: isize, parent: isize) {
    let (child, parent) = (HWND(child as *mut _), HWND(parent as *mut _));
    let style = isize::try_from(WS_CHILD.0).expect("a style");
    // SAFETY: a live window of mockapp's.
    unsafe { SetWindowLongPtrW(child, GWL_STYLE, style) };
    // SAFETY: two live windows of mockapp's.
    unsafe { SetParent(child, Some(parent)) }.expect("the parent is set");
    // SAFETY: a live window; the answer is only whether it was visible before.
    let _ = unsafe { ShowWindow(child, SW_SHOWNA) };
}

/// Hides `window`.
#[expect(unsafe_code, reason = "a raw window call on a live window")]
pub fn hide(window: isize) {
    // SAFETY: a live window of mockapp's; the answer is only whether it was
    // visible before.
    let _ = unsafe { ShowWindow(HWND(window as *mut _), SW_HIDE) };
}
