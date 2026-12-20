//! The hook's count of the key transitions raw input reported that its
//! procedure was not called for (`docs/design/containment.md`, section 4):
//! Windows removes a low-level hook in silence, so the hook thread's
//! message-only window takes the keyboard's raw input, each keyboard
//! `WM_INPUT` adds one to the count, and each call of the procedure sets it
//! to 0. Both are messages of the one hook thread, so the count is that
//! thread's own and the two are compared in order.
//!
//! Its crossing of [`APPEARS_REMOVED`] is told to Core once, through the
//! hook's ports, since the hook thread may not log. Nothing is reinstalled.
//! This module runs on the hook thread, under its rule
//! (`xtask/src/ownership.rs`, the hook rule).
//!
//! The registration follows the window in front ([`RawInputWindow`]):
//! Windows calls no low-level keyboard hook of a process while a window of
//! that process is in front and the process has the keyboard's raw input
//! registered, so a registration held while Core's own menu or dialog is in
//! front would leave Verbatim deaf in it (`verbatim_menu_exit`).

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_HEADER, RIDEV_INPUTSINK,
    RIDEV_REMOVE, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow,
    GetWindowThreadProcessId, HWND_MESSAGE, RegisterClassExW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WINEVENT_OUTOFCONTEXT, WNDCLASSEXW,
};
use windows::core::{Error, w};

/// How many key transitions raw input may report since the procedure's
/// last call before the hook appears removed: more than the keys in flight
/// between the two can explain (Claude, 2026-12-08).
pub(crate) const APPEARS_REMOVED: u32 = 11;

/// The count, and whether a raw input that could not be read has been told.
#[derive(Debug, Default)]
pub(crate) struct RawCount {
    /// The keyboard transitions raw input reported since the procedure's
    /// last call.
    since_call: u32,
    /// Whether a `WM_INPUT` whose header could not be read has been told,
    /// so it is told once (`docs/design/containment.md`, section 8.4).
    unread_told: bool,
}

/// What one keyboard transition from raw input did to the count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Counted {
    /// The count is below [`APPEARS_REMOVED`], or already past it.
    Counted,
    /// The count reached [`APPEARS_REMOVED`] with this transition: the
    /// hook appears removed.
    Crossed,
}

impl RawCount {
    /// The procedure was called: the count starts again from 0, so a past
    /// lead cannot hide a later removal.
    pub(crate) fn called(&mut self) {
        self.since_call = 0;
    }

    /// Raw input reported a keyboard transition. The count goes on past
    /// the crossing, so its crossing is told once until the next call.
    pub(crate) fn reported(&mut self) -> Counted {
        self.since_call = self.since_call.saturating_add(1);
        if self.since_call == APPEARS_REMOVED {
            Counted::Crossed
        } else {
            Counted::Counted
        }
    }

    /// A `WM_INPUT` could not be read, and is not counted: whether this is
    /// the first, which alone is told.
    pub(crate) fn unread(&mut self) -> bool {
        !std::mem::replace(&mut self.unread_told, true)
    }
}

/// What a `WM_INPUT` reported, read from its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RawInput {
    /// A keyboard's transition.
    Keyboard,
    /// Another device's input, which no registration of the hook thread's
    /// asks for.
    Other,
}

/// Reads the header of the `WM_INPUT` whose `lParam` is `input`: one local
/// call, which copies the header and takes no lock.
///
/// # Errors
///
/// `GetRawInputData` failed or copied less than a header.
pub(crate) fn read(input: LPARAM) -> windows::core::Result<RawInput> {
    let mut header = RAWINPUTHEADER::default();
    let header_size = HEADER_SIZE;
    let mut size = header_size;
    // SAFETY: `input` is the handle a `WM_INPUT` carries, read before the
    // message is dispatched; `header` and `size` are this frame's, and
    // `size` gives `header`'s size.
    let copied = unsafe {
        GetRawInputData(
            HRAWINPUT(std::ptr::with_exposed_provenance_mut(
                input.0.cast_unsigned(),
            )),
            RID_HEADER,
            Some((&raw mut header).cast()),
            &raw mut size,
            header_size,
        )
    };
    if copied != header_size {
        // `u32::MAX` is the failure, whose error the thread keeps.
        return Err(Error::from_thread());
    }
    Ok(if header.dwType == RIM_TYPEKEYBOARD.0 {
        RawInput::Keyboard
    } else {
        RawInput::Other
    })
}

