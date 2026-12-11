//! Contained child processes: what Core launches outposts, the focus
//! listener, and synthesizer hosts with (`books/dev/src/explanation/architecture.md`, "The processes and what each owns").
//!
//! A child is created inside a kill-on-close job object
//! (`PROC_THREAD_ATTRIBUTE_JOB_LIST`), so it is contained from its first
//! instruction, and dies when Core's job handle closes, whatever ends Core;
//! in a build instrumented for coverage it ends instead when its pipes
//! close, so it writes its profile (`books/dev/src/how-to/coverage.md`).
//! Creation and containment are one step: a Core that dies while
//! launching a child cannot leave it outside a job, running or suspended.
//! It talks to Core over two pipes the caller makes, typically with
//! [`overlapped::pipe`], whose child ends it inherits; it inherits exactly
//! those and its log file, never another child's handles, so two launches
//! running at once cannot keep each other's pipes open. Those handles are
//! made non-inheritable and are inheritable only for the duration of the
//! `CreateProcessW` call that launches the child, so another process
//! creation elsewhere in Core that inherits every inheritable handle can
//! pick them up only if it runs at that same moment; Core creates
//! processes only through this module today, every one with a handle list.
//! The child makes its copies non-inheritable as it takes them
//! ([`inherited_pipe_handles`]), so no process it creates can hold its
//! pipes open after it exits either. Each child's
//! standard output and error go to a log file named for it in this
//! launch's log directory.
//!
//! The [`session`] module reads the calling process's own session, which
//! Verbatim and the test agent check before starting.
//!
//! What every end of Core's children shares lives here too: the message
//! layer over the transport ([`message`]), the launch arguments
//! ([`arguments`]), the processes held open by handle ([`held`]), a
//! child's start and end ([`child`]), and the alarm a thread waits on
//! ([`alarm`]).

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it
// (`docs/design/lints-and-unsafe.md`, section 5).
#![allow(unsafe_code)]

pub mod alarm;
pub mod arguments;
pub mod child;
pub mod clock;
pub mod event;
pub mod guardian;
pub mod held;
pub mod held_slot;
pub mod instance;
pub mod link;
pub mod log;
pub mod message;
pub mod overlapped;
pub mod port_queue;
pub mod recording;
pub mod scheduling;
pub mod session;
pub mod transport;

use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::{fs, io};

use windows::Win32::Foundation::{
    GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, INVALID_HANDLE_VALUE,
    SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_TYPE_PIPE, GetFileType, OPEN_ALWAYS,
};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use verbatim_win32::process::{Exit, QueryHandle};
use verbatim_win32::threads::MayBlock;

// Every target Verbatim builds for has a `usize` at least as wide as a
// `u32`, which `usize_from` relies on.
const _: () = assert!(usize::BITS >= u32::BITS);

/// A `u32` from Windows (a byte count, a size or an attribute number) as a
/// `usize`, which holds every `u32` on the targets Verbatim builds for (a
/// compile-time check above); saturating at `usize::MAX` on any other.
pub(crate) fn usize_from(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// What to launch.
pub struct ChildSpec<'a> {
    /// The executable.
    pub exe: &'a Path,
    /// The command-line arguments, given the raw values of the child's two
    /// inherited pipe handles: the one it reads commands from, then the one
    /// it writes messages to.
    pub arguments: &'a dyn Fn(usize, usize) -> OsString,
    /// Names the child's log file, `<log_stem>.log`, in
    /// [`launch_log_dir`].
    pub log_stem: &'a str,
    /// A memory limit for the child; past it its allocations fail.
    pub memory_cap: Option<usize>,
}

/// The exit code a child is given when [`Contained::kill`] ends it: the
/// ASCII letters "KILL" read as a number, so a process ended this way is
/// told apart from one that exited on its own (0) or crashed (an
/// exception code such as `0xC0000005`).
pub const KILLED_EXIT_CODE: u32 = 0x4B49_4C4C;

/// How [`Contained::wait`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The process exited.
    Exited,
    /// The time ran out with the process still running.
    TimedOut,
}

/// A launched child: its job, which kills it when dropped.
pub struct Contained {
    /// Held so the kernel kills the process when this handle closes. Every
    /// ending, for any reason, closes it.
    pub job: OwnedHandle,
    /// The process handle; closing it only releases this reference.
    pub process: QueryHandle,
    /// The process's own id, for logs.
    pub pid: u32,
    /// Whether dropping this value terminates the job, in a build
    /// instrumented for coverage: cleared by
    /// [`Contained::end_when_pipes_close`].
    #[cfg(coverage)]
    kill_on_drop: bool,
}

