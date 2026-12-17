//! A process held still, so that a test decides what happens before its
//! next step.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
};

/// A process whose threads are suspended until this is dropped.
pub struct Held {
    threads: Vec<HANDLE>,
}

impl Held {
    /// Suspends every thread process `pid` has. One that ends meanwhile is
    /// passed over; the process's first thread, which ends it, is always
    /// among them.
    pub fn hold(pid: u32) -> Self {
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
                // SAFETY: opening a thread by its id; `drop` closes it.
                let opened =
                    unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) };
                if let Ok(thread) = opened {
                    // SAFETY: a handle opened with suspend access.
                    let before = unsafe { SuspendThread(thread) };
                    threads.push(thread);
                    assert!(
                        before != u32::MAX || threads.len() > 1,
                        "the process's first thread is suspended"
                    );
                }
            }
            // SAFETY: as for `Thread32First`.
            more = unsafe { Thread32Next(snapshot, &raw mut entry) }.is_ok();
        }
        // SAFETY: the snapshot's handle, closed once.
        unsafe { CloseHandle(snapshot) }.expect("the snapshot closes");
        assert!(!threads.is_empty(), "the process has threads");
        Self { threads }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for &thread in &self.threads {
            // SAFETY: a handle `hold` opened with resume access.
            unsafe { ResumeThread(thread) };
            // SAFETY: the same handle, closed once here.
            let _ = unsafe { CloseHandle(thread) };
        }
    }
}
