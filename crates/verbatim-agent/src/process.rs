//! Process management on behalf of host-side E2E tests: launch, status,
//! and kill. Every launch goes through `CreateProcessW` from inside the
//! agent's own process, so a spawned Verbatim or Notepad inherits the
//! agent's interactive session — the reason this exists at all rather than
//! something reachable over `WinRM` or PowerShell Direct, both of which hand
//! a process a non-interactive window station that can never host a
//! screen reader test.
//!
//! Lookups and termination operate on raw OS pids, so a caller can query
//! or kill a process this agent did not itself spawn. The agent also keeps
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
//! Nothing here ends a process by its image name: a process is ended by
//! its id, and a launched child's by the handle the agent holds.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, HANDLE_FLAG_INHERIT, STILL_ACTIVE,
    SetHandleInformation,
};
use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, ResumeThread,
    STARTF_USESHOWWINDOW, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{PCWSTR, PWSTR};

use crate::protocol::{
    KillOutcome, KillReach, LaunchEnd, LaunchedProcessEnd, ProcessExit, ProcessInfo, ProcessState,
};

/// Spawns `command` with `args`, and environment (extended, not replaced,
/// by `env`).
///
/// When `stderr_to` is `None`, the child is given no standard handles at
/// all, as a program a user starts from the shell is: the agent's own,
/// often redirected to a log, are never passed on. This matters for the
/// console host: `conhost.exe` started with standard handles takes them as
/// a pseudoconsole's input and output, opens no window, and exits when they
/// close, so an explicit `conhost.exe` would never show a console window.
/// When it is `Some(path)`, `path` is created (truncating any existing
/// content, so each launch starts its own fresh log) and the child's stdout
/// and stderr both go to it, so a panic message on stderr and any
/// surrounding stdout diagnostics land together in one combined,
/// chronologically ordered log rather than two. That file's handle is the
/// only one the child inherits (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`): every
/// other inheritable handle the agent holds stays its own, such as a
/// duplicate of a connection's socket, which `TcpStream::try_clone` makes
/// inheritable. A child that inherited one kept the connection open after
/// the agent closed it, and reset it when the child exited (found
/// 2026-10-09, as `hello_version_mismatch_is_refused`'s client reading a
/// reset instead of the end of the stream).
///
/// The command line is built from `command` and `args` by the quoting rules
/// of the Microsoft C runtime, which `CommandLineToArgvW` and Rust's own
/// argument parsing follow; `command` is found as `CreateProcessW` finds a
/// program, adding `.exe` when it has no extension and searching `PATH`.
///
/// The process may take the foreground with its first window, as a program
/// a user starts may, when Windows lets the agent allow it
/// (`AllowSetForegroundWindow`): it does when the agent may set the
/// foreground itself, as the program that injected the last input may.
/// Nothing is injected to make that so. Returns the process's id and
/// whether it was allowed.
///
/// A console program's window is titled `console_title`, when given, from
/// its first frame: the console host started explicitly
/// (`conhost.exe`), for a scenario that drives a console window. Without a
/// title, a console program is given no console window at all
/// (`CREATE_NO_WINDOW`): the agent may run without a console of its own,
/// and a console program started from such a process is given a new
/// console, which Windows hands to the default terminal application, the
/// user's own Windows Terminal, opening a window there. A program with
/// windows of its own, such as Notepad or Windows Terminal itself, is not
/// affected. With `minimized`, the program's first window opens
/// minimized and inactive (`SW_SHOWMINNOACTIVE`), for a caller that brings
/// it forward itself once it is ready. With `withhold_foreground`, the
/// agent does not allow the process the foreground at all, whatever right
/// it has itself. With `stdin_piped`, the child's standard input is a
/// pipe whose writing end the agent keeps with the launch, for
/// [`write_stdin`]; otherwise it has none.
///
/// # Errors
///
/// Returns an error if the process cannot be spawned (bad path, permission
/// denied, and so on), or if `stderr_to` is set and the capture file cannot
/// be created; each names `command` and the step that failed: the capture
/// file, with its path, the standard input pipe, the job,
/// `CreateProcessW`, the job's assignment, or the resume of its first
/// thread.
pub fn launch(
    command: &str,
    args: &[String],
    working_dir: Option<&str>,
    env: &[(String, String)],
    stderr_to: Option<&str>,
    console_title: Option<&str>,
    (minimized, withhold_foreground, stdin_piped): (bool, bool, bool),
) -> io::Result<(u32, bool)> {
    let failed = |step: &str, error: &dyn std::fmt::Display| {
        io::Error::other(format!(
            "could not launch {command}: {step} failed: {error}"
        ))
    };
    let capture = stderr_to
        .map(|path| {
            std::fs::File::create(path)
                .and_then(|file| inheritable(&file))
                .map_err(|error| failed(&format!("creating the capture file {path}"), &error))
        })
        .transpose()?;
    let (stdin_reader, stdin) =
        stdin_pipe(stdin_piped).map_err(|error| failed("creating the stdin pipe", &error))?;
    let mut command_line = wide(&command_line(command, args));
    let environment = (!env.is_empty()).then(|| environment_block(env));
    let directory = working_dir.map(wide);
    let mut title = console_title.map(wide);
    let inherited: Vec<HANDLE> = capture
        .iter()
        .chain(&stdin_reader)
        .map(|handle| HANDLE(handle.as_raw_handle()))
        .collect();
    let handle_list = HandleList::new(&inherited)
        .map_err(|error| failed("listing the handles it inherits", &error))?;
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(u32::MAX);
    startup.StartupInfo.lpTitle = title
        .as_mut()
        .map_or(PWSTR::null(), |title| PWSTR(title.as_mut_ptr()));
    startup.lpAttributeList = handle_list.attributes();
    if minimized {
        startup.StartupInfo.dwFlags |= STARTF_USESHOWWINDOW;
        startup.StartupInfo.wShowWindow =
            u16::try_from(windows::Win32::UI::WindowsAndMessaging::SW_SHOWMINNOACTIVE.0)
                .unwrap_or_default();
    }
    set_standard_handles(&mut startup, capture.as_ref(), stdin_reader.as_ref());
    let job = create_job().map_err(|error| failed("creating its job", &error))?;
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: every pointer passed points into a buffer that outlives the
    // call: the command line is writable and nul-terminated, as the
    // directory and the console title are, and the environment block is
    // UTF-16 ending in two nuls, as `CREATE_UNICODE_ENVIRONMENT` declares.
    // The startup information is sized as the extended one it is, and its
    // attribute list, when there is a capture handle or a stdin pipe, names
    // those handles alone, each open and inheritable; handles are inherited
    // only then.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            !inherited.is_empty(),
            CREATE_SUSPENDED
                | CREATE_UNICODE_ENVIRONMENT
                | EXTENDED_STARTUPINFO_PRESENT
                | console_window(console_title),
            environment.as_ref().map(|block| block.as_ptr().cast()),
            directory
                .as_ref()
                .map_or(PCWSTR::null(), |directory| PCWSTR(directory.as_ptr())),
            (&raw const startup).cast(),
            &raw mut info,
        )
    }
    .map_err(|error| failed("CreateProcessW", &error))?;
    drop(handle_list);
    // The child holds its own end of the pipe now; the agent's copy would
    // keep the pipe open after the child exited.
    drop(stdin_reader);
    // SAFETY: both handles were just returned by CreateProcessW, and are
    // owned here alone.
    let child = unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) };
    // SAFETY: as above.
    let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread.0) };
    let pid = info.dwProcessId;
    // SAFETY: a plain call taking a process id; failure is its answer.
    let foreground_allowed =
        !withhold_foreground && unsafe { AllowSetForegroundWindow(pid) }.is_ok();
    if let Err((step, error)) = start_in_job(&job, &child, &thread, pid) {
        let error = failed(&step, &error);
        crate::jobs::forget(pid);
        // SAFETY: `child` is open, with the full access CreateProcessW
        // grants.
        let _ = unsafe { TerminateProcess(HANDLE(child.as_raw_handle()), 1) };
        return Err(error);
    }
    let mut launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
    // An entry is no longer needed some time after its child has exited
    // and nothing it started is still running: kept, it would hold handles
    // for the life of the agent. The time is for its exit code to be asked
    // for.
    let now = Instant::now();
    launched.retain(|launched_pid, entry| {
        let finished =
            !job_has_processes(&entry.job) && already_exited(HANDLE(entry.child.as_raw_handle()));
        if !finished {
            return true;
        }
        let since = *entry.finished_at.get_or_insert(now);
        let kept = now.duration_since(since) < FINISHED_KEPT;
        if !kept {
            crate::jobs::forget(*launched_pid);
        }
        kept
    });
    launched.insert(
        pid,
        Launched {
            child,
            job,
            finished_at: None,
            held: Vec::new(),
            stdin,
        },
    );
    Ok((pid, foreground_allowed))
}