/// What reading a process's exit gave, by the one rule for "ended"
/// (`verbatim_win32::process::Exit`): a wait of zero on its handle, and its
/// exit code only once that is signalled.
#[derive(Debug)]
pub enum ExitRead {
    /// It runs.
    Running,
    /// It exited with this code.
    Exited(u32),
    /// It has exited, but its code could not be read.
    Unread(io::Error),
    /// The wait failed, which says nothing of whether it runs: each reader
    /// says what that leaves known.
    WaitFailed(io::Error),
}

impl ExitRead {
    /// What `process`, held open, says of its exit.
    #[must_use]
    pub fn of(process: &QueryHandle) -> Self {
        match verbatim_win32::process::exit(process) {
            Exit::Runs => Self::Running,
            Exit::Exited(code) => Self::Exited(code),
            Exit::CodeUnread(code) => Self::Unread(hresult_error(code)),
            Exit::WaitFailed(code) => Self::WaitFailed(hresult_error(code)),
        }
    }
}

/// The error an `HRESULT` names.
fn hresult_error(code: i32) -> io::Error {
    io::Error::other(windows::core::Error::from(windows::core::HRESULT(code)))
}

impl Contained {
    /// Whether the process is known to have exited, by whatever means. A
    /// process that is being ended counts as exited only once the system
    /// has finished ending it; one whose wait fails is not known to have
    /// exited, and its wait for its exit says so.
    #[must_use]
    pub fn has_exited(&self) -> bool {
        verbatim_win32::process::exit(&self.process).ended()
    }

    /// Waits up to `timeout` for the process to exit, and says whether it
    /// has: false when the time ran out or the wait failed.
    #[must_use]
    pub fn wait_for_exit(&self, timeout: std::time::Duration) -> bool {
        matches!(self.wait(timeout), Ok(Waited::Exited))
    }

    /// Waits up to `timeout` for the process to exit, and says how the wait
    /// ended.
    ///
    /// # Errors
    ///
    /// Returns the error when the wait itself fails.
    pub fn wait(&self, timeout: std::time::Duration) -> io::Result<Waited> {
        let milliseconds = overlapped::wait_milliseconds(timeout);
        // SAFETY: the process handle this value owns, open for its life.
        let state =
            unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), milliseconds) };
        if state == WAIT_OBJECT_0 {
            Ok(Waited::Exited)
        } else if state == WAIT_TIMEOUT {
            Ok(Waited::TimedOut)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Whether the process has exited, and with what code ([`ExitRead`]).
    #[must_use]
    pub fn exit(&self) -> ExitRead {
        ExitRead::of(&self.process)
    }

    /// Ends every process in the child's job with [`KILLED_EXIT_CODE`],
    /// and waits for the system to finish ending the child, so the kill is
    /// over when this returns. Dropping a `Contained` kills it too, but
    /// with whatever exit code the system gives a job closed under it; a
    /// kill made on purpose says so in the exit code. The wait has no
    /// bound, so it is made only on a thread where blocking is allowed.
    ///
    /// # Errors
    ///
    /// Returns the error if the job cannot be terminated.
    pub fn kill(&self, _: &MayBlock) -> io::Result<()> {
        // SAFETY: the job handle this value owns, open for its life.
        unsafe { TerminateJobObject(HANDLE(self.job.as_raw_handle()), KILLED_EXIT_CODE) }
            .map_err(io::Error::other)?;
        // SAFETY: as in `wait_for_exit`; the process ends promptly once
        // its job is terminated.
        let _ = unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), u32::MAX) };
        Ok(())
    }

    /// Lets the child go as its pipes close, for a child that exits by
    /// itself once its command pipe closes, such as a synthesizer host. In
    /// a build instrumented for coverage nothing kills it, so it exits on
    /// its own once the caller has closed its ends of the pipes, and writes
    /// its profile (`books/dev/src/how-to/coverage.md`); its ending follows the
    /// pipes' closing whatever the timing, since nothing else ends it. In
    /// every other build this is a drop, which kills it.
    pub fn end_when_pipes_close(self) {
        #[cfg(coverage)]
        {
            let mut this = self;
            this.kill_on_drop = false;
        }
    }
}