/// The hook thread's message-only window and its registration for the
/// keyboard's raw input, until dropped, which removes both.
///
/// The registration is held only while the window in front belongs to
/// another process, or there is none, and removed while one of this
/// process is in front, decided at each change of the window in front from
/// the window the change names (Claude, 2026-12-20): measured, Windows calls
/// no low-level keyboard hook of a process while a window of that process
/// is in front and the process has the keyboard's raw input registered,
/// with `RIDEV_INPUTSINK`, `RIDEV_EXINPUTSINK`, `RIDEV_NOLEGACY` or
/// `RIDEV_DEVNOTIFY`, and registered from the window's own thread too;
/// Microsoft's pages do not say so
/// (`a_window_of_the_hooks_process_in_front_still_has_its_keys_hooked`).
#[derive(Debug)]
pub(crate) struct RawInputWindow {
    window: HWND,
    registration: Registration,
}

/// Whether the keyboard's raw input is registered to the window now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Registration {
    /// Registered: the window takes the keyboard's raw input.
    Registered,
    /// Not registered: a window of this process is in front, or the
    /// window was just made.
    Removed,
}

impl RawInputWindow {
    /// Makes the window on the calling thread, the hook thread's, and
    /// registers it for the keyboard's raw input unless a window of this
    /// process is in front ([`RawInputWindow::follow_foreground`]).
    ///
    /// # Errors
    ///
    /// The window could not be made or registered.
    pub(crate) fn register() -> windows::core::Result<Self> {
        // SAFETY: takes no pointer; this process's module.
        let module = unsafe { GetModuleHandleW(None) }?;
        let class = w!("VerbatimKeyCount");
        let description = WNDCLASSEXW {
            cbSize: CLASS_SIZE,
            lpfnWndProc: Some(count_window),
            hInstance: module.into(),
            lpszClassName: class,
            ..WNDCLASSEXW::default()
        };
        // SAFETY: `description` is complete; a second hook thread of the
        // process finds the class registered, which its window then uses.
        let _ = unsafe { RegisterClassExW(&raw const description) };
        // SAFETY: a message-only window of the class above, of no menu and
        // no creation data.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(module.into()),
                None,
            )
        }?;
        let mut made = Self {
            window,
            registration: Registration::Removed,
        };
        // SAFETY: a local read with no preconditions.
        made.follow_foreground(unsafe { GetForegroundWindow() })?;
        Ok(made)
    }

    /// Registers the window for the keyboard's raw input with
    /// `RIDEV_INPUTSINK`, so it takes input when it is not in front, and
    /// without `RIDEV_NOLEGACY`, so applications' key messages are
    /// untouched, while `front`, the window in front, belongs to another
    /// process or there is none; removes the registration while it belongs
    /// to this process. `front` is the window a change of the window in
    /// front names, not `GetForegroundWindow` read as the change is
    /// handled, which, measured, can still give the window before when the
    /// change is this process's own (the change's procedure ran before
    /// `SetForegroundWindow` returned on the window's thread). Changes come
    /// in the order Windows made them, so the last one handled names the
    /// window in front.
    ///
    /// # Errors
    ///
    /// Windows refused the change, which leaves the registration as it was.
    pub(crate) fn follow_foreground(&mut self, front: HWND) -> windows::core::Result<()> {
        let wanted = if is_own(front) {
            Registration::Removed
        } else {
            Registration::Registered
        };
        if wanted == self.registration {
            return Ok(());
        }
        let device = match wanted {
            Registration::Registered => keyboard(RIDEV_INPUTSINK, self.window),
            // A removal names no window.
            Registration::Removed => keyboard(RIDEV_REMOVE, HWND::default()),
        };
        // SAFETY: one complete device description of its own size.
        unsafe { RegisterRawInputDevices(&[device], DEVICE_SIZE) }?;
        self.registration = wanted;
        Ok(())
    }
}