/// Starts the suspended child `pid` in `job`: has the job watched, assigns
/// the child to it, and resumes its first thread, answering the step that
/// failed with its error.
fn start_in_job(
    job: &OwnedHandle,
    child: &OwnedHandle,
    thread: &OwnedHandle,
    pid: u32,
) -> Result<(), (String, io::Error)> {
    crate::jobs::watch_job(job, pid).map_err(|error| ("watching its job".to_owned(), error))?;
    assign_to_job(job, child)
        .map_err(|error| (format!("assigning process {pid} to its job"), error))?;
    resume(thread).map_err(|error| (format!("resuming process {pid}'s first thread"), error))
}

/// A pipe for a child's standard input when `piped`: the reading end,
/// inheritable, for the child, and the writing end, for the agent.
fn stdin_pipe(piped: bool) -> io::Result<(Option<OwnedHandle>, Option<io::PipeWriter>)> {
    if !piped {
        return Ok((None, None));
    }
    let (reader, writer) = io::pipe()?;
    Ok((
        Some(make_inheritable(OwnedHandle::from(reader))?),
        Some(writer),
    ))
}

/// Gives the child `capture` as its standard output and error, and
/// `stdin` as its standard input, when there are any.
fn set_standard_handles(
    startup: &mut STARTUPINFOEXW,
    capture: Option<&OwnedHandle>,
    stdin: Option<&OwnedHandle>,
) {
    if capture.is_none() && stdin.is_none() {
        return;
    }
    startup.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
    if let Some(capture) = capture {
        startup.StartupInfo.hStdOutput = HANDLE(capture.as_raw_handle());
        startup.StartupInfo.hStdError = HANDLE(capture.as_raw_handle());
    }
    if let Some(stdin) = stdin {
        startup.StartupInfo.hStdInput = HANDLE(stdin.as_raw_handle());
    }
}