/// In a build instrumented for coverage, whose jobs do not kill on close
/// ([`create_job`]), a drop ends the child as closing the job does in
/// every other build, with exit code 0, the code the system gives a
/// process ended by closing its kill-on-close job, so a drop is not
/// reported as a [`Contained::kill`]; but not after
/// [`Contained::end_when_pipes_close`].
#[cfg(coverage)]
impl Drop for Contained {
    fn drop(&mut self) {
        if !self.kill_on_drop {
            return;
        }
        // SAFETY: the job handle this value owns, open until this returns.
        let _ = unsafe { TerminateJobObject(HANDLE(self.job.as_raw_handle()), 0) };
    }
}

/// The child's ends of two pipes the caller made, for
/// [`launch_with_ends`]: typically the other ends of
/// [`overlapped::pipe`]s, whose Verbatim ends the caller keeps.
pub struct ChildEnds {
    /// The end the child reads commands from.
    pub commands: OwnedHandle,
    /// The end the child writes messages to.
    pub messages: OwnedHandle,
}

/// Launches a contained child as `spec` describes, over pipes the caller
/// made: the child inherits `ends`, and the caller keeps its own ends of
/// those pipes, overlapped or synchronous as it made them. The ends are
/// closed here once the child has inherited them, whether or not the spawn
/// succeeded, so the child's exit is seen as the end of the stream on the
/// caller's end.
///
/// # Errors
///
/// Returns the error of whichever step failed: creating the job or
/// spawning the process.
pub fn launch_with_ends(spec: &ChildSpec<'_>, ends: ChildEnds) -> io::Result<Contained> {
    let (job, process, pid) = launch_in_job(spec, ends, JobEnd::KillOnClose)?;
    Ok(Contained {
        job,
        process,
        pid,
        #[cfg(coverage)]
        kill_on_drop: true,
    })
}

/// A child launched by [`launch_kept`]: its job, which does not kill on
/// close, and its process. Dropping it lets the child run; its owner ends
/// it with [`Kept::terminate`].
#[derive(Debug)]
pub struct Kept {
    /// The child's job, holding its memory cap.
    pub job: OwnedHandle,
    /// The process handle, with every access its creator has.
    pub process: QueryHandle,
    /// The process's id.
    pub pid: u32,
}

impl Kept {
    /// Ends every process in the child's job with `code`, without waiting
    /// for them to end.
    ///
    /// # Errors
    ///
    /// Returns the error if the job cannot be terminated.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        // SAFETY: the job handle this value owns, open for its life.
        unsafe { TerminateJobObject(HANDLE(self.job.as_raw_handle()), code) }
            .map_err(io::Error::other)
    }

    /// The process's creation time, which with its id keys it in a
    /// recording (`docs/design/recording.md`, section 7.3).
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn created(&self) -> io::Result<u64> {
        guardian::job::created_of(&self.process)
    }
}

/// Launches a child as [`launch_with_ends`] does, but in a job that does
/// not kill on close, so that the child outlives the handles its launcher
/// holds: Core's shell ends a child by closing its pipe, or by
/// [`Kept::terminate`] (`docs/design/protocol.md`, change 1).
///
/// # Errors
///
/// Returns the error of whichever step failed: creating the job or
/// spawning the process.
pub fn launch_kept(spec: &ChildSpec<'_>, ends: ChildEnds) -> io::Result<Kept> {
    let (job, process, pid) = launch_in_job(spec, ends, JobEnd::Kept)?;
    Ok(Kept { job, process, pid })
}

/// What closing a child's job does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobEnd {
    /// Kills the child.
    KillOnClose,
    /// Leaves it running.
    Kept,
    /// Kills every process of a generation, and lets a process break away
    /// only when it asks to: the guardian's snapshot of Core asks, so that
    /// its clone of Core's address space is no process of the generation
    /// (`docs/design/guardian.md`, section 9).
    Generation,
}

