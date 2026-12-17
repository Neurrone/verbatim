//! [`Request::ProcessDiagnostics`](crate::protocol::Request::ProcessDiagnostics):
//! what a launched process was doing when the window it was to open did
//! not appear in time, beside its threads' wait chains
//! ([`crate::wait_chain`]): the processor time it has spent, which tells a
//! process busy working from one blocked or idle; the modules it has
//! loaded, which tell, for a Windows Forms window, whether
//! `System.Windows.Forms` was loaded from its precompiled native image
//! (`.ni.dll`) or compiled as it loaded (`.dll`); and a minidump with its
//! threads' information, for a debugger.

use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_READ,
};
use windows::core::{BOOL, s, w};

use crate::process;
use crate::protocol::{ProcessDiagnostics, ProcessState};
use crate::wait_chain::answer_within;

/// The minidump's contents: the threads with their stacks, as every
/// minidump has, and each thread's state and times
/// (`MiniDumpWithThreadInfo`), the handles open (`MiniDumpWithHandleData`),
/// and the modules unloaded (`MiniDumpWithUnloadedModules`).
const DUMP_TYPE: u32 = 0x1000 | 0x4 | 0x20;

/// `MiniDumpWriteDump`'s signature, as `dbghelp.dll` exports it.
type MiniDumpWriteDump = unsafe extern "system" fn(
    HANDLE,
    u32,
    HANDLE,
    u32,
    *const c_void,
    *const c_void,
    *const c_void,
) -> BOOL;

/// Held while a minidump is written: `dbghelp.dll`'s functions are not
/// safe to call from two threads at once. A dump that finds it held does
/// not wait: the holder is a dump whose request ran out of time and may
/// stay blocked in a stalled process, so waiting would only run every
/// later request out of time too.
static DUMPING: Mutex<()> = Mutex::new(());

/// [`diagnostics`], read on a thread of its own and answered within
/// `timeout`, so the connection's thread is never held longer: writing a
/// minidump reads the process's memory, which a process being ended can
/// hold up.
///
/// # Errors
///
/// Returns the reason when the thread cannot be started or the reading
/// does not finish within `timeout`.
pub fn diagnostics_within(
    pid: u32,
    dump_path: String,
    timeout: Duration,
) -> Result<ProcessDiagnostics, String> {
    answer_within("the process's diagnostics", timeout, move || {
        diagnostics(pid, &dump_path)
    })
}

