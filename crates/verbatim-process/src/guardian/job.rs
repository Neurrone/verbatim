//! The generation job, Core's start inside it, and the process handles the
//! guardian and a launch hold (ADR 0010, "The guardian").
//!
//! Every exit is learnt from a process handle, never from a job's
//! messages, whose delivery Windows does not guarantee; the job is read
//! only for the list of its processes.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ExitRead;
use verbatim_win32::process::QueryHandle;

use windows::Win32::Foundation::{
    DUPLICATE_HANDLE_OPTIONS, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_MORE_DATA,
    ERROR_NO_MORE_FILES, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::Diagnostics::Debug::CheckRemoteDebuggerPresent;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    IsProcessInJob, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
    QueryInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessId, GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS,
    PROCESS_CREATION_FLAGS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject,
};
use windows::core::{BOOL, PWSTR};

use super::raw;
use crate::launch::{JobEnd, create_job, spawn_listed};
use crate::overlapped::win32_error;

/// The system's time now, as a `FILETIME`'s 100-nanosecond count, the unit
/// of a process's creation time: what a launch records just before it
/// opens the instance pipe, to check that the holder it then names was
/// created before (ADR 0010, "The guardian").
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
pub struct ProcessHandle(QueryHandle);

impl From<QueryHandle> for ProcessHandle {
    fn from(process: QueryHandle) -> Self {
        Self(process)
    }
}

impl ProcessHandle {
    /// This process, opened to be watched by a process it starts, which
    /// inherits the handle.
    ///
    /// # Errors
    ///
    /// The duplication's error.
    pub fn own() -> io::Result<Self> {
        Ok(Self(QueryHandle::from(own_with(Access::Watch.rights())?)))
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
        Ok(Self(QueryHandle::from(owned)))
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
        Ok(Self(QueryHandle::from(unsafe {
            OwnedHandle::from_raw_handle(handle.0)
        })))
    }

    /// The process's id.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn pid(&self) -> io::Result<u32> {
        // SAFETY: the process this value holds, opened to query.
        match unsafe { GetProcessId(HANDLE(self.0.as_raw_handle())) } {
            0 => Err(io::Error::last_os_error()),
            pid => Ok(pid),
        }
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
                HANDLE(self.0.as_raw_handle()),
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
        unsafe { TerminateProcess(HANDLE(self.0.as_raw_handle()), code) }.map_err(win32_error)
    }

    /// Whether it has exited, and with what code ([`ExitRead`]).
    #[must_use]
    pub fn exit(&self) -> ExitRead {
        ExitRead::of(&self.0)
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
        let waited = unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), limit) };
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
        unsafe { CheckRemoteDebuggerPresent(HANDLE(self.0.as_raw_handle()), &raw mut present) }
            .map_err(win32_error)?;
        Ok(present.as_bool())
    }

    /// Its handle, for a wait or a snapshot.
    #[must_use]
    pub const fn handle(&self) -> &QueryHandle {
        &self.0
    }
}

/// A process that an ended holder of the instance pipe started, found by
/// [`children`].
#[derive(Debug)]
pub enum Child {
    /// Opened to be watched.
    Watched {
        /// Its id.
        pid: u32,
        /// Its handle.
        process: ProcessHandle,
    },
    /// Listed, but not opened: gone already, or refusing the rights.
    Unopened {
        /// Its id.
        pid: u32,
        /// The open's error.
        error: io::Error,
    },
}

/// The processes `parent` started that a snapshot of every process lists
/// now: what a launch waits for after it ends a holder, since the holder's
/// kill-on-close job ends its Core only as the holder's handles close, and
/// that Core exits after it, still serving the control pipe a new Core
/// needs (ADR 0010, "The guardian"). A process naming
/// `parent`'s pid is kept only if it was created after `parent` and before
/// the snapshot: the pid is unique while `parent`'s handle is held, so an
/// earlier process of that pid made none of them, and a process made after
/// the snapshot under a freed pid is not the one listed. Its children's
/// own children are not listed: none holds a name a new generation needs.
///
/// # Errors
///
/// The snapshot's error, or `parent`'s id or creation time unread.
pub fn children(parent: &ProcessHandle) -> io::Result<Vec<Child>> {
    let (pid, parent_created) = (parent.pid()?, parent.created()?);
    let taken = system_time();
    let listed = every_parent()?;
    let mut found = Vec::new();
    for &(child, _) in listed.iter().filter(|&&(_, of)| of == pid) {
        let process = match ProcessHandle::open(child, Access::Watch) {
            Ok(process) => process,
            Err(error) => {
                found.push(Child::Unopened { pid: child, error });
                continue;
            }
        };
        match process.created() {
            Ok(created) if created >= parent_created && created < taken => {
                found.push(Child::Watched {
                    pid: child,
                    process,
                });
            }
            // Another process under a reused pid: no child of `parent`.
            Ok(_) => {}
            Err(error) => found.push(Child::Unopened { pid: child, error }),
        }
    }
    Ok(found)
}