/// Launches `spec` over `ends` in a job of its own, and returns the job,
/// the process and its id.
fn launch_in_job(
    spec: &ChildSpec<'_>,
    ends: ChildEnds,
    end: JobEnd,
) -> io::Result<(OwnedHandle, QueryHandle, u32)> {
    let child_in = HANDLE(ends.commands.into_raw_handle());
    let child_out = HANDLE(ends.messages.into_raw_handle());
    match create_job(spec.memory_cap, end) {
        Ok(job) => spawn_contained(spec, job, [child_in, child_out])
            .map(|(job, process, pid)| (job, QueryHandle::from(process), pid)),
        Err(error) => {
            close_handle(child_in);
            close_handle(child_out);
            Err(error)
        }
    }
}

/// Spawns `spec`'s executable in `job`, inheriting `pipe_ends` (the end it
/// reads commands from, then the end it writes messages to), which are
/// closed here whatever the outcome.
fn spawn_contained(
    spec: &ChildSpec<'_>,
    job: OwnedHandle,
    pipe_ends: [HANDLE; 2],
) -> io::Result<(OwnedHandle, OwnedHandle, u32)> {
    let [child_in, child_out] = pipe_ends;
    let arguments = (spec.arguments)(
        child_in.0.expose_provenance(),
        child_out.0.expose_provenance(),
    );
    let command_line = command_line(spec.exe, &arguments);
    // Best-effort: a failed log open leaves the child unredirected, never
    // unspawned.
    let log = child_log_handle(spec.exe, spec.log_stem);
    let spawned = spawn_in_job(&command_line, &job, pipe_ends, log);
    if let Some(log) = log {
        // The child inherited its own copy; drop ours whether or not the
        // spawn succeeded.
        close_handle(log);
    }
    // The child has inherited its pipe ends; close ours so end of stream is
    // seen when it exits.
    close_handle(child_in);
    close_handle(child_out);
    let spawned = spawned?;
    // SAFETY: `spawned.process` is a valid process handle we now own.
    let process = unsafe { OwnedHandle::from_raw_handle(spawned.process.0) };
    Ok((job, process, spawned.pid))
}

/// Marks `handles` inheritable, or not.
fn set_inheritable(handles: &[HANDLE], inheritable: bool) -> io::Result<()> {
    let flags = if inheritable {
        HANDLE_FLAG_INHERIT
    } else {
        HANDLE_FLAGS(0)
    };
    for &handle in handles {
        // SAFETY: each handle is a valid handle this process owns; the call
        // changes only its inherit flag.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, flags) }.map_err(to_io)?;
    }
    Ok(())
}

/// A job that ends every process in it once its handle closes: the
/// recording process's for its ffmpeg, so that ffmpeg never outlives it
/// (`docs/design/recording.md`, section 7.3).
#[derive(Debug)]
pub struct KillOnClose(OwnedHandle);

impl KillOnClose {
    /// A new job.
    ///
    /// # Errors
    ///
    /// The job could not be made.
    pub fn new() -> io::Result<Self> {
        create_job(None, JobEnd::KillOnClose).map(Self)
    }

    /// Puts `child` in the job, which a child that starts no process of
    /// its own needs no suspended start for.
    ///
    /// # Errors
    ///
    /// The assignment failed.
    pub fn assign(&self, child: &std::process::Child) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle as _;
        let process = HANDLE(child.as_raw_handle());
        // SAFETY: the job this value owns and the child's live process
        // handle, both open for the call.
        unsafe {
            windows::Win32::System::JobObjects::AssignProcessToJobObject(
                HANDLE(self.0.as_raw_handle()),
                process,
            )
        }
        .map_err(to_io)
    }
}

/// Creates a job object that kills on close or not, as `end` says, and,
/// when given, a per-process memory cap.
fn create_job(memory_cap: Option<usize>, end: JobEnd) -> io::Result<OwnedHandle> {
    // SAFETY: CreateJobObjectW with null attributes and name creates an
    // unnamed job; the returned handle is validated before use.
    let job = unsafe { CreateJobObjectW(None, PWSTR::null()).map_err(to_io)? };
    if job.is_invalid() {
        return Err(io::Error::other(
            "CreateJobObjectW returned an invalid handle",
        ));
    }
    // SAFETY: `job` is a valid job handle we now own; owned from here, it
    // is closed on every path below.
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // In a build instrumented for coverage a closed job kills nothing, so
    // the children Verbatim leaves running as it exits end when their
    // pipes close, and write their profiles (`books/dev/src/how-to/coverage.md`);
    // every drop of a `Contained` still ends its child.
    let kill = if cfg!(coverage) {
        JOB_OBJECT_LIMIT(0)
    } else {
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    };
    limits.BasicLimitInformation.LimitFlags = match end {
        JobEnd::Kept => JOB_OBJECT_LIMIT(0),
        JobEnd::KillOnClose => kill,
        JobEnd::Generation => kill | JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    };
    if let Some(cap) = memory_cap {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.ProcessMemoryLimit = cap;
    }
    // SAFETY: `limits` is a correctly sized JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    // matching the information class.
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle().cast::<c_void>()),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(0),
        )
        .map_err(to_io)?;
    }
    Ok(job)
}

