//! Process management on behalf of host-side E2E tests: launch, status,
//! and kill. Every launch goes through `CreateProcessW` from inside the
//! agent's own process, so a spawned Verbatim or Notepad inherits the
//! agent's interactive session — the reason this exists at all rather than
//! something reachable over `WinRM` or PowerShell Direct, both of which hand
//! a process a non-interactive window station that can never host a
//! screen reader test.
//!
//! Lookups operate on raw OS pids, so a caller can query a process this agent
//! did not itself spawn. Ending, crashing and suspending take only a process
//! shown to be in a launched job ([`launched`]). The agent also keeps
//! the handle of every child it launched for as long as it keeps the
//! child's entry: without a handle, an exited process's object, and with it
//! the exit code, is gone the moment it exits, and the held handle keeps
//! the pid from being reused, so a kill of that pid never reaches another
//! process.
//!
//! Each child [`launch`] starts runs in a job object of its own, created
//! suspended and assigned before its first instruction, so everything it
//! starts is in the job too, and [`kill`] ends all of it. A launcher that
//! starts the real program as its own child, such as a Chocolatey shim, is
//! otherwise killed while the program it started keeps running. Every
//! process in the job is watched as it joins and exits ([`crate::jobs`]).
//!
//! Nothing here ends a process by its image name: a launched child is ended
//! by the handle the agent holds, and something it started by the handle that
//! showed it to be in the child's job.

mod crashing;
mod ending;
mod launched;
mod launching;
/// The program a test launches: this test binary, in a role.
#[cfg(test)]
pub(crate) mod test_child;
#[cfg(test)]
pub(crate) mod test_launch;

use std::collections::BTreeMap;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetExitCodeProcess, OpenProcess, PROCESS_ACCESS_RIGHTS,
    PROCESS_CREATION_FLAGS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, ResumeThread, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::protocol::ProcessState;
pub use crashing::crash;
pub(crate) use crashing::{Suspended, suspend};
pub use ending::{
    child_processes, end_launch, end_launched, end_launched_process, kill, wait_until_job_empty,
};
pub(crate) use launched::in_launched_job;
pub use launching::launch;

/// Keeps `handles` open with the launch of `pid`, for as long as its entry
/// is kept.
pub(crate) fn keep_with_launch(pid: u32, handles: impl IntoIterator<Item = OwnedHandle>) {
    if let Some(entry) = LAUNCHED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut(&pid)
    {
        entry.held.extend(handles);
    }
}

/// Every `WindowsTerminal.exe` process the agent did not launch, and the
/// `OpenConsole.exe` processes those host (their children), each opened and
/// checked to run the image it was listed with, so the pid names the
/// process found: the owner's own Windows Terminal, which the Verbatim
/// under test is told to ignore. The portable copy a scenario launches is
/// in the agent's jobs, and so is left out. So is one that cannot be opened,
/// with a warning in the log when it still runs.
///
/// # Errors
///
/// Returns an error if the system's process list cannot be read.
pub(crate) fn foreign_terminal_processes() -> io::Result<Vec<(u32, OwnedHandle)>> {
    const TERMINAL: &str = "WindowsTerminal.exe";
    const CONSOLE: &str = "OpenConsole.exe";
    let processes = all_processes()?;
    let terminals: Vec<u32> = processes
        .iter()
        .filter(|(pid, _, image)| image.eq_ignore_ascii_case(TERMINAL) && !in_launched_job(*pid))
        .map(|(pid, _, _)| *pid)
        .collect();
    let consoles = processes.iter().filter(|(pid, parent, image)| {
        image.eq_ignore_ascii_case(CONSOLE) && terminals.contains(parent) && !in_launched_job(*pid)
    });
    let wanted = terminals
        .iter()
        .map(|&pid| (pid, TERMINAL))
        .chain(consoles.map(|(pid, _, _)| (*pid, CONSOLE)));
    let mut held = Vec::new();
    for (pid, image) in wanted {
        let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        let handle = match open_process(pid, access) {
            Ok(Some(handle)) => handle,
            // It exited since the list was read.
            Ok(None) => continue,
            // Such as one run as administrator, which stops no launch.
            Err(error) => {
                tracing::warn!(pid, %error, "a terminal that the agent did not launch is left out of those Verbatim ignores");
                continue;
            }
        };
        if image_name_of(&handle).is_some_and(|name| name.eq_ignore_ascii_case(image)) {
            held.push((pid, handle));
        }
    }
    Ok(held)
}

