//! The generation job, Core's start inside it, and the process handles the
//! guardian and a launch hold (ADR 0010, "The guardian").
//!
//! Every exit is learnt from a process handle, never from a job's
//! messages, whose delivery Windows does not guarantee; the job is read
//! only for the list of its processes.

use std::io;
use std::num::NonZeroU32;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ExitRead;
use verbatim_recording::recorder::{Recorder, so_far};
use verbatim_win32::process::QueryHandle;
use verbatim_windows_calls::api::passed::GenerationApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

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

impl Told for Access {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Watch => "watch",
            Self::WatchAndEnd => "watch_and_end",
        }
        .into()
    }
}

/// The calls on the guardian's processes, each written by `recorder`, which a job or a
/// process that is had by them keeps for the calls on it.
const fn calls<'a>(recorder: &'static Recorder) -> Recorded<Raw<'a>> {
    let raw = Raw {
        recorder,
        given: std::marker::PhantomData,
    };
    Recorded::new(raw, recorder)
}

/// The live calls, whose arguments are borrowed for `'a`.
struct Raw<'a> {
    recorder: &'static Recorder,
    given: std::marker::PhantomData<&'a ()>,
}

/// What a process is launched with.
struct Launch<'a> {
    /// The generation it is of; none for the recording process.
    job: Option<&'a GenerationJob>,
    exe: &'a Path,
    arguments: &'a std::ffi::OsStr,
    inherited: &'a [&'a OwnedHandle],
}

/// Its command line, as the process is given it, and its generation.
impl Told for Launch<'_> {
    fn told(&self) -> serde_json::Value {
        let line = crate::command_line(self.exe, self.arguments);
        serde_json::json!({
            "generation": self.job.map(|job| job.generation),
            "line": line.to_string_lossy(),
        })
    }
}

/// A process launched, and its id as its creation gave it.
struct Launched {
    process: ProcessHandle,
    pid: u32,
}

impl Told for Launched {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid })
    }
}

impl Told for &GenerationJob {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "generation": self.generation })
    }
}

/// Its id, or none where Windows does not say.
impl Told for ProcessHandle {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid().ok() })
    }
}

impl Told for &ProcessHandle {
    fn told(&self) -> serde_json::Value {
        (**self).told()
    }
}

impl Told for ExitRead {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Running => "running".into(),
            Self::Exited(code) => serde_json::json!({ "exited": code }),
            Self::Unread(error) => serde_json::json!({ "unread": error.told() }),
            Self::WaitFailed(error) => serde_json::json!({ "wait_failed": error.told() }),
        }
    }
}

/// What the guardian ends.
#[derive(Clone, Copy)]
enum Ended<'a> {
    /// Every process of a generation.
    Generation(&'a GenerationJob),
    /// One process.
    Process(&'a ProcessHandle),
}

impl Told for Ended<'_> {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Generation(job) => job.told(),
            Self::Process(process) => process.told(),
        }
    }
}

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

impl<'a> GenerationApi for Raw<'a> {
    type Launch = Launch<'a>;
    type Launched = Launched;
    type Job = &'a GenerationJob;
    type Listed = JobList;
    type Access = Access;
    type Opened = ProcessHandle;
    type Process = &'a ProcessHandle;
    type InJob = InJob;
    type Exit = ExitRead;
    type Ended = Ended<'a>;

    fn launch(&mut self, launch: Launch<'a>) -> io::Result<Launched> {
        start_listed(&launch, self.recorder)
    }

    fn processes(&mut self, job: &'a GenerationJob) -> JobList {
        job.list()
    }