/// The command line that starts `exe` with `arguments`: the executable
/// quoted, then the arguments as given, each already quoted
/// ([`arguments::quote`]).
#[must_use]
pub fn command_line(exe: &Path, arguments: &OsStr) -> OsString {
    let mut line = arguments::quote(exe.as_os_str());
    line.push(" ");
    line.push(arguments);
    line
}

/// The handle and id a spawned process yields.
struct Spawned {
    process: HANDLE,
    pid: u32,
}

/// Creates the child inside `job`. The child inherits only the handles
/// named in a `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`:
/// its two pipe ends, `pipe_ends`, and,
/// when `log` is `Some`, the log file its standard output and error are
/// redirected to (its standard input too, harmlessly — a child reads its
/// command pipe, never stdin).
fn spawn_in_job(
    command_line: &OsStr,
    job: &OwnedHandle,
    pipe_ends: [HANDLE; 2],
    log: Option<HANDLE>,
) -> io::Result<Spawned> {
    let mut inherited = pipe_ends.to_vec();
    inherited.extend(log);
    spawn_listed(
        command_line,
        Some(job),
        &inherited,
        log.map(|log| [log; 3]),
        CREATE_NO_WINDOW,
    )
}

/// Creates a process from `command_line` inside `job`, or, given none, in
/// the jobs this process is in alone, inheriting exactly `inherited`,
/// which are made inheritable for the `CreateProcessW` call alone, with
/// `standard` as its standard input, output and error when given (each of
/// them among `inherited`), and `flags`.
fn spawn_listed(
    command_line: &OsStr,
    job: Option<&OwnedHandle>,
    inherited: &[HANDLE],
    standard: Option<[HANDLE; 3]>,
    flags: PROCESS_CREATION_FLAGS,
) -> io::Result<Spawned> {
    let mut command: Vec<u16> = command_line
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let inherited = inherited.to_vec();
    let jobs: Vec<HANDLE> = job
        .map(|job| HANDLE(job.as_raw_handle().cast::<c_void>()))
        .into_iter()
        .collect();

    // Size, allocate, and fill the attribute list naming the inherited
    // handles.
    let mut size = 0usize;
    // SAFETY: the first call only reports the size needed; its failure with
    // "insufficient buffer" is expected.
    unsafe {
        let _ = InitializeProcThreadAttributeList(None, 2, None, &raw mut size);
    }
    // The list holds pointer-sized fields, so its buffer is allocated in
    // `usize`s, which aligns it for them.
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let attributes = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    // SAFETY: `buffer` is at least `size` bytes, as the first call asked
    // for, aligned for a pointer, and outlives every use of `attributes`
    // below, which ends with the delete.
    unsafe {
        InitializeProcThreadAttributeList(Some(attributes), 2, None, &raw mut size)
            .map_err(to_io)?;
    }
    let result = (|| {
        // SAFETY: `attributes` is initialized; `inherited` outlives the
        // CreateProcessW call that reads it, and its size is given.
        unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                usize_from(PROC_THREAD_ATTRIBUTE_HANDLE_LIST),
                Some(inherited.as_ptr().cast()),
                size_of_val(inherited.as_slice()),
                None,
                None,
            )
        }
        .map_err(to_io)?;
        if !jobs.is_empty() {
            // SAFETY: as above, for `jobs`, one handle.
            unsafe {
                UpdateProcThreadAttribute(
                    attributes,
                    0,
                    usize_from(PROC_THREAD_ATTRIBUTE_JOB_LIST),
                    Some(jobs.as_ptr().cast()),
                    size_of_val(jobs.as_slice()),
                    None,
                    None,
                )
            }
            .map_err(to_io)?;
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(0);
        startup.lpAttributeList = attributes;
        if let Some([input, output, error]) = standard {
            startup.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = input;
            startup.StartupInfo.hStdOutput = output;
            startup.StartupInfo.hStdError = error;
        }
        let mut info = PROCESS_INFORMATION::default();
        // The handle list names only inheritable handles, so the child's
        // handles are inheritable for this call alone.
        if let Err(error) = set_inheritable(&inherited, true) {
            let _ = set_inheritable(&inherited, false);
            return Err(error);
        }
        // SAFETY: `command` is a NUL-terminated writable UTF-16 buffer; the
        // startup information is correctly sized and carries the attribute
        // list; bInheritHandles is true, restricted by that list.
        let created = unsafe {
            CreateProcessW(
                None,
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                true,
                flags | EXTENDED_STARTUPINFO_PRESENT,
                None,
                None,
                (&raw const startup).cast(),
                &raw mut info,
            )
        };
        // Best effort: the caller closes these handles next anyway.
        let _ = set_inheritable(&inherited, false);
        created.map_err(to_io)?;
        close_handle(info.hThread);
        Ok(Spawned {
            process: info.hProcess,
            pid: info.dwProcessId,
        })
    })();
    // SAFETY: `attributes` was initialized above (a failed initialization
    // returned before here) and is no longer used.
    unsafe {
        DeleteProcThreadAttributeList(attributes);
    }
    result
}

