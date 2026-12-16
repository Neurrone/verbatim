//! Marks Core's hidden 1x1 main frame with a window property
//! (`books/dev/src/explanation/architecture.md`, "The processes and what
//! each owns", decision D9), which nothing reads: Core's rule for its own
//! program's invisible windows silences the frame as it transits real focus
//! around the Verbatim menu and the settings dialog (see
//! [`crate::pre_popup`] and [`crate::post_popup`]). `mark` is
//! called once, right after the frame is built; `unmark` is called at
//! shutdown so the property does not outlive the window.

use std::ffi::c_void;

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::UI::WindowsAndMessaging::{RemovePropW, SetPropW};
use windows::core::HSTRING;

use verbatim_model::HIDDEN_FRAME_WINDOW_PROP;

/// A non-null value for the property, which nothing reads.
fn sentinel() -> HANDLE {
    HANDLE(std::ptr::dangling_mut::<c_void>())
}

/// Stamps `hwnd` with the hidden-frame marker property.
pub(crate) fn mark(hwnd: HWND) {
    let name = HSTRING::from(HIDDEN_FRAME_WINDOW_PROP);
    // SAFETY: `hwnd` is a live window handle just obtained from the frame
    // that owns it; the property value is an opaque sentinel, never read
    // back as a real handle.
    unsafe {
        let _ = SetPropW(hwnd, &name, Some(sentinel()));
    }
}

/// Removes the hidden-frame marker property from `hwnd`.
pub(crate) fn unmark(hwnd: HWND) {
    let name = HSTRING::from(HIDDEN_FRAME_WINDOW_PROP);
    // SAFETY: `hwnd` is a live window handle whose property was set by
    // `mark`; removing an absent property is a documented no-op failure.
    unsafe {
        let _ = RemovePropW(hwnd, &name);
    }
}