    fn open(&mut self, pid: u32, access: Access) -> io::Result<ProcessHandle> {
        // SAFETY: opens a process by id; the handle is owned below.
        let handle = unsafe { OpenProcess(access.rights(), false, pid) }.map_err(win32_error)?;
        // SAFETY: a valid handle just returned, owned by nothing else.
        let handle = QueryHandle::from(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        let recorder = self.recorder;
        Ok(ProcessHandle { handle, recorder })
    }

    fn holds(&mut self, job: &'a GenerationJob, process: &'a ProcessHandle) -> InJob {
        let mut result = BOOL(0);
        // SAFETY: a process and a job this process holds; `result` is a
        // local.
        match unsafe {
            IsProcessInJob(
                HANDLE(process.handle.as_raw_handle()),
                Some(HANDLE(job.job.as_raw_handle())),
                &raw mut result,
            )
        } {
            Ok(()) if result.as_bool() => InJob::Yes,
            Ok(()) => InJob::No,
            Err(error) => InJob::Unknown(win32_error(error)),
        }
    }

    fn debugged(&mut self, process: &'a ProcessHandle) -> io::Result<bool> {
        let mut present = BOOL(0);
        let process = HANDLE(process.handle.as_raw_handle());
        // SAFETY: the process the handle holds; `present` is a local.
        unsafe { CheckRemoteDebuggerPresent(process, &raw mut present) }.map_err(win32_error)?;
        Ok(present.as_bool())
    }

    fn created(&mut self, process: &'a ProcessHandle) -> io::Result<u64> {
        created_of(&process.handle)
    }

    fn image(&mut self, process: &'a ProcessHandle) -> io::Result<String> {
        let mut buffer = vec![0u16; 32_768];
        let mut length = u32::try_from(buffer.len()).map_err(io::Error::other)?;
        // SAFETY: `buffer` holds `length` UTF-16 units and outlives the
        // call, which writes at most that many and updates `length`.
        unsafe {
            QueryFullProcessImageNameW(
                HANDLE(process.handle.as_raw_handle()),
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut length,
            )
        }
        .map_err(win32_error)?;
        buffer.truncate(crate::usize_from(length));
        Ok(String::from_utf16_lossy(&buffer))
    }

    fn exit(&mut self, process: &'a ProcessHandle) -> ExitRead {
        ExitRead::of(&process.handle)
    }

    fn end(&mut self, ended: Ended<'a>, code: u32) -> io::Result<()> {
        match ended {
            Ended::Generation(job) => {
                // SAFETY: the job the value holds.
                unsafe { TerminateJobObject(HANDLE(job.job.as_raw_handle()), code) }
            }
            Ended::Process(process) => {
                // SAFETY: the process the value holds; a handle without the
                // right to end it fails the call.
                unsafe { TerminateProcess(HANDLE(process.handle.as_raw_handle()), code) }
            }
        }
        .map_err(win32_error)
    }
}

/// A process handle the guardian or a launch holds.
#[derive(Debug)]
pub struct ProcessHandle {
    handle: QueryHandle,
    /// What it was launched or opened by, and each call on it is written by.
    recorder: &'static Recorder,
}

/// Held by what records this process so far.
impl From<QueryHandle> for ProcessHandle {
    fn from(process: QueryHandle) -> Self {
        Self {
            handle: process,
            recorder: so_far(),
        }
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
        own_with(Access::Watch.rights()).map(|own| QueryHandle::from(own).into())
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
        Ok(QueryHandle::from(owned).into())
    }

    /// Opens process `pid` with `access`, by what records this process so far: for a
    /// launch before it has a recorder, and for the recording process, which has none.
    ///
    /// # Errors
    ///
    /// As [`Self::open_recorded`].
    pub fn open(pid: u32, access: Access) -> io::Result<Self> {
        Self::open_recorded(pid, access, so_far())
    }

    /// Opens process `pid` with `access`: a line of `recorder`, as the calls on it are.
    ///
    /// # Errors
    ///
    /// The open's error: a process gone, or one that refuses the rights.
    pub fn open_recorded(
        pid: u32,
        access: Access,
        recorder: &'static Recorder,
    ) -> io::Result<Self> {
        calls(recorder).open(pid, access)
    }

    /// The process's id.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn pid(&self) -> io::Result<u32> {
        // SAFETY: the process this value holds, opened to query.
        match unsafe { GetProcessId(HANDLE(self.handle.as_raw_handle())) } {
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
        calls(self.recorder).created(self)
    }

    /// The full path of the process's executable.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn image(&self) -> io::Result<PathBuf> {
        calls(self.recorder).image(self).map(PathBuf::from)
    }