/// Closes a raw handle we own, ignoring invalid ones.
fn close_handle(handle: HANDLE) {
    if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
        return;
    }
    // SAFETY: `handle` is a valid handle we own and are done with.
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(handle);
    }
}

/// How many Verbatim launches keep their log directories: this one and the
/// newest earlier ones.
const KEPT_LAUNCH_LOGS: usize = 10;

/// The directory this Verbatim launch's child logs go to:
/// `logs\<Verbatim's pid>` next to the executables in `exe_dir`. One
/// directory per launch, so the end-to-end harness collects exactly one
/// launch's logs and a reused application pid never appends to an older
/// application's log. A later Verbatim that reuses this pid finds no writer
/// left in the directory, because every child sits in a kill-on-close job
/// and dies with the Verbatim that started it.
#[must_use]
pub fn launch_log_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join("logs").join(std::process::id().to_string())
}

/// Prepares this launch's log directory, best effort, as
/// [`make_launch_logs`] does, warning when it could not be made.
pub fn prepare_launch_logs(exe_dir: &Path) {
    if let Err(error) = make_launch_logs(exe_dir) {
        tracing::warn!(%error, "could not create this launch's log directory");
    }
}

/// Makes this launch's log directory, [`launch_log_dir`]: empties it if an
/// earlier process with the same pid left one, and removes all but the
/// newest [`KEPT_LAUNCH_LOGS`] launch directories (by the time a file was
/// last created in each), along with any log the earlier layout left
/// directly in `logs`. Removal is partial for a launch that is still
/// running: the log files its processes hold open stay, and a later launch
/// removes them.
///
/// # Errors
///
/// The error of a directory that could not be created; a failed removal
/// is passed over.
pub fn make_launch_logs(exe_dir: &Path) -> std::io::Result<PathBuf> {
    let own = launch_log_dir(exe_dir);
    let _ = fs::remove_dir_all(&own);
    fs::create_dir_all(&own)?;
    let Ok(entries) = fs::read_dir(exe_dir.join("logs")) else {
        return Ok(own);
    };
    let mut launches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path != own {
                let modified = entry.metadata().and_then(|metadata| metadata.modified());
                launches.push((modified.ok(), path));
            }
        } else if path.extension().is_some_and(|extension| extension == "log") {
            let _ = fs::remove_file(&path);
        }
    }
    launches.sort_by_key(|launch| std::cmp::Reverse(launch.0));
    for (_, path) in launches.into_iter().skip(KEPT_LAUNCH_LOGS - 1) {
        let _ = fs::remove_dir_all(path);
    }
    Ok(own)
}