/// Every process a snapshot lists: its id and its parent's.
fn every_parent() -> io::Result<Vec<(u32, u32)>> {
    // SAFETY: snapshots every process; the handle is owned below.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(win32_error)?;
    // SAFETY: a valid handle just returned, owned by nothing else.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).map_err(io::Error::other)?,
        ..Default::default()
    };
    // SAFETY: the snapshot this function holds; `entry` is a local whose
    // size field is set.
    unsafe { Process32FirstW(raw(&snapshot), &raw mut entry) }.map_err(win32_error)?;
    let mut listed = Vec::new();
    loop {
        listed.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as for the first entry.
        match unsafe { Process32NextW(raw(&snapshot), &raw mut entry) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(listed),
            Err(error) => return Err(win32_error(error)),
        }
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
/// process of its generation (ADR 0010, "The guardian").
#[derive(Debug)]
pub struct GenerationJob(OwnedHandle);

impl GenerationJob {
    /// A new job that kills on close.
    ///
    /// # Errors
    ///
    /// The job's creation's error.
    pub fn create() -> io::Result<Self> {
        create_job(JobEnd::Generation).map(Self)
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
                    Some(HANDLE(self.0.as_raw_handle())),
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
            if needs_more_room(
                room,
                listed,
                crate::usize_from(list.NumberOfAssignedProcesses),
            ) {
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
        match unsafe {
            IsProcessInJob(
                HANDLE(process.handle().as_raw_handle()),
                Some(HANDLE(self.0.as_raw_handle())),
                &raw mut result,
            )
        } {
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
        unsafe { TerminateJobObject(HANDLE(self.0.as_raw_handle()), code) }.map_err(win32_error)
    }

    /// Starts `exe` with `arguments` inside this job, inheriting exactly
    /// `inherited` and this process's standard handles, which it is given
    /// as its own, so its log goes where the guardian's does with no pipe
    /// between them (ADR 0010, "The guardian").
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
/// process, which must outlive the guardian.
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
    Ok((ProcessHandle(QueryHandle::from(process)), spawned.pid))
}

/// Whether a job's list read with room for `room` ids, which listed
/// `listed` of the `assigned` processes the job counts, is read again with
/// more room: only when the list filled its room. A job counts a process
/// whose exit is under way until that exit completes, but no longer lists
/// it, so the count can exceed what any room lists; growing on the count
/// alone then never ended until the room passed 4 GB (a panic in Core's
/// keyboard hook, 2026-12-20). Such a process runs no more code, and the
/// generation wait does not wait on it.
const fn needs_more_room(room: usize, listed: usize, assigned: usize) -> bool {
    assigned > listed && listed >= room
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

/// This process, for a process it starts to wait for its end, and nothing
/// else.
///
/// # Errors
///
/// The duplication's error.
pub(crate) fn own_to_wait_on() -> io::Result<OwnedHandle> {
    own_with(PROCESS_SYNCHRONIZE)
}

/// This process, by a handle with `rights` alone.
fn own_with(rights: PROCESS_ACCESS_RIGHTS) -> io::Result<OwnedHandle> {
    // SAFETY: this process's pseudo-handle; no precondition.
    let current = unsafe { GetCurrentProcess() };
    let mut copy = HANDLE::default();
    // SAFETY: duplicates this process's pseudo-handle for this process with
    // `rights` alone; the copy is owned below.
    unsafe {
        DuplicateHandle(
            current,
            current,
            current,
            &raw mut copy,
            rights.0,
            false,
            DUPLICATE_HANDLE_OPTIONS(0),
        )
    }
    .map_err(win32_error)?;
    // SAFETY: a valid handle just made, owned by nothing else.
    Ok(unsafe { OwnedHandle::from_raw_handle(copy.0) })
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
    crate::inherited::set_inheritable(&[handle], false)?;
    Ok(owned)
}

/// The creation time of the process `process` holds, as [`system_time`]
/// counts, the key a recording's `exit` line names it by.
///
/// # Errors
///
/// The read's error.
fn created_of(process: &impl AsRawHandle) -> io::Result<u64> {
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
            HANDLE(process.as_raw_handle()),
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

    /// A list that filled its room is read again with more; one that did
    /// not is whole, though the job counts more than it lists.
    #[test]
    fn a_job_list_grows_only_when_it_filled_its_room() {
        assert!(needs_more_room(64, 64, 70));
        assert!(!needs_more_room(64, 3, 4));
        assert!(!needs_more_room(64, 64, 64));
    }

    /// A process started in a generation job is in it, by
    /// `IsProcessInJob` and by the job's list, and the job's end ends it.
    #[test]
    fn a_started_process_is_in_its_generation_job() {
        let job = GenerationJob::create().expect("a job");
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
        unsafe { WaitForSingleObject(raw(process.handle().owned()), 5000) };
        assert!(matches!(process.exit(), ExitRead::Exited(77)));
        let other = GenerationJob::create().expect("a second job");
        assert!(matches!(other.holds(&process), InJob::No));
    }

    /// A process this test's process started is among its children,
    /// watched, and its exit is seen through the handle `children` gives.
    #[test]
    fn a_started_process_is_listed_among_its_parents_children() {
        let job = GenerationJob::create().expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (_process, pid) = job
            .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
            .expect("started");
        let own = ProcessHandle::own().expect("this process");
        let children = children(&own).expect("the children");
        let watched = children
            .iter()
            .find_map(|child| match child {
                Child::Watched {
                    pid: listed,
                    process,
                } if *listed == pid => Some(process),
                Child::Watched { .. } | Child::Unopened { .. } => None,
            })
            .unwrap_or_else(|| panic!("{children:?} lacks {pid}"));
        job.terminate(77).expect("ended");
        assert!(watched.wait_exit(Duration::from_secs(5)).expect("the wait"));
        assert!(matches!(watched.exit(), ExitRead::Exited(77)));
    }
}