/// Every process: its pid, its parent's pid, and its image name.
fn all_processes() -> io::Result<Vec<(u32, u32, String)>> {
    // SAFETY: snapshots every process; the handle is closed below.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(io::Error::other)?;
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let mut processes = Vec::new();
    // SAFETY: `snapshot` is open and `entry` has its size set.
    let mut has_entry = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while has_entry {
        processes.push((
            entry.th32ProcessID,
            entry.th32ParentProcessID,
            exe_file_name(&entry.szExeFile),
        ));
        // SAFETY: as above.
        has_entry = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    close(snapshot);
    Ok(processes)
}

/// The creation flag that decides whether a console program has a console
/// window: none unless it is given a title ([`launch`]).
fn console_window(console_title: Option<&str>) -> PROCESS_CREATION_FLAGS {
    if console_title.is_some() {
        PROCESS_CREATION_FLAGS(0)
    } else {
        CREATE_NO_WINDOW
    }
}

/// A child [`launch`] started.
struct Launched {
    /// Its process handle, kept with the entry.
    child: OwnedHandle,
    /// The job holding it and everything it started.
    job: OwnedHandle,
    /// When a later launch first found the child exited and its job empty.
    finished_at: Option<Instant>,
    /// What is held open for as long as the entry is kept: the writing end of
    /// the child's stdin pipe, when it was given one, and the processes the
    /// child was told to ignore, whose pids then name no other process.
    held: Vec<OwnedHandle>,
}

/// How long an entry is kept after its child has exited and its job has
/// emptied, for its exit code to be asked for.
const FINISHED_KEPT: Duration = Duration::from_mins(5);

/// The children [`launch`] started, by pid.
static LAUNCHED: Mutex<BTreeMap<u32, Launched>> = Mutex::new(BTreeMap::new());

/// A launch's job, which ends everything in it when its last handle
/// closes: the agent holds it in the launch's entry, so when the agent
/// exits, by any path, what it launched ends with it, rather than running
/// on with no agent to end it. An entry is dropped only once its job is
/// empty, so dropping one ends nothing.
fn create_job() -> io::Result<OwnedHandle> {
    // SAFETY: no name and default security; the handle is owned below.
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(io::Error::other)?;
    // SAFETY: `job` is a fresh handle nothing else owns.
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` outlives the call, and its size is passed with it.
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(u32::MAX),
        )
    }
    .map_err(io::Error::other)?;
    Ok(job)
}

fn assign_to_job(job: &OwnedHandle, child: &OwnedHandle) -> io::Result<()> {
    // SAFETY: both handles are open for the duration of the call.
    unsafe { AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle())) }
        .map_err(io::Error::other)
}

/// Resumes the only thread of a process created suspended.
fn resume(thread: &OwnedHandle) -> io::Result<()> {
    // SAFETY: `thread` is open, with the resume access CreateProcessW
    // grants.
    if unsafe { ResumeThread(HANDLE(thread.as_raw_handle())) } == u32::MAX {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Whether any process is still running in `job`.
fn job_has_processes(job: &OwnedHandle) -> bool {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: `info` is the structure this information class fills, and its
    // size is passed with it.
    unsafe {
        QueryInformationJobObject(
            Some(HANDLE(job.as_raw_handle())),
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast(),
            u32::try_from(std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>())
                .unwrap_or(u32::MAX),
            None,
        )
    }
    .is_ok_and(|()| info.ActiveProcesses > 0)
}

/// Reports whether `pid` is running, and its exit code when it is not and
/// the code can be read: [`wait_for_exit`]'s answer once its wait ends.
///
/// A child [`launch`] started is answered from its kept handle, so its exit
/// code is reported for as long as the entry is kept (a launch drops an
/// entry five minutes or more after the first launch that found its child,
/// and everything in its job, finished).
///
/// A pid that names no process is one whose process object is gone or that
/// never named a process. Where it was in a launched child's job, its exit
/// code is the job record's, whose own handle kept the process until it was
/// recorded. Any other is reported as exited with no exit code.
///
/// # Errors
///
/// Returns an error if the process cannot be opened for any other reason, or
/// its exit code cannot be read: neither says that it exited.
pub(crate) fn status(pid: u32) -> io::Result<ProcessState> {
    {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = launched.get(&pid) {
            // The same reading as for any other process: `TerminateProcess`
            // sets the exit code before the process is signalled.
            return read_exit_code(HANDLE(entry.child.as_raw_handle()));
        }
    }
    state_of(
        pid,
        open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.as_ref(),
    )
}

/// What `handle`, open on `pid`, says of it, or its job's record where
/// Windows no longer has it ([`status`]).
fn state_of(pid: u32, handle: Option<&OwnedHandle>) -> io::Result<ProcessState> {
    let Some(handle) = handle else {
        return Ok(ProcessState::Exited {
            exit_code: crate::jobs::exit_code(pid),
        });
    };
    read_exit_code(HANDLE(handle.as_raw_handle()))
}

/// Decodes a `PROCESSENTRY32W::szExeFile` fixed-size, nul-terminated,
/// UTF-16 buffer into an owned `String`.
fn exe_file_name(buffer: &[u16]) -> String {
    let len = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// The full path of the executable an open process handle's process runs,
/// `None` when it cannot be read.
fn image_path(handle: HANDLE) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut length = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `handle` is open with query access; the buffer outlives the
    // call, which writes at most `length` units and updates it.
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &raw mut length,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(
        buffer.get(..usize::try_from(length).ok()?)?,
    ))
}

/// Whether an already-open process handle's process has exited, used to
/// distinguish the exit race documented on [`kill`] from a genuine
/// `TerminateProcess` failure.
fn already_exited(handle: HANDLE) -> bool {
    matches!(read_exit_code(handle), Ok(ProcessState::Exited { .. }))
}

/// Opens process `pid` with `access`, as everything in this crate opens one:
/// its handle, or `None` when no process has the id.
///
/// # Errors
///
/// Returns an error naming the process and the cause when it is not opened for
/// any other reason, such as its mandatory label refusing the access, which is
/// not the process's end.
pub(crate) fn open_process(
    pid: u32,
    access: PROCESS_ACCESS_RIGHTS,
) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: `OpenProcess` fails safely on any pid.
    let result = unsafe { OpenProcess(access, false, pid) };
    // SAFETY: the handle was just returned open, and nothing else owns it.
    opened(
        pid,
        result.map(|handle| unsafe { OwnedHandle::from_raw_handle(handle.0) }),
    )
}

/// [`open_process`], of a process that must be there.
///
/// # Errors
///
/// As [`open_process`], and when no process has the id.
pub(crate) fn open_existing_process(
    pid: u32,
    access: PROCESS_ACCESS_RIGHTS,
) -> io::Result<OwnedHandle> {
    open_process(pid, access)?.ok_or_else(|| {
        io::Error::other(format!(
            "process {pid} could not be opened: no process has that id"
        ))
    })
}

/// What `OpenProcess` answered of `pid` in `result`, as [`open_process`] tells
/// it: `ERROR_INVALID_PARAMETER` is the one code for a pid with no process.
fn opened(pid: u32, result: windows::core::Result<OwnedHandle>) -> io::Result<Option<OwnedHandle>> {
    match result {
        Ok(handle) => Ok(Some(handle)),
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => Ok(None),
        Err(error) => Err(io::Error::other(format!(
            "process {pid} could not be opened: {error}"
        ))),
    }
}

fn read_exit_code(handle: HANDLE) -> io::Result<ProcessState> {
    let mut code = 0u32;
    // SAFETY: `handle` is a valid, open process handle for the duration of
    // this call; `code` is a valid out-pointer.
    unsafe { GetExitCodeProcess(handle, &raw mut code) }.map_err(io::Error::other)?;
    let still_active =
        u32::try_from(STILL_ACTIVE.0).expect("STILL_ACTIVE is the small positive constant 259");
    if code == still_active {
        Ok(ProcessState::Running)
    } else {
        Ok(ProcessState::Exited {
            #[allow(
                clippy::cast_possible_wrap,
                reason = "exit codes are conventionally small; Windows itself defines them as DWORD but callers set them from an i32-shaped exit status"
            )]
            exit_code: Some(code as i32),
        })
    }
}

fn close(handle: HANDLE) {
    // SAFETY: the caller opened `handle`, and does not use it again.
    unsafe {
        let _ = CloseHandle(handle);
    }
}

/// The executable file name, such as `verbatim-outpost.exe`, of the process
/// an open handle names.
pub(crate) fn image_name_of(handle: &OwnedHandle) -> Option<String> {
    let path = image_path(HANDLE(handle.as_raw_handle()))?;
    path.rsplit(['\\', '/']).next().map(str::to_owned)
}

/// Whether the process an open handle names is running, or how it exited.
///
/// # Errors
///
/// Returns an error if its exit code cannot be read.
pub(crate) fn exit_state(handle: HANDLE) -> io::Result<ProcessState> {
    read_exit_code(handle)
}

/// Waits up to `timeout` for `pid` to exit, on its process handle, and
/// reports whether it is still running. A pid that names no process is
/// reported as exited.
///
/// # Errors
///
/// Returns an error if the process cannot be opened for any other reason, the
/// wait fails, or the exit code cannot be read.
pub fn wait_for_exit(pid: u32, timeout: Duration) -> io::Result<ProcessState> {
    let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    let Some(process) = open_process(pid, access)? else {
        return status(pid);
    };
    let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: `process` is open with SYNCHRONIZE access for the call.
    let waited = unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), milliseconds) };
    if waited != WAIT_OBJECT_0 && waited != WAIT_TIMEOUT {
        return Err(io::Error::last_os_error());
    }
    status(pid)
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
    use windows::core::Error;

    use super::*;
    use crate::protocol::KillReach;

    #[test]
    fn only_a_pid_with_no_process_is_answered_as_gone() {
        let answered = |code: windows::Win32::Foundation::WIN32_ERROR| {
            opened(7, Err(Error::from_hresult(code.to_hresult())))
        };
        let gone = answered(ERROR_INVALID_PARAMETER);
        assert!(matches!(gone, Ok(None)), "{gone:?}");
        let refused = answered(ERROR_ACCESS_DENIED)
            .expect_err("a refused open is an error, not the process's end");
        let message = refused.to_string();
        assert!(
            message.contains("process 7 could not be opened: "),
            "{message}"
        );
    }

    /// A running process that refuses every access is an error to whoever asks
    /// of it: no refusal is its end.
    #[test]
    fn a_process_that_cannot_be_opened_is_not_reported_as_exited() {
        // Alone, as the standard library's spawn passes on every inheritable
        // handle, another test's among them.
        let _alone = test_launch::launching_alone();
        // Started by the test, so that the agent holds no handle to it. It
        // exits once its input closes, which the test's end does too.
        let mut own = std::process::Command::new(test_child::exe())
            .args(test_child::ARGUMENTS)
            .envs(test_child::environment(test_child::Role::ReadsLine))
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("a child starts");
        verbatim_test_temp::deny_all_access(&own);
        verbatim_test_temp::give_up_debugging();
        let pid = own.id();
        let waited = wait_for_exit(pid, Duration::ZERO).map_err(|error| error.to_string());
        let read = status(pid).map_err(|error| error.to_string());
        let killed = kill(pid, KillReach::Job).map_err(|error| error.to_string());
        let running = own.try_wait().expect("the child's own handle reads");
        own.kill().expect("the test ends its own process");
        own.wait().expect("the child ends");
        assert_eq!(running, None, "the child ran while it was asked of");
        let denied = Error::from_hresult(ERROR_ACCESS_DENIED.to_hresult());
        let refused = format!("process {pid} could not be opened: {denied}");
        assert_eq!(waited, Err(refused.clone()));
        assert_eq!(read, Err(refused.clone()));
        assert_eq!(killed, Err(refused));
    }

    /// The longest a test waits for a child to start or exit.
    pub(super) const WAIT: Duration = Duration::from_secs(10);

    /// Waits, on the job watcher's notifications, until `met` holds for the
    /// job of the launched child `pid`.
    pub(super) fn wait_for_job(pid: u32, met: impl Fn(&crate::jobs::JobRecord) -> bool) {
        let jobs = crate::jobs::JOBS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (jobs, timeout) = crate::jobs::CHANGED
            .wait_timeout_while(jobs, WAIT, |jobs| !jobs.get(&pid).is_some_and(&met))
            .unwrap_or_else(PoisonError::into_inner);
        assert!(
            !timeout.timed_out(),
            "the job of {pid} did not change as expected: running {:?}, exits {:?}",
            jobs.get(&pid).map(|job| job
                .running
                .iter()
                .map(|(pid, (_, image))| (*pid, image.clone()))
                .collect::<Vec<_>>()),
            jobs.get(&pid).map(crate::jobs::JobRecord::exited_processes)
        );
    }

    /// A process ended by the agent, which ends each with exit code 1.
    pub(super) const KILLED: ProcessState = ProcessState::Exited { exit_code: Some(1) };

    #[test]
    fn status_of_a_pid_that_never_existed_reports_exited() {
        let state = status(0xFFFF_FFF0).expect("querying an invalid pid is not an error");
        assert_eq!(state, ProcessState::Exited { exit_code: None });
    }
}
