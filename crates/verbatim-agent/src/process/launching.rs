//! Launching a process in a job of its own, with its handles, its command line
//! and its environment.

use std::collections::BTreeMap;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::PoisonError;
use std::time::Instant;

use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTF_USESHOWWINDOW,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{PCWSTR, PWSTR};

use super::{
    FINISHED_KEPT, LAUNCHED, Launched, already_exited, assign_to_job, console_window, create_job,
    job_has_processes, resume,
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
/// [`write_stdin`](super::write_stdin); otherwise it has none.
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

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;
    use crate::process::ending::kill;
    use crate::process::tests::{KILLED, WAIT};
    use crate::process::{wait_for_exit, write_stdin};
    use crate::protocol::{KillOutcome, KillReach, ProcessState};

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
}
