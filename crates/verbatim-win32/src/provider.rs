//! The process that serves a window's UI Automation, read with local calls only: its
//! owner by `GetWindowThreadProcessId`, except a console window, whose owner
//! by that call is the console's client and whose provider is its console
//! host. Also the window UI Automation's raw view goes up to from a window
//! ([`raw_view_parent_window`]).
//!
//! [`serving`], [`served_by`] and [`is_served_by`] are for the tools: the event recorder, and
//! what looks for a program's windows. The readers and Core's shell decide
//! the process by the reader rules' own rule over recorded reads (`serving`
//! in `crates/deterministic/verbatim-reader-rules/src/answers/windows.rs`), so a
//! change to what the product does is made there.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GA_PARENT, GA_ROOT, GW_OWNER, GetAncestor, GetDesktopWindow, GetWindow,
    IsWindowVisible,
};
use windows::core::BOOL;

use crate::window::handle_value;
use crate::window_facts::{Serving, SystemReads, WindowReads};
use verbatim_model::Pid;

/// The process that serves UIA for the window `hwnd`, read through `reads`
/// (`SystemReads` for the running system) and decided by
/// [`Owner::serving`](crate::window_facts::Owner::serving), so a console
/// window is its console host's, never its client's. Local calls only: the
/// window's class and owner, and for a console window its client's
/// `OpenProcess` and `NtQueryInformationProcess`.
#[must_use]
pub fn serving(reads: &impl WindowReads, hwnd: isize) -> Serving {
    reads.owner(hwnd).map_or(Serving::NoWindow, |owner| {
        owner.serving(&reads.class(hwnd), reads)
    })
}

/// Whether the process `pid` serves UIA for the window `hwnd`: the answer of
/// [`is_served_by`] to its [`serving`] process read now.
#[must_use]
pub fn served_by(hwnd: isize, pid: u32) -> bool {
    is_served_by(serving(&SystemReads, hwnd), hwnd, pid)
}

/// Whether the process `pid` serves UIA for the window `hwnd`, whose
/// [`serving`] process was read as `served`: whether it is that process, or, for a console window whose host
/// cannot be read, whether the window is one of `pid`'s threads' own, which
/// `EnumThreadWindows` answers by the thread that created the window where
/// `GetWindowThreadProcessId` names the client's. So a console host
/// recognizes its own console window whatever its client, and no other
/// process does. Local calls only; that fallback costs a snapshot of the
/// system's threads.
#[must_use]
pub fn is_served_by(served: Serving, hwnd: isize, pid: u32) -> bool {
    match served {
        Serving::Process(process) => process.get() == pid,
        Serving::UnreadConsole => threads_own_window(pid, hwnd),
        Serving::NoWindow => false,
    }
}

