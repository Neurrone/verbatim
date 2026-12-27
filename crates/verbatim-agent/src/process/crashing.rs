//! Crashing a process from outside, as a stray write on one of its threads
//! would: for the end-to-end tests of how Verbatim replaces a reader that
//! crashes while it runs (`books/dev/src/explanation/design/containment.md`,
//! "Faults raised for the tests").

use std::ffi::c_void;
use std::io;

use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, HANDLE};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    CreateRemoteThread, LPTHREAD_START_ROUTINE, OpenProcess, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::core::{PCSTR, s, w};

use super::{already_exited, close};
use crate::protocol::KillOutcome;

/// The access violation's code, which the crash raises.
const ACCESS_VIOLATION: usize = 0xC000_0005;

/// Raises an access violation in process `pid`, on a new thread of its
/// own: the thread starts at `ntdll`'s `RtlRaiseStatus`, given the code,
/// which raises it as a non-continuable exception, so the process's
/// unhandled-exception filter ends it as any native crash would. `ntdll`
/// is loaded at one address in every process of a boot, so this process's
/// address of the function is the target's. Answers without waiting for
/// the process's end.
///
/// # Errors
///
/// When the process exists but cannot be opened to start a thread in,
/// such as when its mandatory label refuses the access, naming the cause;
/// or when the thread cannot be started.
pub fn crash(pid: u32) -> io::Result<KillOutcome> {
    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_QUERY_LIMITED_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_READ
        | PROCESS_VM_WRITE;
    // SAFETY: `OpenProcess` fails safely on any pid; a handle it returns
    // is closed below.
    let Some(handle) = opened(pid, unsafe { OpenProcess(access, false, pid) })? else {
        return Ok(KillOutcome::AlreadyExited);
    };
    if already_exited(handle) {
        close(handle);
        return Ok(KillOutcome::AlreadyExited);
    }
    let started = raise_status().and_then(|start| {
        // SAFETY: `handle` is open with the access a remote thread needs;
        // `start` is `RtlRaiseStatus`, which takes one argument, the code,
        // passed as the thread's parameter.
        unsafe {
            CreateRemoteThread(
                handle,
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
    let outcome = match started {
        Ok(thread) => {
            // SAFETY: the thread's handle, which nothing else holds.
            let _ = unsafe { CloseHandle(thread) };
            Ok(KillOutcome::Terminated)
        }
        Err(_) if already_exited(handle) => Ok(KillOutcome::AlreadyExited),
        Err(error) => Err(error),
    };
    close(handle);
    outcome
}

/// Suspends every thread process `pid` has, by `ntdll`'s `NtSuspendProcess`,
/// so that it hears and answers nothing. A thread started in it later, as
/// [`crash`] starts one, runs. It stays so until it is ended or [`resume_all`]d.
///
/// # Errors
///
/// When the process exists but cannot be opened, or Windows refuses.
pub fn suspend(pid: u32) -> io::Result<KillOutcome> {
    all_threads(pid, s!("NtSuspendProcess"))
}

/// Resumes every thread process `pid` has, once for the one time it was
/// [`suspend`]ed, by `ntdll`'s `NtResumeProcess`.
///
/// # Errors
///
/// As [`suspend`].
pub fn resume_all(pid: u32) -> io::Result<KillOutcome> {
    all_threads(pid, s!("NtResumeProcess"))
}

/// Calls `ntdll`'s `function`, which suspends or resumes every thread of the
/// process whose handle it takes, on `pid`.
fn all_threads(pid: u32, function: PCSTR) -> io::Result<KillOutcome> {
    // SAFETY: `OpenProcess` fails safely on any pid; a handle it returns
    // is closed below.
    let handle = opened(pid, unsafe {
        OpenProcess(PROCESS_SUSPEND_RESUME, false, pid)
    })?;
    let Some(handle) = handle else {
        return Ok(KillOutcome::AlreadyExited);
    };
    let called = of_ntdll(function).and_then(|function| {
        // SAFETY: the function takes the handle alone, open with the access
        // it needs, and gives an `NTSTATUS`.
        let status = unsafe { function(handle) };
        windows::Win32::Foundation::NTSTATUS(status)
            .ok()
            .map_err(io::Error::other)
    });
    close(handle);
    called.map(|()| KillOutcome::Terminated)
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

/// What opening process `pid` answered: its handle, `None` when the pid
/// names no process (`ERROR_INVALID_PARAMETER`, the one code
/// `OpenProcess` gives a pid with no process), or an error naming any
/// other cause, such as access refused by the process's mandatory label,
/// which is not the process's end.
fn opened(pid: u32, result: windows::core::Result<HANDLE>) -> io::Result<Option<HANDLE>> {
    match result {
        Ok(handle) => Ok(Some(handle)),
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => Ok(None),
        Err(error) => Err(io::Error::other(format!(
            "process {pid} could not be opened to crash it: {error}"
        ))),
    }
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

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER};
    use windows::core::Error;

    use super::opened;

    #[test]
    fn only_a_pid_with_no_process_is_answered_as_gone() {
        let gone = opened(
            7,
            Err(Error::from_hresult(ERROR_INVALID_PARAMETER.to_hresult())),
        );
        assert!(matches!(gone, Ok(None)), "{gone:?}");
        let refused = opened(
            7,
            Err(Error::from_hresult(ERROR_ACCESS_DENIED.to_hresult())),
        )
        .expect_err("a refused open is an error, not the process's end");
        let message = refused.to_string();
        assert!(
            message.contains("process 7 could not be opened to crash it"),
            "{message}"
        );
    }
}