/// Writes `text` to the standard input of `pid`, a child [`launch`]
/// started with `stdin_piped`. A child that does not read its input fills
/// the pipe's buffer and blocks the write, so this is for a few bytes, such
/// as ffmpeg's `q`.
///
/// # Errors
///
/// Returns an error if the agent did not launch `pid` with a stdin pipe,
/// or the write fails, as it does once the child has exited.
pub fn write_stdin(pid: u32, text: &str) -> io::Result<()> {
    let mut writer = {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        launched
            .get(&pid)
            .ok_or_else(|| io::Error::other(format!("the agent did not launch process {pid}")))?
            .stdin
            .as_ref()
            .ok_or_else(|| {
                io::Error::other(format!("process {pid} was launched without a stdin pipe"))
            })?
            .try_clone()?
    };
    writer.write_all(text.as_bytes())
}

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
/// in the agent's jobs, and so is left out.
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
        let Some(handle) =
            open_process(pid, PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION)
        else {
            continue; // It exited since the list was read.
        };
        // SAFETY: the handle was just returned by OpenProcess and is owned
        // here alone.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle.0) };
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

/// `text` as UTF-16, nul-terminated.
/// A process's attribute list naming the only handles it inherits
/// (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), or no list for a process that
/// inherits none. Deleted on drop.
struct HandleList<'a> {
    /// The list's storage, in `usize`s so it is aligned for the pointers
    /// it holds; empty when there is no list.
    buffer: Vec<usize>,
    /// The handles the list names, which must outlive it.
    _handles: &'a [HANDLE],
}

impl<'a> HandleList<'a> {
    /// A list naming `handles`, each open and inheritable; no list when
    /// there are none.
    fn new(handles: &'a [HANDLE]) -> io::Result<Self> {
        let mut list = Self {
            buffer: Vec::new(),
            _handles: handles,
        };
        if handles.is_empty() {
            return Ok(list);
        }
        let mut size = 0usize;
        // SAFETY: the first call only reports the size needed; its failure
        // with "insufficient buffer" is expected.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 1, None, &raw mut size);
        }
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        let attributes = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
        // SAFETY: `buffer` is at least `size` bytes, as the first call
        // asked for, and aligned for a pointer.
        unsafe { InitializeProcThreadAttributeList(Some(attributes), 1, None, &raw mut size) }
            .map_err(io::Error::other)?;
        // Deleted from here on, by drop, whatever happens next.
        list.buffer = buffer;
        // SAFETY: the list is initialized; `handles` outlives it, and its
        // size is given.
        unsafe {
            UpdateProcThreadAttribute(
                list.attributes(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(handles.as_ptr().cast()),
                std::mem::size_of_val(handles),
                None,
                None,
            )
        }
        .map_err(io::Error::other)?;
        Ok(list)
    }

    /// The list, or a null one when there is none.
    fn attributes(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        if self.buffer.is_empty() {
            LPPROC_THREAD_ATTRIBUTE_LIST(std::ptr::null_mut())
        } else {
            LPPROC_THREAD_ATTRIBUTE_LIST(self.buffer.as_ptr().cast_mut().cast())
        }
    }
}

