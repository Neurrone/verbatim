//! The generation job, Core's start inside it, and the process handles the
//! guardian and a launch hold (`docs/design/guardian.md`, sections 3.3, 5
//! and 7).
//!
//! Every exit is learnt from a process handle, never from a job's
//! messages, whose delivery Windows does not guarantee; the job is read
//! only for the list of its processes.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ExitRead;

use windows::Win32::Foundation::{
    DUPLICATE_HANDLE_OPTIONS, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_MORE_DATA, FILETIME,
    HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::Diagnostics::Debug::CheckRemoteDebuggerPresent;
use windows::Win32::System::JobObjects::{
    IsProcessInJob, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
    QueryInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS,
    PROCESS_CREATION_FLAGS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject,
};
use windows::core::{BOOL, PWSTR};

use super::raw;
use crate::overlapped::win32_error;
use crate::{JobEnd, create_job, spawn_listed};

/// The system's time now, as a `FILETIME`'s 100-nanosecond count, the unit
/// of a process's creation time: what a launch records just before it
/// opens the instance pipe, to check that the holder it then names was
/// created before (`docs/design/guardian.md`, section 3.3).
#[must_use]
pub fn system_time() -> u64 {
    // SAFETY: no arguments; reads the system's clock.
    let now = unsafe { GetSystemTimePreciseAsFileTime() };
    filetime(now)
}

fn filetime(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// The rights a process is opened with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// To wait for its exit and read its creation time, image and exit
    /// code.
    Watch,
    /// To watch it and end it.
    WatchAndEnd,
}

impl Access {
    const fn rights(self) -> PROCESS_ACCESS_RIGHTS {
        match self {
            Self::Watch => {
                PROCESS_ACCESS_RIGHTS(PROCESS_SYNCHRONIZE.0 | PROCESS_QUERY_LIMITED_INFORMATION.0)
            }
            Self::WatchAndEnd => PROCESS_ACCESS_RIGHTS(
                PROCESS_SYNCHRONIZE.0 | PROCESS_QUERY_LIMITED_INFORMATION.0 | PROCESS_TERMINATE.0,
            ),
        }
    }
}

/// A process handle the guardian or a launch holds.
#[derive(Debug)]
pub struct ProcessHandle(OwnedHandle);

impl ProcessHandle {
    /// This process, opened to be watched by a process it starts, which
    /// inherits the handle (`docs/design/recording.md`, section 7.3).
    ///
    /// # Errors
    ///
    /// The duplication's error.
    pub fn own() -> io::Result<Self> {
        // SAFETY: this process's pseudo-handle; no precondition.
        let current = unsafe { GetCurrentProcess() };
        let mut copy = HANDLE::default();
        // SAFETY: duplicates this process's pseudo-handle for this process
        // with the watching rights alone; the copy is owned below.
        unsafe {
            DuplicateHandle(
                current,
                current,
                current,
                &raw mut copy,
                Access::Watch.rights().0,
                false,
                DUPLICATE_HANDLE_OPTIONS(0),
            )
        }
        .map_err(win32_error)?;
        // SAFETY: a valid handle just made, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(copy.0) }))
    }

    /// Takes a process handle this process inherited, as its value.
    ///
    /// # Safety
    ///
    /// `value` must be a process handle this process inherited and that
    /// nothing else owns, taken once.
    ///
    /// # Errors
    ///
    /// The value names no open handle.
    pub unsafe fn inherited(value: usize) -> io::Result<Self> {
        // SAFETY: the caller's promise.
        let owned = unsafe { take_inherited(value) }?;
        Ok(Self(owned))
    }

    /// Opens process `pid` with `access`.
    ///
    /// # Errors
    ///
    /// The open's error: a process gone, or one that refuses the rights.
    pub fn open(pid: u32, access: Access) -> io::Result<Self> {
        // SAFETY: opens a process by id; the handle is owned below.
        let handle = unsafe { OpenProcess(access.rights(), false, pid) }.map_err(win32_error)?;
        // SAFETY: a valid handle just returned, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle.0) }))
    }

    /// The process's creation time, as [`system_time`] counts.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn created(&self) -> io::Result<u64> {
        created_of(&self.0)
    }

    /// The full path of the process's executable.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn image(&self) -> io::Result<PathBuf> {
        let mut buffer = vec![0u16; 32_768];
        let mut length = u32::try_from(buffer.len()).map_err(io::Error::other)?;
        // SAFETY: `buffer` holds `length` UTF-16 units and outlives the
        // call, which writes at most that many and updates `length`.
        unsafe {
            QueryFullProcessImageNameW(
                raw(&self.0),
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut length,
            )
        }
        .map_err(win32_error)?;
        buffer.truncate(crate::usize_from(length));
        Ok(PathBuf::from(String::from_utf16_lossy(&buffer)))
    }

    /// Ends the process with `code`, without waiting for its exit.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        // SAFETY: the process this value holds; a handle without the right
        // to end it fails the call.
        unsafe { TerminateProcess(raw(&self.0), code) }.map_err(win32_error)
    }

    /// Whether it has exited, and with what code: [`ExitRead::Unread`] only
    /// once a wait has shown it exited.
    #[must_use]
    pub fn exit(&self) -> ExitRead {
        // SAFETY: the process this value holds; a zero wait only reads it.
        if unsafe { WaitForSingleObject(raw(&self.0), 0) } != WAIT_OBJECT_0 {
            return ExitRead::Running;
        }
        let mut code = 0u32;
        // SAFETY: as above; `code` is a local.
        match unsafe { GetExitCodeProcess(raw(&self.0), &raw mut code) } {
            Ok(()) => ExitRead::Exited(code),
            Err(error) => ExitRead::Unread(win32_error(error)),
        }
    }

    /// Waits up to `within` for the process's exit, as a launch waits for
    /// a holder it asked or ended: whether it exited.
    ///
    /// # Errors
    ///
    /// The wait's error.
    pub fn wait_exit(&self, within: Duration) -> io::Result<bool> {
        let limit = u32::try_from(within.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the process this value holds, opened to synchronize.
        let waited = unsafe { WaitForSingleObject(raw(&self.0), limit) };
        if waited == WAIT_OBJECT_0 {
            Ok(true)
        } else if waited == WAIT_TIMEOUT {
            Ok(false)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Whether a debugger is attached to the process.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn debugged(&self) -> io::Result<bool> {
        let mut present = BOOL(0);
        // SAFETY: the process this value holds; `present` is a local.
        unsafe { CheckRemoteDebuggerPresent(raw(&self.0), &raw mut present) }
            .map_err(win32_error)?;
        Ok(present.as_bool())
    }

    /// Its handle, for a wait or a snapshot.
    #[must_use]
    pub const fn handle(&self) -> &OwnedHandle {
        &self.0
    }
}

/// Whether a process is in a job.
#[derive(Debug)]
pub enum InJob {
    /// It is.
    Yes,
    /// It is not: its pid now names another process.
    No,
    /// Windows could not say.
    Unknown(io::Error),
}

/// What reading a job's processes gave.
#[derive(Debug)]
pub enum JobList {
    /// The ids of the processes in it now.
    Read(Vec<u32>),
    /// The list could not be read.
    Failed(io::Error),
}

/// A generation's job: kill-on-close, so the guardian's death ends every
/// process of its generation (`docs/design/guardian.md`, section 5).
#[derive(Debug)]
pub struct GenerationJob(OwnedHandle);

impl GenerationJob {
    /// A new job that kills on close, with a per-process memory cap when
    /// given.
    ///
    /// # Errors
    ///
    /// The job's creation's error.
    pub fn create(memory_cap: Option<usize>) -> io::Result<Self> {
        create_job(memory_cap, JobEnd::Generation).map(Self)
    }

    /// The ids of its processes now.
    #[must_use]
    pub fn processes(&self) -> JobList {
        // The list's header is two `u32`s, one `usize` on the 64-bit targets
        // Verbatim builds for, then one `usize` per id.
        let mut room = 64usize;
        loop {
            let mut buffer = vec![0usize; room.saturating_add(2)];
            let size = size_of_val(buffer.as_slice());
            let Ok(size) = u32::try_from(size) else {
                return JobList::Failed(io::Error::other("a job's list past 4 GB"));
            };
            // SAFETY: the job this value holds; `buffer` is `size` bytes,
            // aligned for the list's `usize` fields, and outlives the call.
            let read = unsafe {
                QueryInformationJobObject(
                    Some(raw(&self.0)),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    size,
                    None,
                )
            };
            match read {
                Ok(()) => {}
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => {
                    room = room.saturating_mul(2);
                    continue;
                }
                Err(error) => return JobList::Failed(win32_error(error)),
            }
            // SAFETY: the call filled the buffer's start with the list's
            // header, which this aligned buffer holds whole.
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            let listed = crate::usize_from(list.NumberOfProcessIdsInList);
            if crate::usize_from(list.NumberOfAssignedProcesses) > listed {
                room = room.saturating_mul(2);
                continue;
            }
            let ids = buffer
                .iter()
                .skip(IDS_AT)
                .take(listed)
                .filter_map(|&id| u32::try_from(id).ok())
                .collect();
            return JobList::Read(ids);
        }
    }

    /// Whether `process` is in this job.
    #[must_use]
    pub fn holds(&self, process: &ProcessHandle) -> InJob {
        let mut result = BOOL(0);
        // SAFETY: a process and a job this process holds; `result` is a
        // local.
        match unsafe { IsProcessInJob(raw(process.handle()), Some(raw(&self.0)), &raw mut result) }
        {
            Ok(()) if result.as_bool() => InJob::Yes,
            Ok(()) => InJob::No,
            Err(error) => InJob::Unknown(win32_error(error)),
        }
    }

    /// Ends every process in it with `code`, without waiting.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        // SAFETY: the job this value holds.
        unsafe { TerminateJobObject(raw(&self.0), code) }.map_err(win32_error)
    }

    /// Starts `exe` with `arguments` inside this job, inheriting exactly
    /// `inherited` and this process's standard handles, which it is given
    /// as its own, so its log goes where the guardian's does with no pipe
    /// between them (`docs/design/guardian.md`, section 1).
    ///
    /// # Errors
    ///
    /// The error of a standard handle that could not be copied, or of the
    /// process's creation.
    pub fn start(
        &self,
        exe: &Path,
        arguments: &std::ffi::OsStr,
        inherited: &[&OwnedHandle],
    ) -> io::Result<(ProcessHandle, u32)> {
        start_listed(Some(&self.0), exe, arguments, inherited)
    }
}

/// Starts `exe` with `arguments` in no job of its own, only those this
/// process is in, inheriting exactly `inherited` and this process's
/// standard handles, as [`GenerationJob::start`] does: the recording
/// process, which must outlive the guardian (`docs/design/recording.md`,
/// section 7.3).
///
/// # Errors
///
/// As [`GenerationJob::start`].
pub fn start_outside_jobs(
    exe: &Path,
    arguments: &std::ffi::OsStr,
    inherited: &[&OwnedHandle],
) -> io::Result<(ProcessHandle, u32)> {
    start_listed(None, exe, arguments, inherited)
}

/// [`GenerationJob::start`] in `job`, or in none of its own.
fn start_listed(
    job: Option<&OwnedHandle>,
    exe: &Path,
    arguments: &std::ffi::OsStr,
    inherited: &[&OwnedHandle],
) -> io::Result<(ProcessHandle, u32)> {
    let standard = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(copy_standard);
    let mut listed: Vec<HANDLE> = inherited.iter().map(|handle| raw(handle)).collect();
    let mut given = [HANDLE::default(); 3];
    for (slot, copy) in given.iter_mut().zip(&standard) {
        if let Some(copy) = copy {
            let handle = raw(copy);
            if !listed.contains(&handle) {
                listed.push(handle);
            }
            *slot = handle;
        }
    }
    let command = crate::command_line(exe, arguments);
    let spawned = spawn_listed(
        &command,
        job,
        &listed,
        Some(given),
        PROCESS_CREATION_FLAGS(0),
    )?;
    // SAFETY: the process handle the creation returned, owned by
    // nothing else.
    let process = unsafe { OwnedHandle::from_raw_handle(spawned.process.0) };
    drop(standard);
    Ok((ProcessHandle(process), spawned.pid))
}

/// Where a job's list of ids starts, counted in `usize`s.
const IDS_AT: usize =
    std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();

/// A copy of this process's standard handle `which`, not inheritable, or
/// `None` when it has none.
fn copy_standard(which: STD_HANDLE) -> Option<OwnedHandle> {
    // SAFETY: reads this process's standard handle.
    let handle = unsafe { GetStdHandle(which) }.ok()?;
    if handle.is_invalid() {
        return None;
    }
    let mut copy = HANDLE::default();
    // SAFETY: this process's pseudo-handle; no precondition.
    let own = unsafe { GetCurrentProcess() };
    // SAFETY: duplicates a handle of this process for this process; the
    // copy is owned below.
    let copied = unsafe {
        DuplicateHandle(
            own,
            handle,
            own,
            &raw mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    };
    copied.ok()?;
    // SAFETY: the copy just made, owned by nothing else.
    Some(unsafe { OwnedHandle::from_raw_handle(copy.0) })
}

/// The raw value of `handle`, for logging.
#[must_use]
pub fn handle_value(handle: &OwnedHandle) -> usize {
    handle.as_raw_handle().expose_provenance()
}

/// Takes a handle this process inherited, as its value, making it no
/// longer inheritable.
///
/// # Safety
///
/// `value` must be a handle this process inherited and that nothing else
/// owns, taken once.
///
/// # Errors
///
/// The value names no open handle.
pub unsafe fn take_inherited(value: usize) -> io::Result<OwnedHandle> {
    let handle = HANDLE(std::ptr::with_exposed_provenance_mut(value));
    let mut flags = 0_u32;
    // SAFETY: only reads the handle table, failing for a value that names
    // no open handle.
    unsafe { windows::Win32::Foundation::GetHandleInformation(handle, &raw mut flags) }
        .map_err(win32_error)?;
    // SAFETY: an open handle, which the caller promises nothing else owns.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    crate::set_inheritable(&[handle], false)?;
    Ok(owned)
}

/// The creation time of the process `process` holds, as [`system_time`]
/// counts, the key a recording's `exit` line names it by.
///
/// # Errors
///
/// The read's error.
pub fn created_of(process: &OwnedHandle) -> io::Result<u64> {
    let mut created = FILETIME::default();
    let (mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: a process handle its owner keeps open for the call, with
    // the right to query; each out pointer is a local.
    unsafe {
        GetProcessTimes(
            raw(process),
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .map_err(win32_error)?;
    Ok(filetime(created))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process started in a generation job is in it, by
    /// `IsProcessInJob` and by the job's list, and the job's end ends it.
    #[test]
    fn a_started_process_is_in_its_generation_job() {
        let job = GenerationJob::create(None).expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (process, pid) = job
            .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
            .expect("started");
        assert!(matches!(job.holds(&process), InJob::Yes));
        let JobList::Read(pids) = job.processes() else {
            panic!("the list could not be read");
        };
        assert!(pids.contains(&pid), "{pids:?} lacks {pid}");
        job.terminate(77).expect("ended");
        // SAFETY: the process handle this test holds, waited on for its
        // exit.
        unsafe { WaitForSingleObject(raw(process.handle()), 5000) };
        assert!(matches!(process.exit(), ExitRead::Exited(77)));
        let other = GenerationJob::create(None).expect("a second job");
        assert!(matches!(other.holds(&process), InJob::No));
    }
}