    /// Ends the process with `code`, without waiting for its exit.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        calls(self.recorder).end(Ended::Process(self), code)
    }

    /// Whether it has exited, and with what code ([`ExitRead`]).
    #[must_use]
    pub fn exit(&self) -> ExitRead {
        calls(self.recorder).exit(self)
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
        let waited = unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), limit) };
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
        calls(self.recorder).debugged(self)
    }

    /// Its handle, for a wait or a snapshot.
    #[must_use]
    pub const fn handle(&self) -> &QueryHandle {
        &self.handle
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

/// Whether it is, or why Windows could not say.
impl Told for InJob {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Yes => serde_json::json!({ "Ok": true }),
            Self::No => serde_json::json!({ "Ok": false }),
            Self::Unknown(error) => serde_json::json!({ "Err": error.told() }),
        }
    }
}

/// What reading a job's processes gave.
#[derive(Debug)]
pub enum JobList {
    /// The ids of the processes in it now.
    Read(Vec<u32>),
    /// The list could not be read.
    Failed(io::Error),
}

/// The processes' ids, or why they could not be read.
impl Told for JobList {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Read(pids) => serde_json::json!({ "Ok": pids }),
            Self::Failed(error) => serde_json::json!({ "Err": error.told() }),
        }
    }
}

/// A generation's job: kill-on-close, so the guardian's death ends every
/// process of its generation (ADR 0010, "The guardian").
#[derive(Debug)]
pub struct GenerationJob {
    job: OwnedHandle,
    /// The guardian's count of the Cores it started, with this one's.
    generation: NonZeroU32,
    /// What writes each call on it, and on a process launched or opened by it.
    recorder: &'static Recorder,
}

impl GenerationJob {
    /// A new job that kills on close, of the Core `generation`, each call on it
    /// written by `recorder`.
    ///
    /// # Errors
    ///
    /// The job's creation's error.
    pub fn recorded(generation: NonZeroU32, recorder: &'static Recorder) -> io::Result<Self> {
        Ok(Self {
            job: create_job(JobEnd::Generation)?,
            generation,
            recorder,
        })
    }

    /// A test's job, with no line written of it.
    #[cfg(test)]
    pub(crate) fn create() -> io::Result<Self> {
        Self::recorded(NonZeroU32::MIN, verbatim_recording::recorder::unrecorded())
    }

    /// The ids of its processes now.
    #[must_use]
    pub fn processes(&self) -> JobList {
        calls(self.recorder).processes(self)
    }

    /// Opens process `pid`, one listed, to be watched.
    ///
    /// # Errors
    ///
    /// As [`ProcessHandle::open_recorded`].
    pub fn open(&self, pid: u32) -> io::Result<ProcessHandle> {
        ProcessHandle::open_recorded(pid, Access::Watch, self.recorder)
    }

    /// [`Self::processes`], as the live call it is.
    fn list(&self) -> JobList {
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
                    Some(HANDLE(self.job.as_raw_handle())),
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
        calls(self.recorder).holds(self, process)
    }

    /// Ends every process in it with `code`, without waiting.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        calls(self.recorder).end(Ended::Generation(self), code)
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
        launch(Some(self), (exe, arguments, inherited), self.recorder)
    }
}

/// Starts `exe` with `arguments` in no job of its own, only those this
/// process is in, inheriting exactly `inherited` and this process's
/// standard handles, as [`GenerationJob::start`] does: the recording
/// process, which must outlive the guardian. The launch and the process's end are
/// written by `recorder`.
///
/// # Errors
///
/// As [`GenerationJob::start`].
pub(crate) fn launch_outside_jobs(
    exe: &Path,
    arguments: &std::ffi::OsStr,
    inherited: &[&OwnedHandle],
    recorder: &'static Recorder,
) -> io::Result<(ProcessHandle, u32)> {
    launch(None, (exe, arguments, inherited), recorder)
}

/// Starts a test's process as the recording process is started, with no line written
/// of it or of its end.
///
/// # Errors
///
/// As [`GenerationJob::start`].
#[cfg(any(test, feature = "test-support"))]
pub fn start_outside_jobs(
    exe: &Path,
    arguments: &std::ffi::OsStr,
    inherited: &[&OwnedHandle],
) -> io::Result<(ProcessHandle, u32)> {
    launch_outside_jobs(
        exe,
        arguments,
        inherited,
        verbatim_recording::recorder::unrecorded(),
    )
}