/// Opens (creating if needed) the log file a spawned child's output is
/// redirected into, returning an append-mode handle, not yet inheritable,
/// or `None`
/// if the logs directory or file could not be created, since logging is
/// diagnostics and must never fail a spawn. `file_stem` names the file
/// inside this launch's log folder ([`log::launch_folder`]): the one the
/// guardian made, none when it could not, and for a process with no
/// guardian [`launch_log_dir`], where the end-to-end harness reads it.
/// Append mode so a crashed child's log and its replacement's both survive
/// in one file.
fn child_log_handle(exe_path: &Path, file_stem: &str) -> Option<HANDLE> {
    let dir = log::launch_folder(exe_path.parent()?)?;
    if let Err(error) = std::fs::create_dir_all(&dir) {
        tracing::warn!(%error, "could not create the child logs directory");
        return None;
    }
    let path = dir.join(format!("{file_stem}.log"));
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is a NUL-terminated path alive across the call; no
    // security attributes, so the handle is not inheritable; append-mode
    // writes are atomic at end of file, so concurrent writers do not
    // interleave.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_APPEND_DATA.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    match handle {
        Ok(handle) if !handle.is_invalid() => Some(handle),
        Ok(handle) => {
            close_handle(handle);
            None
        }
        Err(error) => {
            tracing::warn!(%error, "could not open a child log file");
            None
        }
    }
}

/// The values of the two pipe ends a reader inherited, as the parse of its
/// launch line names them (`arguments::rewrite`): neither `Clone` nor
/// `Copy`, and made only by that parse, so a value is taken by
/// [`take_inherited_pipes`] once, and the type, not a flag, keeps each
/// handle to one owner.
#[derive(Debug, PartialEq, Eq)]
pub struct InheritedPipes {
    /// The values, as the line named them.
    named: arguments::Pipes,
}

impl InheritedPipes {
    /// The pipes the parse of a reader's line found.
    pub(crate) const fn named(named: arguments::Pipes) -> Self {
        Self { named }
    }
}

/// Takes the two pipe ends a reader inherited, as [`inherited_pipe_handles`]
/// checks and wraps them: the values must differ, and each must name an open
/// handle of a pipe, so a malformed line is an error rather than a handle
/// that would close another when dropped.
///
/// It is safe because `pipes` is consumed: its values come only from the
/// parse of the reader's own launch line, which names handles its launcher
/// made for it alone, and no copy of it exists to take them again.
///
/// # Errors
///
/// As [`inherited_pipe_handles`].
#[expect(
    clippy::needless_pass_by_value,
    reason = "taken by value, so the one value naming the handles is consumed"
)]
pub fn take_inherited_pipes(pipes: InheritedPipes) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let InheritedPipes {
        named: arguments::Pipes { pipe_in, pipe_out },
    } = pipes;
    // SAFETY: the values the reader's launch line names, which its launcher
    // made for this process alone; `pipes` held them and is consumed here,
    // so this is their one take, and `inherited_pipe_handles` checks each
    // names an open pipe.
    unsafe { inherited_pipe_handles(pipe_in, pipe_out) }
}

/// Turns the raw values of a child's two inherited pipe handles, as its
/// command line passed them, into the handles it reads commands from and
/// writes messages to, whether they were opened synchronous or overlapped
/// ([`launch_with_ends`]).
///
/// The values come from the command line, so what can be checked is: they
/// must differ, and each must name an open pipe handle in this process. A
/// value that fails the check is an error rather than a handle that would
/// close some other handle when dropped.
///
/// Both handles are made non-inheritable, so no process the child creates
/// can hold its pipes open after it exits.
///
/// # Errors
///
/// Returns an error when the values are equal or either is not an open
/// pipe handle, or when either cannot be made non-inheritable.
///
/// # Safety
///
/// Each value must be an inherited pipe handle this process owns and
/// nothing else uses; each is owned by exactly one returned handle. The
/// checks above catch a malformed command line, not a pipe handle some
/// other part of the process owns.
pub unsafe fn inherited_pipe_handles(
    pipe_in: usize,
    pipe_out: usize,
) -> io::Result<(OwnedHandle, OwnedHandle)> {
    if pipe_in == pipe_out {
        return Err(io::Error::other(
            "the two pipe handle values on the command line are the same",
        ));
    }
    for value in [pipe_in, pipe_out] {
        let handle = HANDLE(std::ptr::with_exposed_provenance_mut(value));
        let mut flags = 0u32;
        // SAFETY: GetHandleInformation only reads the handle table, and
        // fails for a value that names no open handle.
        let open = unsafe { GetHandleInformation(handle, &raw mut flags) };
        // SAFETY: GetFileType only queries an open handle, checked above.
        let is_pipe = open.is_ok() && unsafe { GetFileType(handle) } == FILE_TYPE_PIPE;
        if !is_pipe {
            return Err(io::Error::other(format!(
                "the handle value {value} on the command line is not an open pipe"
            )));
        }
    }
    // SAFETY: both values name open pipe handles (checked above), distinct
    // from each other, and the caller guarantees they are owned and
    // unshared.
    let reader =
        unsafe { OwnedHandle::from_raw_handle(std::ptr::with_exposed_provenance_mut(pipe_in)) };
    // SAFETY: as above.
    let writer =
        unsafe { OwnedHandle::from_raw_handle(std::ptr::with_exposed_provenance_mut(pipe_out)) };
    // Inherited handles arrive inheritable. Left so, a process this child
    // created with handle inheritance, or one a library inside it created,
    // would hold the pipes open after the child exited, and Core would
    // never see their end.
    set_inheritable(
        &[
            HANDLE(reader.as_raw_handle()),
            HANDLE(writer.as_raw_handle()),
        ],
        false,
    )?;
    Ok((reader, writer))
}

