//! Crashing a process from outside, as a stray write on one of its threads
//! would: for the end-to-end tests of how Verbatim replaces a reader that
//! crashes while it runs (`docs/design/containment.md`, section 1.2).

use std::ffi::c_void;
use std::io;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    CreateRemoteThread, LPTHREAD_START_ROUTINE, PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::core::{s, w};

use super::{already_exited, close, open_process};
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
/// When the process cannot be opened to start a thread in, or the thread
/// cannot be started.
pub fn crash(pid: u32) -> io::Result<KillOutcome> {
    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_QUERY_LIMITED_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_READ
        | PROCESS_VM_WRITE;
    let Some(handle) = open_process(pid, access) else {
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