/// [`GenerationJob::start`] in `job`, or in none of its own: a line of `recorder`.
fn launch(
    job: Option<&GenerationJob>,
    (exe, arguments, inherited): (&Path, &std::ffi::OsStr, &[&OwnedHandle]),
    recorder: &'static Recorder,
) -> io::Result<(ProcessHandle, u32)> {
    let launched = calls(recorder).launch(Launch {
        job,
        exe,
        arguments,
        inherited,
    });
    launched.map(|Launched { process, pid }| (process, pid))
}

/// The live launch, whose process keeps `recorder`.
fn start_listed(launch: &Launch<'_>, recorder: &'static Recorder) -> io::Result<Launched> {
    let Launch {
        job,
        exe,
        arguments,
        inherited,
    } = *launch;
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
        job.map(|job| &job.job),
        &listed,
        Some(given),
        PROCESS_CREATION_FLAGS(0),
    )?;
    // SAFETY: the process handle the creation returned, owned by
    // nothing else.
    let process = unsafe { OwnedHandle::from_raw_handle(spawned.process.0) };
    drop(standard);
    let handle = QueryHandle::from(process);
    Ok(Launched {
        process: ProcessHandle { handle, recorder },
        pid: spawned.pid,
    })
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

    /// Each call on a generation, and on a process launched outside one, is a line that
    /// names what it was made on, with what it came to.
    #[test]
    fn the_calls_on_a_generation_are_lines() {
        let log = verbatim_recording::ids::LogId::Guardian;
        let memory = verbatim_recording::memory::Memory::start(log).expect("a log");
        let generation = NonZeroU32::new(3).expect("not 0");
        let job = GenerationJob::recorded(generation, memory.recorder).expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let arguments = "-n 30 127.0.0.1".as_ref();
        let (process, pid) = job.start(&exe, arguments, &[]).expect("started");
        assert!(matches!(job.processes(), JobList::Read(_)));
        let opened = job.open(pid).expect("opened");
        assert!(matches!(job.holds(&opened), InJob::Yes));
        assert!(!process.debugged().expect("read"));
        assert!(opened.created().is_ok() && opened.image().is_ok());
        assert!(matches!(opened.exit(), ExitRead::Running));
        job.terminate(77).expect("ended");
        let outside = launch_outside_jobs(&exe, arguments, &[], memory.recorder);
        let (outside, outside_pid) = outside.expect("started");
        outside.terminate(78).expect("ended");
        assert!(ProcessHandle::open_recorded(0, Access::Watch, memory.recorder).is_err());

        let lines = memory.written().expect("its lines");
        let of = |kind: &str| -> Vec<String> {
            let lines = lines.iter().filter(|(of, _)| *of == kind);
            lines.map(|(_, line)| line.clone()).collect()
        };
        let made = [
            ("launch", "\"generation\":3".to_owned()),
            ("processes", "\"generation\":3".to_owned()),
            ("open", format!("{pid},\"watch\"")),
            ("holds", format!("\"pid\":{pid}")),
            ("debugged", format!("\"pid\":{pid}")),
            ("created", format!("\"pid\":{pid}")),
            ("image", format!("\"pid\":{pid}")),
            ("exit", format!("\"pid\":{pid}")),
            ("end", "\"generation\":3},77".to_owned()),
            ("launch", "\"generation\":null".to_owned()),
            ("end", format!("\"pid\":{outside_pid}}},78")),
            ("open", "0,\"watch\"".to_owned()),
        ];
        let typed = of("typed");
        assert_eq!(typed.len(), made.len(), "{typed:#?}");
        for (line, (call, on)) in typed.iter().zip(made) {
            let call = format!("[\"outside generation {call}\",");
            assert!(
                line.contains(&call) && line.contains(&on),
                "{line} is not {call} {on}"
            );
        }
        assert_eq!(of("returned").len(), typed.len());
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