fn to_io(error: windows::core::Error) -> io::Error {
    io::Error::other(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether `handle` is inheritable.
    fn is_inheritable(handle: &OwnedHandle) -> bool {
        let mut flags = 0u32;
        // SAFETY: an open handle; the call only reads its flags.
        unsafe { GetHandleInformation(HANDLE(handle.as_raw_handle()), &raw mut flags) }
            .expect("its flags");
        flags & HANDLE_FLAG_INHERIT.0 != 0
    }

    /// A child's inherited pipe ends arrive inheritable; taking them makes
    /// them not, so no process the child creates can hold its pipes open
    /// after it exits.
    #[test]
    fn a_childs_inherited_ends_are_not_inheritable_once_taken() {
        let (_core_in, child_in) =
            overlapped::pipe(overlapped::Flow::Outbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let (_core_out, child_out) =
            overlapped::pipe(overlapped::Flow::Inbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let raw = [
            HANDLE(child_in.as_raw_handle()),
            HANDLE(child_out.as_raw_handle()),
        ];
        set_inheritable(&raw, true).expect("made inheritable, as inherited");
        assert!(is_inheritable(&child_in) && is_inheritable(&child_out));
        let (pipe_in, pipe_out) = (
            child_in.into_raw_handle() as usize,
            child_out.into_raw_handle() as usize,
        );
        // SAFETY: both values are pipe handles this test owns, given up
        // above and owned by nothing else.
        let (reader, writer) = unsafe { inherited_pipe_handles(pipe_in, pipe_out) }.expect("taken");
        assert!(!is_inheritable(&reader));
        assert!(!is_inheritable(&writer));
    }

    /// A reader's line, parsed, names its pipes once: the safe take of
    /// what it names wraps two open pipes, and refuses values that name
    /// the same handle or no pipe, before wrapping either.
    #[test]
    fn a_readers_line_takes_only_the_open_pipes_it_names() {
        use arguments::rewrite::OutpostLine;
        let line = |text: String| {
            let (pipes, _) =
                OutpostLine::parse(text.split(' ').map(std::ffi::OsString::from).collect())
                    .expect("a reader's line");
            pipes
        };
        let (_core_in, child_in) =
            overlapped::pipe(overlapped::Flow::Outbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let (_core_out, child_out) =
            overlapped::pipe(overlapped::Flow::Inbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let named = |handle: &OwnedHandle| handle.as_raw_handle() as usize;
        let same = take_inherited_pipes(line(format!(
            "--pipe-in {} --pipe-out {}",
            named(&child_in),
            named(&child_in)
        )))
        .expect_err("one handle named twice");
        assert!(same.to_string().contains("the same"), "{same}");
        let event = event::Event::new().expect("an event");
        let not_a_pipe = take_inherited_pipes(line(format!(
            "--pipe-in {} --pipe-out {}",
            named(&child_in),
            event.raw().0 as usize
        )))
        .expect_err("an event is no pipe");
        assert!(
            not_a_pipe.to_string().contains("not an open pipe"),
            "{not_a_pipe}"
        );
        let given = line(format!(
            "--pipe-in {} --pipe-out {}",
            child_in.into_raw_handle() as usize,
            child_out.into_raw_handle() as usize
        ));
        let (reader, writer) = take_inherited_pipes(given).expect("taken");
        assert!(!is_inheritable(&reader));
        assert!(!is_inheritable(&writer));
    }
}