impl Drop for RawInputWindow {
    fn drop(&mut self) {
        if self.registration == Registration::Registered {
            // SAFETY: removes this process's keyboard registration, which
            // only this window holds; a removal names no window.
            unsafe {
                let _ = RegisterRawInputDevices(
                    &[keyboard(RIDEV_REMOVE, HWND::default())],
                    DEVICE_SIZE,
                );
            }
        }
        // SAFETY: the window this thread made.
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

/// Whether `window` belongs to this process, a window that has gone
/// belonging to none: one local read.
fn is_own(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: tolerates any handle, writing nothing and answering 0 for
    // one that has gone; `process` is this frame's.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    // SAFETY: no preconditions.
    thread != 0 && process == unsafe { GetCurrentProcessId() }
}

/// The hook thread's out-of-context hook of the changes of the window in
/// front, which its raw-input registration follows, until dropped.
#[derive(Debug)]
pub(crate) struct ForegroundChanges(HWINEVENTHOOK);

impl ForegroundChanges {
    /// Hooks the changes of the window in front for the calling thread,
    /// the hook thread, whose loop takes them.
    ///
    /// # Errors
    ///
    /// Windows installed no hook.
    pub(crate) fn hook() -> windows::core::Result<Self> {
        // SAFETY: an out-of-context hook of one event for every process,
        // whose procedure lives as long as the process.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(foreground_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self(hook))
    }
}

impl Drop for ForegroundChanges {
    fn drop(&mut self) {
        // SAFETY: the hook this thread installed, not yet unhooked.
        unsafe {
            let _ = UnhookWinEvent(self.0);
        }
    }
}

/// The procedure of [`ForegroundChanges`], which Windows calls from the
/// hook thread's `GetMessageW`, between keys: the registration follows
/// `window`, the new window in front. A refused change is not told, since
/// the hook thread may not log, and the next change decides again. Nothing
/// in it can panic.
///
/// # Safety
///
/// Called by the system with a `WinEvent` procedure's arguments; it reads
/// only the window, as a handle.
unsafe extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    crate::hook::follow_foreground(window);
}

/// The size of one device description, as `RegisterRawInputDevices` asks.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a struct of a few bytes, whose size always fits in a u32"
)]
const DEVICE_SIZE: u32 = size_of::<RAWINPUTDEVICE>() as u32;

/// The size of a window class's description, as `RegisterClassExW` asks.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a struct of a few bytes, whose size always fits in a u32"
)]
const CLASS_SIZE: u32 = size_of::<WNDCLASSEXW>() as u32;

/// The size of a raw input's header, as `GetRawInputData` asks.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a struct of a few bytes, whose size always fits in a u32"
)]
const HEADER_SIZE: u32 = size_of::<RAWINPUTHEADER>() as u32;

/// The keyboard, generic desktop usage page 1, usage 6, with `flags` for
/// `window`.
const fn keyboard(
    flags: windows::Win32::UI::Input::RAWINPUTDEVICE_FLAGS,
    window: HWND,
) -> RAWINPUTDEVICE {
    RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: flags,
        hwndTarget: window,
    }
}

/// The window's procedure: Windows' own, which also frees each
/// `WM_INPUT`'s data once the loop has read it. Nothing in it can panic.
///
/// # Safety
///
/// Called by the system with a window procedure's arguments.
unsafe extern "system" fn count_window(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the arguments the system gave.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests;
