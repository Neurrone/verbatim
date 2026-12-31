//! Taking the foreground for popups — NVDA's `prePopup`/`postPopup`
//! (`nvda/source/gui/__init__.py`).
//!
//! A menu popped from a window that is not in the foreground gets neither the
//! foreground nor keyboard focus. That breaks Verbatim twice over: Windows
//! raises no foreground-change event, so Core never starts an
//! outpost for our process and the menu is never read; and the menu cannot be
//! driven from the keyboard. NVDA solves this by making its main frame visible
//! and foreground around every popup, then restoring.
//!
//! The C++ layer hands over the native window handles of the hidden frame
//! and the dialogs, and the foreground is taken here through Win32.

use std::ffi::c_void;
use std::mem::size_of;

use verbatim_log::{self as log, Category};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VK_CONTROL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible, SW_SHOW,
    SetForegroundWindow, ShowWindow,
};

use crate::gui_thread::GuiThread;

/// The native window handle the C++ layer reported as an integer, or
/// `None` for 0, the window not existing.
pub(crate) fn hwnd_of(handle: usize) -> Option<HWND> {
    (handle != 0).then(|| HWND(std::ptr::with_exposed_provenance_mut::<c_void>(handle)))
}

/// Whether the current foreground window is visible: false when there is
/// none, or when it is a window that has been hidden, such as the hidden
/// frame left foreground as it hid. NVDA's `postPopup` asks this after
/// every popup.
pub(crate) fn visible_now() -> bool {
    // SAFETY: no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    // SAFETY: tolerates any handle, answering false for none or a gone one.
    !foreground.is_invalid() && unsafe { IsWindowVisible(foreground) }.as_bool()
}

/// Injects a bare `VK_CONTROL` down-then-up tap, satisfying Windows'
/// foreground-lock heuristic (which cares only that *some* key event was
/// just seen from this process, not what it was) before
/// [`raise_now`] attempts `SetForegroundWindow`.
///
/// A gesture that arrived via the control plane — every E2E test, and any
/// future remote-support session — has no physical input behind it, so
/// without this nudge `SetForegroundWindow` fails the heuristic outright and
/// falls back to the slow `AttachThreadInput` path below, observed live at
/// roughly two seconds; the tap cuts that to roughly 150 to 450 ms.
/// Deliberately `VK_CONTROL`, not `VK_MENU`: a lone Alt press activates menu
/// bars and bounces foreground straight back, also confirmed live.
fn nudge_foreground_lock() {
    // Tagged as Verbatim's own, so the keyboard hook does not take it for
    // a key press that cancels speech.
    let down = KEYBDINPUT {
        wVk: VK_CONTROL,
        dwFlags: KEYBD_EVENT_FLAGS(0),
        dwExtraInfo: verbatim_model::stroke::OWN_INPUT_TAG,
        ..Default::default()
    };
    let up = KEYBDINPUT {
        wVk: VK_CONTROL,
        dwFlags: KEYEVENTF_KEYUP,
        dwExtraInfo: verbatim_model::stroke::OWN_INPUT_TAG,
        ..Default::default()
    };
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: down },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: up },
        },
    ];
    // SAFETY: `inputs` is a fully initialized, correctly sized array of
    // INPUT structures; SendInput copies from it and does not retain a
    // reference afterward.
    unsafe {
        SendInput(&inputs, i32::try_from(size_of::<INPUT>()).unwrap_or(0));
    }
}

/// Brings `hwnd` to the foreground, working around Windows' foreground lock.
///
/// `SetForegroundWindow` only succeeds for a process that already owns the
/// foreground or the last input event. A control-plane-originated gesture has
/// no physical input behind it, so [`nudge_foreground_lock`] injects one
/// first; the direct call is then tried. When it still fails, we borrow the
/// right the standard way: attaching our input queue to the current
/// foreground thread's makes Windows treat the two as one for foreground
/// purposes, so the call is then permitted. The attachment is undone
/// immediately — leaving it in place would tie our input state to another
/// process. Only the thread that owns the window can attach its input so,
/// so it takes the GUI thread's token.
pub(crate) fn force_foreground(gui: GuiThread, hwnd: HWND) {
    gui.raise(hwnd, true);
}

/// Whether the foreground window belongs to another process than this
/// one, or there is none: NVDA's `prePopup` test before it raises its frame
/// (`gui/__init__.py` 186 to 188).
pub(crate) fn is_another_process_now() -> bool {
    // SAFETY: no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    let mut process = 0;
    // SAFETY: tolerates any handle, writing 0 for an invalid one.
    let _ = unsafe { GetWindowThreadProcessId(foreground, Some(&raw mut process)) };
    process != std::process::id()
}

/// Brings `hwnd` to the foreground without showing it, as NVDA's `Raise`
/// of its hidden frame does, working around Windows' foreground lock as
/// [`force_foreground`] says.
pub(crate) fn raise(gui: GuiThread, hwnd: HWND) {
    gui.raise(hwnd, false);
}

/// [`force_foreground`] if `show`, else [`raise`], of the window whose native handle is
/// `window`, as the live call they are: whether the foreground was taken.
pub(crate) fn raise_now(window: usize, show: bool) -> bool {
    let Some(hwnd) = hwnd_of(window) else {
        return false;
    };
    if show {
        // A plain Win32 window call on a window this process created (one of
        // its dialogs), its handle read fresh by the caller; a handle that has
        // gone makes it fail, which is ignored.
        // SAFETY: as above.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    }
    nudge_foreground_lock();
    // Plain Win32 window calls on a window this process created (the
    // hidden frame or one of its dialogs), its handle read fresh by the
    // caller; a handle that has gone makes them fail, which is ignored.
    // SAFETY: as above.
    let _ = unsafe { BringWindowToTop(hwnd) };
    // SAFETY: as above.
    if unsafe { SetForegroundWindow(hwnd) }.as_bool() {
        log::debug!(Category::Gui, "popup foreground taken directly");
        return true;
    }

    // SAFETY: no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_invalid() {
        log::warning!(
            Category::Gui,
            "popup foreground not taken: SetForegroundWindow failed and no foreground window exists to attach to"
        );
        return false;
    }
    // SAFETY: tolerates any handle, answering 0 for an invalid one.
    let foreground_thread = unsafe { GetWindowThreadProcessId(foreground, None) };
    // SAFETY: no preconditions.
    let our_thread = unsafe { GetCurrentThreadId() };
    if foreground_thread == 0 || foreground_thread == our_thread {
        log::warning!(
            Category::Gui,
            foreground_thread,
            "popup foreground not taken: SetForegroundWindow failed with no attachable foreground thread"
        );
        return false;
    }

    // SAFETY: two thread ids; the attachment is undone just below.
    if unsafe { AttachThreadInput(our_thread, foreground_thread, true) }.as_bool() {
        // SAFETY: as for the window calls above.
        let taken = unsafe { SetForegroundWindow(hwnd) }.as_bool();
        // SAFETY: as above.
        let _ = unsafe { BringWindowToTop(hwnd) };
        // SAFETY: undoes the attachment made above.
        let _ = unsafe { AttachThreadInput(our_thread, foreground_thread, false) };
        if taken {
            log::debug!(
                Category::Gui,
                "popup foreground taken via input-queue attachment"
            );
        } else {
            log::warning!(
                Category::Gui,
                "popup foreground not taken: SetForegroundWindow failed even attached to the foreground thread; popup may not be readable"
            );
        }
        taken
    } else {
        log::warning!(
            Category::Gui,
            "could not attach to the foreground thread; popup may not be readable"
        );
        false
    }
}