/// Whether the top-level window `hwnd` belongs to one of `pid`'s threads by
/// `EnumThreadWindows`, which goes by the thread that created the window: a
/// console window's console host's. Local calls: a snapshot of the system's
/// threads, and an enumeration of each of `pid`'s.
fn threads_own_window(pid: u32, hwnd: isize) -> bool {
    struct Search {
        window: isize,
        found: bool,
    }
    unsafe extern "system" fn visit(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the search passed below, alive for the call.
        let search = unsafe {
            &mut *std::ptr::with_exposed_provenance_mut::<Search>(search.0.cast_unsigned())
        };
        search.found = handle_value(window) == search.window;
        BOOL::from(!search.found)
    }
    // SAFETY: a thread snapshot has no preconditions; the handle is closed
    // below.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return false;
    };
    let mut entry = THREADENTRY32 {
        dwSize: u32::try_from(size_of::<THREADENTRY32>()).unwrap_or(0),
        ..Default::default()
    };
    let mut search = Search {
        window: hwnd,
        found: false,
    };
    // SAFETY: the snapshot just taken; `entry` has its `dwSize` set.
    let mut has_entry = unsafe { Thread32First(snapshot, &raw mut entry) }.is_ok();
    while has_entry && !search.found {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: `visit` reads only the search, which outlives the
            // synchronous enumeration; it answers an error for a thread
            // with no windows, or when `visit` stopped it.
            let _ = unsafe {
                EnumThreadWindows(
                    entry.th32ThreadID,
                    Some(visit),
                    LPARAM((&raw mut search).expose_provenance().cast_signed()),
                )
            };
        }
        // SAFETY: as above; the call overwrites `entry` with the next thread.
        has_entry = unsafe { Thread32Next(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: the snapshot handle, closed once.
    let _ = unsafe { CloseHandle(snapshot) };
    search.found
}

/// The window UIA's raw view goes up to from `hwnd`'s element, whatever
/// process serves it: its parent (`GetAncestor` with `GA_PARENT`), as the
/// Settings page's content window is a child of `ApplicationFrameHost`'s
/// frame, or, for a top-level window, its owner (`GetWindow` with
/// `GW_OWNER`) while the owner is visible, as a dialog is owned by the
/// window that opened it. `None` for a top-level window with no visible
/// owner and for a window that no longer exists. Local calls only.
#[must_use]
pub fn raw_view_parent_window(hwnd: isize) -> Option<isize> {
    let window = crate::window::hwnd(hwnd);
    // SAFETY: GetAncestor tolerates any handle, answering null for an
    // invalid one.
    let parent = unsafe { GetAncestor(window, GA_PARENT) };
    if parent.0.is_null() {
        return None;
    }
    // SAFETY: GetDesktopWindow has no preconditions.
    let above = if parent == unsafe { GetDesktopWindow() } {
        // SAFETY: GetWindow tolerates any handle, answering an error for
        // a window with no owner.
        let owner = unsafe { GetWindow(window, GW_OWNER) }.ok()?;
        // SAFETY: IsWindowVisible tolerates any handle.
        if !unsafe { IsWindowVisible(owner) }.as_bool() {
            return None;
        }
        owner
    } else {
        parent
    };
    Some(handle_value(above))
}

/// Whether `hwnd` is a top-level window, its own root window (`GetAncestor`
/// with `GA_ROOT`); `false` for a child window and for a window that no
/// longer exists. A local call.
#[must_use]
pub fn is_top_level_window(hwnd: isize) -> bool {
    let window = crate::window::hwnd(hwnd);
    // SAFETY: GetAncestor tolerates any handle, answering null for an
    // invalid one.
    hwnd != 0 && unsafe { GetAncestor(window, GA_ROOT) } == window
}

#[link(name = "ntdll")]
unsafe extern "system" {
    /// `ntdll`'s `NtQueryInformationProcess`, for the one information
    /// class the `windows` crate's features here do not reach.
    fn NtQueryInformationProcess(
        process: HANDLE,
        class: u32,
        information: *mut std::ffi::c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
}

/// `ProcessConsoleHostProcess`: the console host of a console's client.
const PROCESS_CONSOLE_HOST_PROCESS: u32 = 49;

/// The console host of the console client `client`, the process that
/// serves its console window, or `None` when the client cannot be opened or
/// has no console: `NtQueryInformationProcess`'s `ProcessConsoleHostProcess`,
/// whose answer carries flags in its two low bits. A local call: it sends
/// the console nothing. Read only by [`serving`]'s rule.
#[must_use]
pub fn console_host_of(client: Pid) -> Option<Pid> {
    // SAFETY: OpenProcess with a query-only right fails safely; the handle
    // is closed below.
    let handle =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, client.get()) }.ok()?;
    let mut host = 0usize;
    // SAFETY: `host` is a pointer-sized local, the class's answer; the
    // handle is open with query access.
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            PROCESS_CONSOLE_HOST_PROCESS,
            (&raw mut host).cast(),
            u32::try_from(size_of::<usize>()).unwrap_or(0),
            std::ptr::null_mut(),
        )
    };
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(handle) };
    let host = u32::try_from(host & !3).ok()?;
    Pid::known(host).filter(|_| status >= 0)
}

#[cfg(test)]
mod tests {
    use verbatim_test_console::Console;

    use super::*;
    use crate::window::{desktop_window, top_level_windows, window_class_name, window_owner};
    use crate::window_facts::CONSOLE_WINDOW_CLASS;

    /// Every answer to whose a console window is names its console host, though
    /// Windows names the console's client as its owner.
    #[test]
    fn a_console_window_is_its_console_hosts_not_its_owners() {
        Console::with(|console| {
            let client = window_owner(console.window).expect("its owner").process();
            assert_ne!(client.get(), console.host, "the client owns its window");
            assert_eq!(console_host_of(client).map(Pid::get), Some(console.host));
            assert!(
                matches!(serving(&SystemReads, console.window), Serving::Process(pid) if pid.get() == console.host)
            );
            // Only its console windows: a process's other top-level windows, such as
            // a thread's IME window, are not at issue.
            let consoles = |pid| {
                let mut windows = top_level_windows(pid);
                windows.retain(|&window| window_class_name(window) == CONSOLE_WINDOW_CLASS);
                windows
            };
            for (pid, its) in [(console.host, true), (client.get(), false)] {
                assert_eq!(served_by(console.window, pid), its, "served by {pid}");
                assert_eq!(
                    threads_own_window(pid, console.window),
                    its,
                    "{pid}'s threads"
                );
                let listed: &[isize] = if its { &[console.window] } else { &[] };
                assert_eq!(consoles(pid), listed, "the windows of {pid}");
            }
            // One of another class is its owner's.
            let other = desktop_window().expect("the desktop's own window");
            let owner = window_owner(other).expect("its owner").process();
            assert!(served_by(other, owner.get()));
        });
    }
}
