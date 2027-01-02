//! Crashing a process from outside, as a stray write on one of its threads
//! would: for the end-to-end tests of how Verbatim replaces a reader that
//! crashes while it runs (`books/dev/src/explanation/design/containment.md`,
//! "Faults raised for the tests").

use std::ffi::c_void;
use std::io;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    CreateRemoteThread, LPTHREAD_START_ROUTINE, PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION,
    PROCESS_SUSPEND_RESUME, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::core::{PCSTR, s, w};

use super::launched::{LaunchedProcess, find_to};
use crate::protocol::KillOutcome;

/// The access violation's code, which the crash raises.
const ACCESS_VIOLATION: usize = 0xC000_0005;

/// Raises an access violation in process `pid`, one the run started, on a new thread of its
/// own: the thread starts at `ntdll`'s `RtlRaiseStatus`, given the code,
/// which raises it as a non-continuable exception, so the process's
/// unhandled-exception filter ends it as any native crash would. `ntdll`
/// is loaded at one address in every process of a boot, so this process's
/// address of the function is the target's. Answers without waiting for
/// the process's end.
///
/// # Errors
///
/// When the process is in no launched job; when it exists but cannot be
/// opened to start a thread in, such as when its mandatory label refuses the access, naming the cause;
/// or when the thread cannot be started.
pub fn crash(pid: u32) -> io::Result<KillOutcome> {
    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_READ
        | PROCESS_VM_WRITE;
    let Some(process) = find_to("crashed", pid, access)? else {
        return Ok(KillOutcome::AlreadyExited);
    };
    let started = raise_status().and_then(|start| {
        // SAFETY: the handle is open with the access a remote thread needs;
        // `start` is `RtlRaiseStatus`, which takes one argument, the code,
        // passed as the thread's parameter.
        unsafe {
            CreateRemoteThread(
                process.handle(),
                None,
                0,
                start,
                Some(ACCESS_VIOLATION as *const c_void),
                0,
                None,
            )
        }
        .map_err(io::Error::other)
    });
    match started {
        Ok(thread) => {
            // SAFETY: the thread's handle, which nothing else holds.
            let _ = unsafe { CloseHandle(thread) };
            Ok(KillOutcome::Terminated)
        }
        Err(_) if process.has_exited() => Ok(KillOutcome::AlreadyExited),
        Err(error) => Err(error),
    }
}

/// A process the run started, every thread of it held still by [`suspend`],
/// until [`Self::resume`], which its holder owes it.
#[derive(Debug)]
#[must_use = "the process stays still until it is resumed"]
pub(crate) struct Suspended(LaunchedProcess);

/// Suspends every thread process `pid`, one the run started, has, by `ntdll`'s
/// `NtSuspendProcess`, so that it hears and answers nothing. A thread started
/// in it later, as [`crash`] starts one, runs. `None` when it has exited.
///
/// # Errors
///
/// When the process is in no launched job or cannot be opened, or Windows
/// refuses.
pub(crate) fn suspend(pid: u32) -> io::Result<Option<Suspended>> {
    let Some(process) = find_to("suspended", pid, PROCESS_SUSPEND_RESUME)? else {
        return Ok(None);
    };
    all_threads(&process, s!("NtSuspendProcess"))?;
    Ok(Some(Suspended(process)))
}

impl Suspended {
    /// The process's id.
    pub(crate) fn pid(&self) -> u32 {
        self.0.pid()
    }

    /// Resumes every thread, once for the one time it was suspended, by
    /// `ntdll`'s `NtResumeProcess`, through the handle it was suspended by.
    ///
    /// # Errors
    ///
    /// When Windows refuses.
    pub(crate) fn resume(self) -> io::Result<KillOutcome> {
        if self.0.has_exited() {
            return Ok(KillOutcome::AlreadyExited);
        }
        all_threads(&self.0, s!("NtResumeProcess")).map(|()| KillOutcome::Terminated)
    }
}

/// Calls `ntdll`'s `function`, which suspends or resumes every thread of the
/// process whose handle it takes, on `process`.
fn all_threads(process: &LaunchedProcess, function: PCSTR) -> io::Result<()> {
    let function = of_ntdll(function)?;
    // SAFETY: the function takes the handle alone, open while `process` is
    // held, and gives an `NTSTATUS`; without the access it needs it fails.
    let status = unsafe { function(process.handle()) };
    windows::Win32::Foundation::NTSTATUS(status)
        .ok()
        .map_err(io::Error::other)
}

/// `NtSuspendProcess` or `NtResumeProcess`.
type OfProcess = unsafe extern "system" fn(HANDLE) -> i32;

/// `ntdll`'s `function`, one of the two [`OfProcess`] is.
fn of_ntdll(function: PCSTR) -> io::Result<OfProcess> {
    // SAFETY: `ntdll` is loaded in every process; the name is a valid
    // string.
    let ntdll = unsafe { GetModuleHandleW(w!("ntdll.dll")) }.map_err(io::Error::other)?;
    // SAFETY: a loaded module and a valid name.
    let found = unsafe { GetProcAddress(ntdll, function) }
        .ok_or_else(|| io::Error::other("ntdll exports no such function"))?;
    // SAFETY: the function's own signature.
    Ok(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, OfProcess>(found) })
}

/// `ntdll`'s `RtlRaiseStatus`, as a thread's start.
fn raise_status() -> io::Result<LPTHREAD_START_ROUTINE> {
    // SAFETY: `ntdll` is loaded in every process; the name is a valid
    // string.
    let ntdll = unsafe { GetModuleHandleW(w!("ntdll.dll")) }.map_err(io::Error::other)?;
    // SAFETY: a loaded module and a valid name.
    let function = unsafe { GetProcAddress(ntdll, s!("RtlRaiseStatus")) }
        .ok_or_else(|| io::Error::other("ntdll exports no RtlRaiseStatus"))?;
    // SAFETY: `RtlRaiseStatus(NTSTATUS)` takes one argument in the first
    // argument's register, as a thread's start does, and never returns.
    Ok(Some(unsafe {
        std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            unsafe extern "system" fn(*mut c_void) -> u32,
        >(function)
    }))
}
