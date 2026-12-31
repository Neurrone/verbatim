//! Whether the shell took the tray icon, and, when it refused it, the
//! state of the shell and of the session the refusal is logged with.
//!
//! `Shell_NotifyIconW` answers only TRUE or FALSE; the native layer reads
//! the thread's last error straight after wxWidgets' `SetIcon` makes the
//! call, with wxWidgets' logging off so that nothing changes it first. The
//! shell's state is read here, on the GUI thread, whose desktop is the one
//! the icon was offered on.

use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::Told;
use windows::Win32::Foundation::{HANDLE, WIN32_ERROR};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetProcessWindowStation,
    GetThreadDesktop, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetShellWindow, RegisterWindowMessageW,
};
use windows::core::w;

/// What the shell answered when the tray icon was offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayAdd {
    /// The shell took the icon.
    Added,
    /// The shell refused it, leaving this error on the thread.
    Refused(WIN32_ERROR),
}

impl TrayAdd {
    /// The native layer's report: whether the icon was added, and the
    /// thread's last error straight after the call, which means something
    /// only when it was not.
    pub(crate) fn from_native(added: bool, last_error: u32) -> Self {
        if added {
            Self::Added
        } else {
            Self::Refused(WIN32_ERROR(last_error))
        }
    }
}

/// The shell's and the session's state.
#[derive(Debug)]
pub(crate) struct ShellState {
    /// Whether the taskbar's window exists.
    taskbar: windows::core::Result<()>,
    /// Whether the shell's desktop window does.
    shell: bool,
    /// The `TaskbarCreated` message the shell broadcasts when its taskbar is made.
    taskbar_created: u32,
    /// The process's session.
    session: windows::core::Result<u32>,
    /// Its window station.
    station: windows::core::Result<String>,
    /// The GUI thread's desktop.
    desktop: windows::core::Result<String>,
    /// The desktop taking input.
    input: windows::core::Result<String>,
}

impl Told for ShellState {
    fn told(&self) -> serde_json::Value {
        format!("{self:?}").told()
    }
}

/// Reads the shell's and the session's state, on the GUI thread.
pub(crate) fn state_now() -> ShellState {
    // SAFETY: a constant class name and no title; the window is not kept.
    let taskbar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.map(|_| ());
    // SAFETY: no arguments.
    let shell = !unsafe { GetShellWindow() }.is_invalid();
    // SAFETY: a constant name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    ShellState {
        taskbar,
        shell,
        taskbar_created,
        session: session(),
        station: station(),
        desktop: desktop(),
        input: input_desktop(),
    }
}

/// Logs an icon refused for `error` with `state`.
pub(crate) fn log_refusal(error: WIN32_ERROR, state: &ShellState) {
    log::warning!(
        Category::Gui,
        error = error.0,
        message = %windows::core::Error::from(error.to_hresult()).message(),
        taskbar = ?state.taskbar,
        shell = state.shell,
        taskbar_created = state.taskbar_created,
        session = ?state.session,
        station = ?state.station,
        desktop = ?state.desktop,
        input = ?state.input,
        "the shell refused the tray icon; the menu still opens by its gesture"
    );
}

/// The process's Remote Desktop Services session.
fn session() -> windows::core::Result<u32> {
    let mut session = 0;
    // SAFETY: the current process's id and a local out-value.
    unsafe { ProcessIdToSessionId(std::process::id(), &raw mut session) }?;
    Ok(session)
}

/// The name of the process's window station.
fn station() -> windows::core::Result<String> {
    // SAFETY: no arguments; the handle is the process's and is not closed.
    let station = unsafe { GetProcessWindowStation() }?;
    name_of(HANDLE(station.0))
}

/// The name of the GUI thread's desktop.
fn desktop() -> windows::core::Result<String> {
    // SAFETY: no arguments.
    let thread = unsafe { GetCurrentThreadId() };
    // SAFETY: the current thread's id; the handle is the thread's and is
    // not closed.
    let desktop = unsafe { GetThreadDesktop(thread) }?;
    name_of(HANDLE(desktop.0))
}

/// The name of the desktop taking input, which is Winlogon's while the
/// sign-in screen shows.
fn input_desktop() -> windows::core::Result<String> {
    // SAFETY: plain flags; the handle is closed below.
    let desktop =
        unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) }?;
    let name = name_of(HANDLE(desktop.0));
    // SAFETY: the handle opened above, closed once.
    unsafe { CloseDesktop(desktop) }?;
    name
}

/// The name of the window station or desktop `object`, a handle open for
/// the call.
fn name_of(object: HANDLE) -> windows::core::Result<String> {
    /// The buffer's length in UTF-16 units, and in bytes, which the call is
    /// given.
    const UNITS: usize = 256;
    const BYTES: u32 = 512;
    const _: () = assert!(size_of::<[u16; UNITS]>() == 512);
    let mut name = [0u16; UNITS];
    // SAFETY: the buffer is the length given, in bytes, and outlives the
    // call; a bad handle is the call's error.
    unsafe {
        GetUserObjectInformationW(
            object,
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            BYTES,
            None,
        )
    }?;
    // The name ends at its NUL when it fits; one that fills the buffer is
    // cut there.
    let name = name.split(|&unit| unit == 0).next().unwrap_or(&[]);
    Ok(String::from_utf16_lossy(name))
}