/// Process `pid`'s state, processor time and modules, with a minidump
/// written to `dump_path`; each part that cannot be read says why.
#[must_use]
pub fn diagnostics(pid: u32, dump_path: &str) -> ProcessDiagnostics {
    let started = Instant::now();
    let state = process::status(pid).unwrap_or(ProcessState::Exited { exit_code: None });
    let (user_ms, kernel_ms) = processor_time(pid).unzip();
    let (modules, modules_error) = match modules(pid) {
        Ok(modules) => (modules, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    let dump_error = write_dump(pid, dump_path).err();
    ProcessDiagnostics {
        state,
        user_ms,
        kernel_ms,
        modules,
        modules_error,
        dump_error,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    }
}

/// The processor time `pid` has spent in user and in kernel mode, in
/// milliseconds; `None` when it cannot be opened or read.
fn processor_time(pid: u32) -> Option<(u64, u64)> {
    // SAFETY: opens the process for querying; closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: `handle` is open with query access; the out-parameters are
    // locals.
    let read = unsafe {
        GetProcessTimes(
            handle,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(handle) };
    read.ok()?;
    // Filetime ticks are 100 nanoseconds.
    let milliseconds = |time: FILETIME| {
        ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) / 10_000
    };
    Some((milliseconds(user), milliseconds(kernel)))
}

/// The full path of each module `pid` has loaded, in load order.
///
/// # Errors
///
/// Returns why they cannot be read: the process has exited, cannot be
/// opened, or was loading a module as the list was taken.
fn modules(pid: u32) -> Result<Vec<String>, String> {
    // SAFETY: snapshots the process's modules; the handle is closed below.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) }
            .map_err(|error| format!("the modules could not be listed: {error}"))?;
    let mut entry = MODULEENTRY32W {
        dwSize: u32::try_from(size_of::<MODULEENTRY32W>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let mut modules = Vec::new();
    // SAFETY: `snapshot` is open and `entry` has its size set.
    let mut has_entry = unsafe { Module32FirstW(snapshot, &raw mut entry) }.is_ok();
    while has_entry {
        let length = entry
            .szExePath
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(entry.szExePath.len());
        modules.push(String::from_utf16_lossy(&entry.szExePath[..length]));
        // SAFETY: as above.
        has_entry = unsafe { Module32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: the snapshot opened above, closed once.
    let _ = unsafe { CloseHandle(snapshot) };
    Ok(modules)
}

/// Writes a minidump of `pid` to `path` ([`DUMP_TYPE`]).
///
/// # Errors
///
/// Returns why it could not be written.
fn write_dump(pid: u32, path: &str) -> Result<(), String> {
    let write = dump_writer()?;
    let _dumping = match DUMPING.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return Err(
                "the minidump was not started: another minidump, whose request ran out of time, is still being written".to_owned(),
            );
        }
    };
    let file = std::fs::File::create(path)
        .map_err(|error| format!("the minidump's file {path} could not be made: {error}"))?;
    // SAFETY: opens the process for reading its memory; closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }
        .map_err(|error| format!("the process could not be opened: {error}"))?;
    let written = {
        // SAFETY: `process` is open with the access the call needs, the
        // file's handle is open for writing for the call, and the three
        // optional parameters are null.
        unsafe {
            write(
                process,
                pid,
                HANDLE(file.as_raw_handle()),
                DUMP_TYPE,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            )
        }
    };
    let error = std::io::Error::last_os_error();
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(process) };
    if written.as_bool() {
        Ok(())
    } else {
        Err(format!("the minidump could not be written: {error}"))
    }
}

/// `MiniDumpWriteDump`, from `dbghelp.dll` in the system folder, loaded
/// once and kept loaded for the process's life.
///
/// # Errors
///
/// Returns why it could not be found.
fn dump_writer() -> Result<MiniDumpWriteDump, String> {
    // SAFETY: loads a system library from the system folder; it stays
    // loaded for the process's life, as the function pointer needs.
    let dbghelp = unsafe { LoadLibraryExW(w!("dbghelp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|error| format!("dbghelp.dll could not be loaded: {error}"))?;
    // SAFETY: looks up an export of the module just loaded.
    let found = unsafe { GetProcAddress(dbghelp, s!("MiniDumpWriteDump")) }
        .ok_or_else(|| "dbghelp.dll has no MiniDumpWriteDump".to_owned())?;
    // SAFETY: the export has exactly the signature `MiniDumpWriteDump`
    // names, as its documentation gives it.
    Ok(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, MiniDumpWriteDump>(found)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;

    use verbatim_test_temp::TempFolder;

    use super::*;

    /// Held by each test that writes a dump, since a dump is refused while
    /// another is written.
    static ONE_DUMP: Mutex<()> = Mutex::new(());

    /// While another dump holds the lock, as one whose request ran out of
    /// time does, a dump is refused at once, naming why, and writes no
    /// file.
    #[test]
    fn a_dump_is_refused_at_once_while_another_is_written() {
        let _one = ONE_DUMP.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = TempFolder::new("agent-held");
        let path = dir.join("held.dmp");
        let held = DUMPING.lock().unwrap_or_else(PoisonError::into_inner);
        let written = write_dump(
            std::process::id(),
            path.to_str().expect("a UTF-8 temporary path"),
        );
        drop(held);
        let made = path.exists();
        drop(dir);
        assert_eq!(
            written,
            Err("the minidump was not started: another minidump, whose request ran out of time, is still being written".to_owned())
        );
        assert!(!made, "no file made");
    }

    /// A launched process, once it runs: it has spent processor time, has
    /// its own executable as its first module, and its minidump is
    /// written, beginning with the minidump signature. Never the test's own
    /// process: `MiniDumpWriteDump` suspends the threads of the process it
    /// writes, so writing its caller's deadlocked when another test's
    /// thread was suspended holding the heap's lock, which the writer then
    /// waited on (Microsoft's documentation of the function asks for a
    /// separate process).
    #[test]
    fn a_running_process_is_read_and_dumped() {
        let _one = ONE_DUMP.lock().unwrap_or_else(PoisonError::into_inner);
        let _launching = process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let ready = format!("Local\\verbatim-agent-test-read-{}", std::process::id());
        crate::events::create(&ready).expect("creates the event");
        let (pid, _) = process::launch(
            "powershell",
            &[
                "-NoProfile".to_owned(),
                "-Command".to_owned(),
                format!(
                    "[void][Threading.EventWaitHandle]::OpenExisting('{ready}').Set(); Wait-Event"
                ),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns PowerShell");
        let began = crate::events::wait(&ready, pid, Duration::from_secs(30)).expect("waits");
        let dir = TempFolder::new("agent-dump");
        let path = dir.join("running.dmp");
        let read = diagnostics(pid, path.to_str().expect("a UTF-8 temporary path"));
        process::kill(pid, crate::protocol::KillReach::Job).expect("ends PowerShell");
        let dump = std::fs::read(&path).expect("reads the minidump");
        drop(dir);
        let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"))
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        assert_eq!(began, crate::protocol::EventOutcome::Signalled);
        assert_eq!(read.state, ProcessState::Running);
        assert!(read.user_ms.is_some(), "user time read");
        assert!(read.kernel_ms.is_some(), "kernel time read");
        assert_eq!(
            read.modules
                .first()
                .map(|module| module.to_ascii_lowercase()),
            Some(exe.to_string_lossy().to_ascii_lowercase()),
            "the executable is the first module"
        );
        assert_eq!(read.modules_error, None);
        assert_eq!(read.dump_error, None);
        assert_eq!(&dump[..4], b"MDMP", "a minidump");
    }

    /// A little-endian `u32` of `dump` at `offset`.
    fn u32_at(dump: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(dump[offset..offset + 4].try_into().expect("four bytes"))
    }

    /// A launched process blocked in a call, here PowerShell reading a
    /// standard input nothing writes to, once it has set an event to say it
    /// runs, is dumped as a debugger needs to
    /// name that call: the minidump lists its threads
    /// (`ThreadListStream`), each with its registers and the bytes of its
    /// stack, and its modules (`ModuleListStream`), by which a debugger
    /// finds their symbols; and it holds no stream of the process's whole
    /// memory (`Memory64ListStream`), so it stays small. A thread that ends
    /// after the dump lists it and before the dump reads it, as PowerShell's
    /// runtime ends some of its own, has no stack left to read, and the dump
    /// says it has exited (`MINIDUMP_THREAD_INFO_EXITED_THREAD` in
    /// `ThreadInfoListStream`).
    #[test]
    fn a_blocked_process_s_dump_holds_each_thread_s_stack_and_not_its_memory() {
        const THREAD_LIST: u32 = 3;
        const MODULE_LIST: u32 = 4;
        const MEMORY_64_LIST: u32 = 9;
        const THREAD_INFO_LIST: u32 = 17;
        const EXITED_THREAD: u32 = 4;
        let _one = ONE_DUMP.lock().unwrap_or_else(PoisonError::into_inner);
        let _launching = process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let ready = format!("Local\\verbatim-agent-test-dump-{}", std::process::id());
        crate::events::create(&ready).expect("creates the event");
        let (pid, _) = process::launch(
            "powershell",
            &[
                "-NoProfile".to_owned(),
                "-Command".to_owned(),
                format!(
                    "[void][Threading.EventWaitHandle]::OpenExisting('{ready}').Set(); [Console]::In.ReadLine()"
                ),
            ],
            None,
            &[],
            None,
            None,
            (false, false, true),
        )
        .expect("spawns PowerShell");
        let began = crate::events::wait(&ready, pid, Duration::from_secs(30)).expect("waits");
        let dir = TempFolder::new("agent-blocked-dump");
        let path = dir.join("blocked.dmp");
        let written = write_dump(pid, path.to_str().expect("a UTF-8 temporary path"));
        let state = process::status(pid).expect("reads the state");
        process::kill(pid, crate::protocol::KillReach::Job).expect("ends PowerShell");
        let dump = std::fs::read(&path).expect("reads the minidump");
        drop(dir);
        assert_eq!(began, crate::protocol::EventOutcome::Signalled);
        assert_eq!(written, Ok(()));
        assert_eq!(state, ProcessState::Running, "it still waited when dumped");

        // The header: signature, version, stream count, directory offset;
        // then each directory entry: stream type, size, offset.
        let directory = u32_at(&dump, 12) as usize;
        let streams: Vec<(u32, usize)> = (0..u32_at(&dump, 8) as usize)
            .map(|index| directory + index * 12)
            .map(|entry| (u32_at(&dump, entry), u32_at(&dump, entry + 8) as usize))
            .collect();
        let stream = |kind: u32| streams.iter().find(|(found, _)| *found == kind);
        assert!(stream(MODULE_LIST).is_some(), "the modules are listed");
        assert_eq!(stream(MEMORY_64_LIST), None, "no stream of all memory");
        let &(_, threads) = stream(THREAD_LIST).expect("the threads are listed");
        // The thread information's header: its size, an entry's size and
        // the count; an entry begins with the thread's id and its flags.
        let &(_, info) = stream(THREAD_INFO_LIST).expect("the threads' information");
        let exited: Vec<u32> = (0..u32_at(&dump, info + 8) as usize)
            .map(|index| {
                info + u32_at(&dump, info) as usize + index * u32_at(&dump, info + 4) as usize
            })
            .filter(|&entry| u32_at(&dump, entry + 4) & EXITED_THREAD != 0)
            .map(|entry| u32_at(&dump, entry))
            .collect();
        // A thread's entry is 48 bytes: its id, its stack's size at byte 32
        // and its registers' at byte 40.
        let running: Vec<(u32, u32, u32)> = (0..u32_at(&dump, threads) as usize)
            .map(|index| threads + 4 + index * 48)
            .map(|entry| {
                (
                    u32_at(&dump, entry),
                    u32_at(&dump, entry + 32),
                    u32_at(&dump, entry + 40),
                )
            })
            .filter(|(thread, _, _)| !exited.contains(thread))
            .collect();
        assert!(!running.is_empty(), "at least the blocked thread");
        let without: Vec<_> = running
            .iter()
            .filter(|(_, stack, registers)| *stack == 0 || *registers == 0)
            .collect();
        assert!(
            without.is_empty(),
            "running threads with no stack or registers, as id, stack's size and registers' size: {without:?}"
        );
    }
}