impl Drop for HandleList<'_> {
    fn drop(&mut self) {
        if !self.buffer.is_empty() {
            // SAFETY: the list was initialized in `new` and is not used
            // after this.
            unsafe { DeleteProcThreadAttributeList(self.attributes()) };
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An inheritable duplicate of `file`'s handle, for a child's standard
/// output and error.
fn inheritable(file: &std::fs::File) -> io::Result<OwnedHandle> {
    make_inheritable(OwnedHandle::from(file.try_clone()?))
}

/// `handle`, made inheritable, for a child's standard handle.
fn make_inheritable(handle: OwnedHandle) -> io::Result<OwnedHandle> {
    // SAFETY: `handle` is open; only its inheritance flag changes.
    unsafe {
        SetHandleInformation(
            HANDLE(handle.as_raw_handle()),
            HANDLE_FLAG_INHERIT.0,
            HANDLE_FLAG_INHERIT,
        )
    }
    .map_err(io::Error::other)?;
    Ok(handle)
}

/// The command line for `command` and `args`: the program quoted when it
/// holds a space or tab, and each argument quoted by the Microsoft C
/// runtime's rules, so the child parses back exactly `args`.
fn command_line(command: &str, args: &[String]) -> String {
    let mut line = if command.contains([' ', '\t']) {
        format!("\"{command}\"")
    } else {
        command.to_owned()
    };
    for arg in args {
        line.push(' ');
        quote_argument(arg, &mut line);
    }
    line
}

/// Appends `arg` to `line`, quoted when it is empty or holds a space, tab,
/// or quote: a quote is escaped with a backslash, and the backslashes
/// before a quote, or before the closing quote, are doubled.
fn quote_argument(arg: &str, line: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        line.push_str(arg);
        return;
    }
    line.push('"');
    let mut backslashes = 0;
    for character in arg.chars() {
        if character == '\\' {
            backslashes += 1;
            continue;
        }
        let escapes = if character == '"' {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        line.extend(std::iter::repeat_n('\\', escapes));
        backslashes = 0;
        line.push(character);
    }
    line.extend(std::iter::repeat_n('\\', backslashes * 2));
    line.push('"');
}

/// The agent's environment with `env` set over it, as a block for
/// `CreateProcessW`: `NAME=value` entries sorted by name without regard to
/// case, as Windows requires, each nul-terminated, and a final nul.
fn environment_block(env: &[(String, String)]) -> Vec<u16> {
    let mut variables: BTreeMap<String, (String, String)> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .map(|(name, value)| (name.to_uppercase(), (name, value)))
        .collect();
    for (name, value) in env {
        variables.insert(name.to_uppercase(), (name.clone(), value.clone()));
    }
    let mut block: Vec<u16> = Vec::new();
    for (name, value) in variables.values() {
        block.extend(format!("{name}={value}").encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

/// A child [`launch`] started.
struct Launched {
    /// Its process handle, kept with the entry.
    child: OwnedHandle,
    /// The job holding it and everything it started.
    job: OwnedHandle,
    /// When a later launch first found the child exited and its job empty.
    finished_at: Option<Instant>,
    /// Processes held open for as long as the entry is kept: the ones the
    /// child was told to ignore, whose pids then name no other process.
    held: Vec<OwnedHandle>,
    /// The writing end of the child's stdin pipe, when it was given one.
    stdin: Option<io::PipeWriter>,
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
/// A pid that cannot be opened at all — already exited and its process
/// object gone, or one that never named a live process — is reported as
/// exited with no exit code, rather than an error: from a test's
/// perspective "I can no longer see this process" and "it exited" are the
/// same fact.
///
/// # Errors
///
/// Returns an error if the process can be opened but its exit code cannot
/// be read.
pub(crate) fn status(pid: u32) -> io::Result<ProcessState> {
    {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = launched.get(&pid) {
            // The same reading as for any other process: `TerminateProcess`
            // sets the exit code before the process is signalled.
            return read_exit_code(HANDLE(entry.child.as_raw_handle()));
        }
    }
    let Some(handle) = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return Ok(ProcessState::Exited { exit_code: None });
    };
    let result = read_exit_code(handle);
    close(handle);
    result
}

/// Terminates `pid`. For a child [`launch`] started, everything in its job
/// ends with it, including what it started, whatever their names; it is
/// reported [`KillOutcome::AlreadyExited`] when the child itself had already
/// exited, even if something it started was still running. Two distinct "already gone" cases are both reported
/// as [`KillOutcome::AlreadyExited`] rather than an error — the tolerance
/// the M2 harness needs when a test's own cleanup races the target's
/// normal exit: a pid that cannot be opened at all, and a pid that opens
/// fine but has already exited (Windows keeps a process object, and its
/// pid, alive as a zombie for a short window after exit as long as a
/// handle references it, and `TerminateProcess` on one of those fails
/// with access denied rather than succeeding or reporting "not found").
///
/// # Errors
///
/// Returns an error if the process can be opened, is still running, but
/// `TerminateProcess` itself fails for a reason other than the exit race
/// above.
pub fn kill(pid: u32, reach: KillReach) -> io::Result<KillOutcome> {
    {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        // The entry's held handle keeps the pid from being reused, so the
        // entry is certainly this process's, and the pid is never opened
        // afresh while it exists.
        if let Some(entry) = launched.get(&pid) {
            let child = HANDLE(entry.child.as_raw_handle());
            let running = !already_exited(child);
            match reach {
                KillReach::Job => {}
                // The child alone, through the entry's own handle.
                KillReach::ProcessAlone => {
                    if running {
                        // SAFETY: the entry's handle stays open while the
                        // lock is held.
                        if let Err(error) = unsafe { TerminateProcess(child, 1) } {
                            if !already_exited(child) {
                                return Err(io::Error::other(error));
                            }
                        }
                    }
                    return Ok(if running {
                        KillOutcome::Terminated
                    } else {
                        KillOutcome::AlreadyExited
                    });
                }
            }
            // A child this agent launched: end it and everything it started.
            if job_has_processes(&entry.job) {
                // SAFETY: the job handle stays open while the lock is held.
                unsafe { TerminateJobObject(HANDLE(entry.job.as_raw_handle()), 1) }
                    .map_err(io::Error::other)?;
            }
            return Ok(if running {
                KillOutcome::Terminated
            } else {
                KillOutcome::AlreadyExited
            });
        }
    }
    kill_opened(pid)
}

/// Ends launch `pid` at cleanup ([`crate::protocol::Request::EndLaunch`]):
/// waits up to `wait` for every process in its job to exit, and if any
/// still runs, terminates the job and waits up to `ended_wait` for it to
/// empty, on a copy of the entry's own job handle, so the lock is not held
/// while waiting and `pid` is never opened afresh. The job, not the child
/// alone, is waited on, since a launch can exit leaving what it started,
/// as the System32 Notepad leaves the packaged Notepad. With no entry, it
/// is [`LaunchEnd::Exited`]: an entry is dropped only five minutes after
/// its child exited and its job emptied ([`FINISHED_KEPT`]), so a pid
/// without one may name another process.
///
/// # Errors
///
/// Returns an error if the handle cannot be copied, or the termination
/// fails.
pub fn end_launch(pid: u32, wait: Duration, ended_wait: Duration) -> io::Result<LaunchEnd> {
    let job = {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(entry) = launched.get(&pid) else {
            return Ok(LaunchEnd::Exited);
        };
        entry.job.try_clone()?
    };
    let emptied = |timeout| wait_until_job_empty(pid, timeout).is_ok();
    if emptied(wait) {
        return Ok(LaunchEnd::Exited);
    }
    // SAFETY: `job` is an open job handle, owned until the end of this
    // function.
    unsafe { TerminateJobObject(HANDLE(job.as_raw_handle()), 1) }.map_err(io::Error::other)?;
    Ok(if emptied(ended_wait) {
        LaunchEnd::Ended
    } else {
        LaunchEnd::StillRunning
    })
}

/// Waits up to `timeout` on process handle `handle`, open with
/// synchronize access; true when the process has exited.
fn wait_on(handle: HANDLE, timeout: Duration) -> io::Result<bool> {
    let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the caller keeps `handle` open for the wait.
    match unsafe { WaitForSingleObject(handle, milliseconds) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Terminates `pid`, which this agent did not launch, opening it afresh.
fn kill_opened(pid: u32) -> io::Result<KillOutcome> {
    let Some(handle) = open_process(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)
    else {
        return Ok(KillOutcome::AlreadyExited);
    };
    if already_exited(handle) {
        close(handle);
        return Ok(KillOutcome::AlreadyExited);
    }
    // SAFETY: `handle` was just opened above with PROCESS_TERMINATE access
    // and is closed unconditionally below.
    let result = unsafe { TerminateProcess(handle, 1) };
    let outcome = match result {
        Ok(()) => Ok(KillOutcome::Terminated),
        Err(_) if already_exited(handle) => Ok(KillOutcome::AlreadyExited),
        Err(error) => Err(io::Error::other(error)),
    };
    close(handle);
    outcome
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

/// Opens `pid` with `access`, returning `None` when the pid does not name
/// a live process rather than treating that as an error — the common case
/// callers here need to distinguish from a genuine failure.
fn open_process(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<HANDLE> {
    // SAFETY: `pid` is a plain OS process id; the result is checked before
    // any use, and closed by every caller.
    unsafe { OpenProcess(access, false, pid) }.ok()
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
    // SAFETY: `handle` was returned by a successful `OpenProcess` call
    // above and is not used again after this point.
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
/// Returns an error if the wait fails, or the exit code cannot be read.
pub fn wait_for_exit(pid: u32, timeout: Duration) -> io::Result<ProcessState> {
    let Some(handle) = open_process(pid, PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION)
    else {
        return status(pid);
    };
    let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: `handle` is open with SYNCHRONIZE access, and closed below.
    let waited = unsafe { WaitForSingleObject(handle, milliseconds) };
    close(handle);
    if waited != WAIT_OBJECT_0 && waited != WAIT_TIMEOUT {
        return Err(io::Error::last_os_error());
    }
    status(pid)
}

/// The processes whose parent is `pid`, with their image names.
///
/// # Errors
///
/// Returns an error if the system's process list cannot be read.
pub fn child_processes(pid: u32) -> io::Result<Vec<ProcessInfo>> {
    // SAFETY: snapshots every process; the handle is closed below.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(io::Error::other)?;
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let mut children = Vec::new();
    // SAFETY: `snapshot` is open and `entry` has its size set.
    let mut has_entry = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while has_entry {
        if entry.th32ParentProcessID == pid {
            children.push(ProcessInfo {
                pid: entry.th32ProcessID,
                image: exe_file_name(&entry.szExeFile),
            });
        }
        // SAFETY: as above.
        has_entry = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    close(snapshot);
    Ok(children)
}

/// Whether process `pid` is in the job of a child [`launch`] started: one
/// of the agent's own launches, or something one of them started.
pub(crate) fn in_launched_job(pid: u32) -> bool {
    let Some(process) = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return false;
    };
    let found = held_in_launched_job(process);
    close(process);
    found
}

/// Whether the process `process`, open with at least limited query access,
/// is in the job of a child [`launch`] started.
fn held_in_launched_job(process: HANDLE) -> bool {
    let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
    launched.values().any(|entry| {
        let mut result = windows::core::BOOL(0);
        // SAFETY: both handles are open for the call; `result` is a local.
        unsafe {
            windows::Win32::System::JobObjects::IsProcessInJob(
                process,
                Some(HANDLE(entry.job.as_raw_handle())),
                &raw mut result,
            )
        }
        .is_ok_and(|()| result.as_bool())
    })
}

/// Ends process `pid` alone, and waits up to `timeout` for it to go, when
/// it is in the job of a child [`launch`] started
/// ([`crate::protocol::Request::EndLaunchedProcess`]): a process the run
/// started, which a window left open at cleanup can name. One in no such
/// job, such as the owner's own Notepad or the desktop's `explorer.exe`,
/// is [`LaunchedProcessEnd::NotLaunched`] and left running. The process is
/// opened once, and that handle is both checked against the jobs and
/// ended, so a pid Windows has given another process since is judged as
/// that process.
///
/// # Errors
///
/// Returns an error if the process exists but cannot be opened, or the
/// termination or the wait fails.
pub fn end_launched_process(pid: u32, timeout: Duration) -> io::Result<LaunchedProcessEnd> {
    // SAFETY: OpenProcess fails safely on an invalid pid; a handle it
    // returns is owned below.
    let opened = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    };
    let process = match opened {
        // SAFETY: the handle was just returned open, and nothing else owns
        // it.
        Ok(handle) => unsafe { OwnedHandle::from_raw_handle(handle.0) },
        // A pid that names no process.
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
            return Ok(LaunchedProcessEnd::Exited);
        }
        Err(error) => {
            return Err(io::Error::other(format!(
                "process {pid} could not be opened to end it: {error}"
            )));
        }
    };
    let handle = HANDLE(process.as_raw_handle());
    if !held_in_launched_job(handle) {
        return Ok(LaunchedProcessEnd::NotLaunched);
    }
    if already_exited(handle) {
        return Ok(LaunchedProcessEnd::Exited);
    }
    // SAFETY: `handle` is open with terminate access until `process` drops.
    if let Err(error) = unsafe { TerminateProcess(handle, 1) }
        && !already_exited(handle)
    {
        return Err(io::Error::other(error));
    }
    Ok(if wait_on(handle, timeout)? {
        LaunchedProcessEnd::Ended
    } else {
        LaunchedProcessEnd::StillRunning
    })
}

/// Ends every child the agent launched that is still running, with
/// everything in its job, waits up to `timeout`, on the job watcher's
/// notifications ([`crate::jobs::wait_until_empty`]), for every process of
/// each job it ended to have exited, so the files they held, such as a
/// staged executable, are free once it returns, and returns how many
/// children were running.
///
/// # Errors
///
/// Returns an error if a job cannot be terminated, or processes of a job
/// it ended are still running once the wait runs out, naming them.
pub fn end_launched(timeout: Duration) -> io::Result<u32> {
    let deadline = Instant::now() + timeout;
    let mut ended = 0u32;
    let mut terminated = Vec::new();
    {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        for (&pid, entry) in launched.iter() {
            if job_has_processes(&entry.job) {
                if !already_exited(HANDLE(entry.child.as_raw_handle())) {
                    ended += 1;
                }
                // SAFETY: the job handle stays open while the lock is held.
                unsafe { TerminateJobObject(HANDLE(entry.job.as_raw_handle()), 1) }
                    .map_err(io::Error::other)?;
                terminated.push(pid);
            }
        }
    }
    let running: Vec<String> = terminated
        .into_iter()
        .filter_map(|pid| {
            wait_until_job_empty(pid, deadline.saturating_duration_since(Instant::now()))
                .err()
                .map(|error| error.to_string())
        })
        .collect();
    if running.is_empty() {
        Ok(ended)
    } else {
        Err(io::Error::other(format!(
            "ended every launched process, but not all had exited within {timeout:?}: {}",
            running.join("; ")
        )))
    }
}

/// Waits up to `timeout` for every process in the job of the launched child
/// `pid` to have exited, on the job watcher's notifications
/// ([`crate::jobs::wait_until_empty`]), and returns every exit in the job.
/// Windows does not guarantee the job's notifications, so a wait that runs
/// out reads the job once more before its processes are reported as still
/// running.
///
/// # Errors
///
/// Returns an error when the agent did not launch `pid`, or when processes
/// are still running in its job once the wait runs out, naming them.
pub fn wait_until_job_empty(pid: u32, timeout: Duration) -> io::Result<Vec<ProcessExit>> {
    let error = match crate::jobs::wait_until_empty(pid, timeout) {
        Ok(exits) => return Ok(exits),
        Err(error) => error,
    };
    let emptied = LAUNCHED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&pid)
        .is_some_and(|entry| !job_has_processes(&entry.job));
    if emptied {
        crate::jobs::exits(pid)
    } else {
        Err(error)
    }
}

/// Held for reading by every test that launches a child, and for writing
/// by the test that ends every launched child, so that test ends no other
/// test's child, and by the test that spawns through the standard library,
/// whose child would inherit another test's inheritable handle.
#[cfg(test)]
pub(crate) static LAUNCHING: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;

    /// The longest a test waits for a child to start or exit.
    const WAIT: Duration = Duration::from_secs(30);

    /// A child that runs until it is ended: PowerShell waiting for an event
    /// that never comes.
    fn long_running() -> u32 {
        launch(
            "powershell",
            &[
                "-NoProfile".to_owned(),
                "-Command".to_owned(),
                "Wait-Event".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns powershell")
        .0
    }

    /// Waits, on the job watcher's notifications, until `met` holds for the
    /// job of the launched child `pid`.
    fn wait_for_job(pid: u32, met: impl Fn(&crate::jobs::JobRecord) -> bool) {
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
            jobs.get(&pid).map(|job| job.exits.clone())
        );
    }

    /// A process ended by the agent, which ends each with exit code 1.
    const KILLED: ProcessState = ProcessState::Exited { exit_code: Some(1) };

    #[test]
    fn launch_status_kill_status_lifecycle() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let pid = long_running();
        assert_eq!(status(pid).expect("queries status"), ProcessState::Running);
        assert_eq!(
            kill(pid, KillReach::Job).expect("kills the process"),
            KillOutcome::Terminated
        );
        assert_eq!(
            wait_for_exit(pid, WAIT).expect("waits"),
            KILLED,
            "the process exits once killed"
        );
        assert_eq!(
            kill(pid, KillReach::Job).expect("kills again"),
            KillOutcome::AlreadyExited
        );
    }

    #[test]
    fn launch_with_stderr_to_captures_the_childs_stderr() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let folder = TempFolder::new("agent-stderr");
        let path = folder.join("capture.txt");
        let path_str = path.to_str().expect("utf8 temp path").to_owned();
        let (pid, _) = launch(
            "cmd",
            &[
                "/c".to_owned(),
                "echo agent stderr capture test 1>&2".to_owned(),
            ],
            None,
            &[],
            Some(&path_str),
            None,
            (false, false, false),
        )
        .expect("spawns cmd with a stderr capture path");
        assert_eq!(
            wait_for_exit(pid, WAIT).expect("waits"),
            ProcessState::Exited { exit_code: Some(0) }
        );
        // Exactly what cmd's echo wrote: the text up to the redirection,
        // with the space before it, and a line break.
        let captured =
            std::fs::read_to_string(&path).expect("reads the captured stderr/stdout file");
        assert_eq!(captured, "agent stderr capture test \r\n");
    }

    #[test]
    fn a_child_launched_with_a_stdin_pipe_reads_what_is_written_to_it() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let folder = TempFolder::new("agent-stdin");
        let path = folder.join("capture.txt");
        let path_str = path.to_str().expect("utf8 temp path").to_owned();
        let (pid, _) = launch(
            "cmd",
            &[
                "/v:on".to_owned(),
                "/c".to_owned(),
                "set /p line=& echo got !line!".to_owned(),
            ],
            None,
            &[],
            Some(&path_str),
            None,
            (false, false, true),
        )
        .expect("spawns cmd with a stdin pipe");
        write_stdin(pid, "piped text\r\n").expect("writes to the child's stdin");
        assert_eq!(
            wait_for_exit(pid, WAIT).expect("waits"),
            ProcessState::Exited { exit_code: Some(0) }
        );
        let captured = std::fs::read_to_string(&path).expect("reads the capture file");
        assert_eq!(captured, "got piped text\r\n");
    }

    /// A child launched with a capture file inherits that file's handle and
    /// no other: a connection the agent closes is closed, though its
    /// socket's handle was inheritable when the child was launched, as
    /// `TcpStream::try_clone` makes a socket's handles, and the peer reads
    /// the end of the stream while the child still runs. A child that
    /// inherited the handle held the connection open, and reset it when it
    /// exited.
    #[test]
    fn a_child_with_a_capture_file_inherits_no_other_handle() {
        use std::io::Read as _;
        use std::os::windows::io::AsRawSocket as _;

        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds a port");
        let mut client =
            std::net::TcpStream::connect(listener.local_addr().expect("has an address"))
                .expect("connects");
        let (accepted, _) = listener.accept().expect("accepts the connection");
        let socket = HANDLE(
            usize::try_from(accepted.as_raw_socket()).expect("a handle fits a pointer")
                as *mut std::ffi::c_void,
        );
        // SAFETY: the socket is open; only its inheritance flag changes.
        unsafe { SetHandleInformation(socket, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
            .expect("makes the socket's handle inheritable");
        let folder = TempFolder::new("agent-inherit");
        let path = folder.join("capture.txt");
        let path_str = path.to_str().expect("utf8 temp path").to_owned();
        let (pid, _) = launch(
            "powershell",
            &[
                "-NoProfile".to_owned(),
                "-Command".to_owned(),
                "Wait-Event".to_owned(),
            ],
            None,
            &[],
            Some(&path_str),
            None,
            (false, false, false),
        )
        .expect("spawns powershell with a capture file");
        drop(accepted);
        client
            .set_read_timeout(Some(WAIT))
            .expect("bounds the read");
        let read = client.read(&mut [0u8; 1]).map_err(|error| error.kind());
        assert_eq!(
            kill(pid, KillReach::Job).expect("kills the child"),
            KillOutcome::Terminated
        );
        assert_eq!(wait_for_exit(pid, WAIT).expect("waits"), KILLED);
        drop(folder);
        assert_eq!(
            read,
            Ok(0),
            "the peer reads the end of the stream while the child runs"
        );
    }

    /// Killed alone, a launch's process ends and what it started runs on
    /// in its job, which a kill of the job then ends.
    #[test]
    fn a_kill_of_the_process_alone_leaves_its_job_running() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        // ping in a hidden console of its own, so that its parent's end
        // closes no console it shares.
        let (pid, _) = launch(
            "powershell",
            &[
                "-NoProfile".to_owned(),
                "-Command".to_owned(),
                "Start-Process ping -ArgumentList '-n','60','127.0.0.1' -WindowStyle Hidden; Wait-Event".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns powershell");
        let ping = crate::jobs::wait_for_joined(pid, "PING.EXE", &[], WAIT).expect("ping starts");
        assert_eq!(
            kill(pid, KillReach::ProcessAlone).expect("kills powershell"),
            KillOutcome::Terminated
        );
        assert_eq!(wait_for_exit(pid, WAIT).expect("waits"), KILLED);
        assert_eq!(
            wait_for_exit(ping, Duration::ZERO).expect("reads ping"),
            ProcessState::Running,
            "ping runs on in the job"
        );
        assert_eq!(
            kill(pid, KillReach::Job).expect("ends the job"),
            KillOutcome::AlreadyExited
        );
        let exits = wait_until_job_empty(pid, WAIT).expect("the job empties");
        assert!(exits.iter().any(|exit| exit.pid == ping), "{exits:?}");
    }

    #[test]
    fn reports_the_exit_code_of_a_launched_child_after_it_exited() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let (pid, _) = launch(
            "cmd",
            &["/C".to_owned(), "exit 3".to_owned()],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns cmd");
        assert_eq!(
            wait_for_exit(pid, WAIT).expect("waits"),
            ProcessState::Exited { exit_code: Some(3) }
        );
    }

    #[test]
    fn killing_a_launched_child_ends_what_it_started_and_the_job_records_both_exits() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let (pid, _) = launch(
            "cmd",
            &[
                "/C".to_owned(),
                "powershell -NoProfile -Command Wait-Event".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns cmd");
        // cmd, the console host of the window-less console it was started
        // with, and PowerShell.
        wait_for_job(pid, |job| job.running.len() == 3);
        let grandchild = child_processes(pid)
            .expect("lists children")
            .into_iter()
            .find(|child| child.image.eq_ignore_ascii_case("powershell.exe"))
            .map(|child| child.pid)
            .expect("cmd started powershell");
        assert_eq!(
            kill(pid, KillReach::Job).expect("kills"),
            KillOutcome::Terminated
        );
        assert_eq!(wait_for_exit(grandchild, WAIT).expect("waits"), KILLED);
        wait_for_job(pid, |job| job.exits.len() == 3);
        let exits = crate::jobs::exits(pid).expect("the job is known");
        let mut images: Vec<&str> = exits.iter().map(|exit| exit.image.as_str()).collect();
        images.sort_unstable();
        assert_eq!(images, ["cmd.exe", "conhost.exe", "powershell.exe"]);
        assert!(
            exits
                .iter()
                .all(|exit| exit.exit_code == Some(1) && !exit.abnormal)
        );
    }

    #[test]
    fn ending_the_launched_children_ends_one_still_running() {
        let _launching = crate::process::LAUNCHING
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let pid = long_running();
        assert!(end_launched(WAIT).expect("ends") >= 1);
        // Read at once: the call returns only once the child has exited.
        assert_eq!(status(pid).expect("reads"), KILLED);
    }

    #[test]
    fn ending_a_launch_still_running_ends_it_through_its_own_handles() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let pid = long_running();
        assert_eq!(
            end_launch(pid, Duration::ZERO, WAIT).expect("ends"),
            LaunchEnd::Ended
        );
        assert_eq!(status(pid).expect("reads"), KILLED);
    }

    #[test]
    fn ending_a_launch_that_exited_ends_what_it_left_in_its_job() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        // cmd starts PowerShell in the background and exits, as the
        // System32 Notepad starts the packaged one and exits.
        let (pid, _) = launch(
            "cmd",
            &[
                "/C".to_owned(),
                "start /b powershell -NoProfile -Command Wait-Event".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns cmd");
        wait_for_job(pid, |job| {
            job.exits.iter().any(|exit| exit.image == "cmd.exe")
                && job
                    .running
                    .values()
                    .any(|(_, image)| image == "powershell.exe")
        });
        assert_eq!(
            end_launch(pid, Duration::ZERO, WAIT).expect("ends"),
            LaunchEnd::Ended
        );
        wait_for_job(pid, |job| job.running.is_empty());
    }

    /// A launch whose program has exited, but whose job still holds what it
    /// started for a moment, as a console program's console host outlives
    /// it, is waited for at its cleanup and has exited, not been ended. cmd
    /// starts PowerShell in the background and exits; PowerShell exits once
    /// it reads a line of the standard input it shares with cmd, which the
    /// test writes just before the cleanup.
    #[test]
    fn ending_a_launch_waits_for_what_it_left_in_its_job_to_exit() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let (pid, _) = launch(
            "cmd",
            &[
                "/C".to_owned(),
                "start /b powershell -NoProfile -Command [Console]::In.ReadLine()".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, true),
        )
        .expect("spawns cmd");
        wait_for_job(pid, |job| {
            job.exits.iter().any(|exit| exit.image == "cmd.exe")
                && job
                    .running
                    .values()
                    .any(|(_, image)| image == "powershell.exe")
        });
        write_stdin(pid, "done\r\n").expect("writes to PowerShell's stdin");
        assert_eq!(
            end_launch(pid, WAIT, WAIT).expect("ends"),
            LaunchEnd::Exited
        );
    }

    #[test]
    fn ending_a_pid_the_agent_did_not_launch_leaves_it_running() {
        // This test's own process: running, and never launched by the agent.
        let pid = std::process::id();
        assert_eq!(
            end_launch(pid, Duration::ZERO, WAIT).expect("answers"),
            LaunchEnd::Exited
        );
        assert_eq!(status(pid).expect("reads"), ProcessState::Running);
    }

    #[test]
    fn a_process_in_a_launched_job_is_ended_alone() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        // A PowerShell that starts another and then waits forever itself,
        // so it outlives its child whenever that ends; `cmd /C` would exit
        // with its child, and the check below would race that exit.
        let (pid, _) = launch(
            "powershell",
            &[
                "-NoProfile".to_owned(),
                "-Command".to_owned(),
                "Start-Process -NoNewWindow powershell -ArgumentList '-NoProfile','-Command','Wait-Event'; Wait-Event".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns powershell");
        // The PowerShell launched, its console host, and its child.
        wait_for_job(pid, |job| job.running.len() == 3);
        let grandchild = child_processes(pid)
            .expect("lists children")
            .into_iter()
            .find(|child| child.image.eq_ignore_ascii_case("powershell.exe"))
            .map(|child| child.pid)
            .expect("the launch started powershell");
        assert_eq!(
            end_launched_process(grandchild, WAIT).expect("ends"),
            LaunchedProcessEnd::Ended
        );
        assert!(matches!(
            status(grandchild).expect("reads"),
            ProcessState::Exited { .. }
        ));
        // The launch itself is not ended with it.
        assert_eq!(status(pid).expect("reads"), ProcessState::Running);
        assert_eq!(
            kill(pid, KillReach::Job).expect("kills"),
            KillOutcome::Terminated
        );
    }

    #[test]
    fn a_process_the_agent_did_not_launch_is_not_ended() {
        // Alone, since the standard library's spawn passes on every
        // inheritable handle, such as the socket of the test that checks a
        // capture file's child inherits none, which then fails.
        let _launching = crate::process::LAUNCHING
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        // Started by the test, outside every job the agent made.
        let mut own = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Wait-Event"])
            .spawn()
            .expect("spawns powershell");
        assert_eq!(
            end_launched_process(own.id(), WAIT).expect("answers"),
            LaunchedProcessEnd::NotLaunched
        );
        assert_eq!(own.try_wait().expect("reads"), None);
        own.kill().expect("the test ends its own process");
        own.wait().expect("waits");
    }

    #[test]
    fn arguments_are_quoted_by_the_c_runtime_s_rules() {
        let args = [
            "plain",
            "",
            "two words",
            r#"say "hi""#,
            r"C:\dir with space\",
            r"a\b",
        ]
        .map(str::to_owned);
        assert_eq!(
            command_line(r"C:\Program Files\x.exe", &args),
            r#""C:\Program Files\x.exe" plain "" "two words" "say \"hi\"" "C:\dir with space\\" a\b"#
        );
    }

    #[test]
    fn status_of_a_pid_that_never_existed_reports_exited() {
        let state = status(0xFFFF_FFF0).expect("querying an invalid pid is not an error");
        assert_eq!(state, ProcessState::Exited { exit_code: None });
    }

    #[test]
    fn kill_of_a_pid_that_never_existed_is_already_exited() {
        let outcome =
            kill(0xFFFF_FFF0, KillReach::Job).expect("killing an invalid pid is not an error");
        assert_eq!(outcome, KillOutcome::AlreadyExited);
    }
}
