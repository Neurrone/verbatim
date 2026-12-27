//! A process held still, so that a test decides what happens before its
//! next step; and the wait for a process's exit, whose failure says what the
//! process was doing.

use std::collections::BTreeMap;
use std::time::Duration;

use verbatim_process::guardian::job::ProcessHandle;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{
    GetProcessTimes, GetThreadDescription, OpenProcess, OpenThread,
    PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread, SuspendThread,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME, THREAD_SYNCHRONIZE,
    WaitForSingleObject,
};

use super::{bound, desktop};

/// Waits for the exit of `process`, `name` in a failure ([`exits_or`]).
#[track_caller]
pub fn exits(name: &str, process: &ProcessHandle) {
    exits_or(name, process, String::new);
}

/// Waits for the exit of `process`, `name` in a failure, which says how long the
/// wait had, since a test's waits share one time and the ones before may have
/// left it little, what the process was doing as it ran out, and `more`.
#[track_caller]
pub fn exits_or(name: &str, process: &ProcessHandle, more: impl FnOnce() -> String) {
    let within = bound();
    if process.wait_exit(within).expect("the wait") {
        return;
    }
    let pid = process.pid().expect("its id");
    let of = match desktop::deadline() {
        Some(_) => format!(
            "what was left of the {:?} that all waits of a test share",
            desktop::CHILD_WAITS
        ),
        None => "a wait's bound".to_owned(),
    };
    panic!(
        "{name} (process {pid}) did not exit within {within:.2?}, {of}; {}; its threads: {:?}{}",
        ending(pid),
        thread_names(pid),
        more()
    );
}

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

impl Held {
    /// Suspends process `pid`'s one thread named `name`, the rest running on.
    pub fn thread(pid: u32, name: &str) -> Self {
        let mut named = threads_of(pid);
        named.retain(|id| name_of(*id).is_some_and(|of| of == name));
        let [id] = named.as_slice() else {
            panic!("one thread named {name}: {named:?}");
        };
        let thread = suspend(*id).expect("it runs");
        Self(BTreeMap::from([(*id, thread)]))
    }
}

/// The base priority of process `pid`'s one thread named `name`, which
/// Windows' boosts of a thread leave alone.
pub fn base_priority(pid: u32, name: &str) -> i32 {
    let mut named = entries_of(pid);
    named.retain(|entry| name_of(entry.th32ThreadID).is_some_and(|of| of == name));
    let [entry] = named.as_slice() else {
        panic!("one thread named {name}, not {}", named.len());
    };
    entry.tpBasePri
}

/// The threads process `pid` has, by name, for a failed wait to say: a process
/// that is only being ended by Windows has one or none.
fn thread_names(pid: u32) -> Vec<String> {
    let threads = threads_of(pid).into_iter();
    threads.map(|id| name_of(id).unwrap_or_default()).collect()
}

/// Whether process `pid`'s own code has ended, for a failed wait to say. Windows
/// sets a process's exit time as its last thread begins to exit, and signals the
/// process once it has taken the rest of it down, in which none of its code runs.
fn ending(pid: u32) -> String {
    // SAFETY: opening a process by its id.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
    // A launch that lets no one open it is one a test waits for.
    let process = match process {
        Ok(process) => process,
        Err(error) => return format!("whether its own code still runs is unread ({error})"),
    };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: a handle opened to be asked this, and four local out-parameters.
    let read = unsafe { GetProcessTimes(process, created, exited, kernel, user) };
    // SAFETY: the same handle, closed once.
    let _ = unsafe { CloseHandle(process) };
    read.expect("its times");
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    // SAFETY: a clock read, with no precondition.
    let now = ticks(unsafe { GetSystemTimePreciseAsFileTime() });
    match ticks(times[1]) {
        0 => "its own code still runs".to_owned(),
        exited => format!(
            "its own code ended {:?} ago, and Windows has yet to finish ending it",
            Duration::from_nanos(now.saturating_sub(exited) * 100)
        ),
    }
}

/// Thread `id`'s name; `None` for one that has ended.
fn name_of(id: u32) -> Option<String> {
    // SAFETY: opening a thread by its id.
    let thread = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) }.ok()?;
    // SAFETY: a handle opened to be asked this.
    let name = unsafe { GetThreadDescription(thread) };
    // SAFETY: the same handle, closed once.
    let _ = unsafe { CloseHandle(thread) };
    let name = name.ok()?;
    // SAFETY: the text Windows gave, ended by a zero.
    let text = unsafe { name.to_string() };
    // SAFETY: Windows made it to be freed so, once.
    unsafe { LocalFree(Some(HLOCAL(name.0.cast()))) };
    text.ok()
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

/// How long a thread that Windows no longer suspends has to end.
const ENDING_MS: u32 = 5_000;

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
    // Windows refuses a thread that is ending, "Access is denied", some
    // milliseconds before its handle says it has ended.
    let error = std::io::Error::last_os_error();
    // SAFETY: a handle opened to wait on.
    let ended = unsafe { WaitForSingleObject(thread, ENDING_MS) } == WAIT_OBJECT_0;
    assert!(ended, "thread {id} is suspended: {error}");
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(thread) };
    None
}

/// The ids of process `pid`'s threads.
fn threads_of(pid: u32) -> Vec<u32> {
    let entries = entries_of(pid);
    entries.iter().map(|entry| entry.th32ThreadID).collect()
}

/// What Windows says of each of process `pid`'s threads.
fn entries_of(pid: u32) -> Vec<THREADENTRY32> {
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
            threads.push(entry);
        }
        // SAFETY: as for `Thread32First`.
        more = unsafe { Thread32Next(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: the snapshot's handle, closed once.
    unsafe { CloseHandle(snapshot) }.expect("the snapshot closes");
    threads
}
