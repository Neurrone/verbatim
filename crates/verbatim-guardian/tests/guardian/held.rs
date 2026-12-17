//! A process held still, so that a test decides what happens before its
//! next step.

use std::collections::BTreeMap;

use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME, THREAD_SYNCHRONIZE,
    WaitForSingleObject,
};

/// A process whose threads are suspended until this is dropped, each by its
/// id.
pub struct Held(BTreeMap<u32, HANDLE>);

impl Held {
    /// Suspends every thread process `pid` has, one started meanwhile
    /// included: it looks again until it finds none running.
    pub fn hold(pid: u32) -> Self {
        let mut held = Self(BTreeMap::new());
        loop {
            let mut running = threads_of(pid);
            running.retain(|id| !held.0.contains_key(id));
            if running.is_empty() {
                assert!(!held.0.is_empty(), "the process has threads");
                return held;
            }
            for id in running {
                if let Some(thread) = suspend(id) {
                    held.0.insert(id, thread);
                }
            }
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for &thread in self.0.values() {
            // SAFETY: a handle `suspend` opened with resume access.
            unsafe { ResumeThread(thread) };
            // SAFETY: the same handle, closed once here.
            let _ = unsafe { CloseHandle(thread) };
        }
    }
}

/// Suspends thread `id`, giving its handle; `None` for one that has ended.
fn suspend(id: u32) -> Option<HANDLE> {
    let access = THREAD_SUSPEND_RESUME | THREAD_SYNCHRONIZE;
    // SAFETY: opening a thread by its id.
    let thread = match unsafe { OpenThread(access, false, id) } {
        Ok(thread) => thread,
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return None,
        Err(error) => panic!("thread {id} opens: {error}"),
    };
    // SAFETY: a handle opened with suspend access.
    if unsafe { SuspendThread(thread) } != u32::MAX {
        return Some(thread);
    }
    let error = std::io::Error::last_os_error();
    // SAFETY: a handle opened to wait on.
    let ended = unsafe { WaitForSingleObject(thread, 0) } == WAIT_OBJECT_0;
    assert!(ended, "thread {id} is suspended: {error}");
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(thread) };
    None
}

/// The ids of process `pid`'s threads.
fn threads_of(pid: u32) -> Vec<u32> {
    // SAFETY: a snapshot of the system's threads, closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }
        .expect("a snapshot of the threads");
    let mut entry = THREADENTRY32 {
        dwSize: u32::try_from(size_of::<THREADENTRY32>()).expect("a small struct"),
        ..THREADENTRY32::default()
    };
    let mut threads = Vec::new();
    // SAFETY: the snapshot just taken, and an entry whose size is set.
    let mut more = unsafe { Thread32First(snapshot, &raw mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == pid {
            threads.push(entry.th32ThreadID);
        }
        // SAFETY: as for `Thread32First`.
        more = unsafe { Thread32Next(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: the snapshot's handle, closed once.
    unsafe { CloseHandle(snapshot) }.expect("the snapshot closes");
    threads
}
