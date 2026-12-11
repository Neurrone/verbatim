//! What Windows says of a process by its id, read with local calls: whether
//! it runs, when it was created and its executable, as the readers tell
//! Core of a process they meet (`verbatim_model::peer::Running`); and a
//! wait for a process's exit on Windows' thread pool ([`open_to_wait`],
//! [`ExitWait`]; `docs/design/protocol.md`, change 17).

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use verbatim_model::peer::ProcessRun;
use windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, FILETIME,
    HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{
    CloseThreadpoolWait, CreateThreadpoolWait, GetExitCodeProcess, GetProcessTimes, OpenProcess,
    PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PTP_CALLBACK_INSTANCE, PTP_WAIT, QueryFullProcessImageNameW,
    SetThreadpoolWait, WaitForSingleObject, WaitForThreadpoolWaitCallbacks,
};
use windows::core::PWSTR;

/// What Windows says of a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessRead {
    /// It runs.
    Running {
        /// When Windows says it was created, in its own count of 100
        /// nanoseconds.
        created: u64,
        /// Its executable's full path.
        image: String,
    },
    /// Windows lets this process not open it.
    Refused,
    /// No process has the id, or it has exited.
    Ended,
    /// A call failed that says nothing of whether it runs: the process may
    /// still run, so this is no end.
    Failed(windows::core::Error),
}

/// The program process `pid` runs, as Core and the readers name it: its
/// run and name; one Windows will not let this process open, or whose read
/// failed, is told as one whose facts are not read, never as ended
/// (Claude, 2026-12-07). `None` for a process that has ended.
#[must_use]
pub fn program(pid: verbatim_model::Pid) -> Option<verbatim_model::peer::Program> {
    let read = verbatim_reader_rules_rewrite::answers::windows::program(
        &mut crate::system_windows::SystemRaw,
        pid,
    );
    match read {
        Ok(program) => program,
        Err(never) => match never {},
    }
}

/// What opening a process came to.
#[derive(Debug)]
enum Open {
    Opened(HANDLE),
    Refused,
    /// No process has the id: `OpenProcess`'s answer for an id no process
    /// holds, as for one whose process has gone.
    NoProcess,
    Failed(windows::core::Error),
}

/// Opens process `pid` with `rights`; the caller closes the handle.
fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Open {
    // SAFETY: OpenProcess fails safely; the caller closes the handle.
    match unsafe { OpenProcess(rights, false, pid) } {
        Ok(handle) => Open::Opened(handle),
        Err(error) => open_failed(error),
    }
}

/// An `OpenProcess` failure, parsed by its code.
fn open_failed(error: windows::core::Error) -> Open {
    if error.code() == E_ACCESSDENIED {
        Open::Refused
    } else if error.code() == ERROR_INVALID_PARAMETER.to_hresult() {
        Open::NoProcess
    } else {
        Open::Failed(error)
    }
}

/// A process opened for limited query, closed when dropped: the object of
/// the readers' process calls (`verbatim_recording::api::ProcessApi`).
#[derive(Debug)]
pub struct QueryHandle(OwnedHandle);

impl QueryHandle {
    /// Opens process `pid` for limited query. Local.
    ///
    /// # Errors
    ///
    /// `OpenProcess`'s failure, as its `HRESULT`.
    pub fn open(pid: u32) -> Result<Self, i32> {
        // SAFETY: OpenProcess fails safely; the handle is owned here.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(|error| error.code().0)?;
        // SAFETY: a handle just opened, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle.0) }))
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// `GetExitCodeProcess`. Local.
    ///
    /// # Errors
    ///
    /// The call's failure, as its `HRESULT`.
    pub fn exit_code(&self) -> Result<u32, i32> {
        let mut code = 0u32;
        // SAFETY: an open handle with query access and a local out-parameter.
        unsafe { GetExitCodeProcess(self.handle(), &raw mut code) }
            .map(|()| code)
            .map_err(|error| error.code().0)
    }

    /// When the process was created, in Windows' count of 100 nanoseconds.
    /// Local.
    ///
    /// # Errors
    ///
    /// The call's failure, as its `HRESULT`.
    pub fn created(&self) -> Result<u64, i32> {
        created(self.handle()).map_err(|error| error.code().0)
    }

    /// The executable's full path. Local.
    ///
    /// # Errors
    ///
    /// The call's failure, as its `HRESULT`.
    pub fn image(&self) -> Result<String, i32> {
        image(self.handle(), MAX_PATH).map_err(|error| error.code().0)
    }
}

/// What Windows says of process `pid`. Local calls.
#[must_use]
pub fn read_process(pid: u32) -> ProcessRead {
    use verbatim_reader_rules_rewrite::answers::windows::{ProcessState, process_state};
    match process_state(process_raw(pid)) {
        ProcessState::Running { created, image } => ProcessRead::Running { created, image },
        ProcessState::Refused => ProcessRead::Refused,
        ProcessState::Ended => ProcessRead::Ended,
        ProcessState::Failed(code) => {
            ProcessRead::Failed(windows::core::Error::from(windows::core::HRESULT(code)))
        }
    }
}

/// Process `pid` as Windows answers it, raw, deciding nothing: the open's
/// failure code, or the exit code, creation time and image of the process
/// opened, each read whatever the others answered
/// (`docs/design/recording.md`, section 3.1).
#[must_use]
pub fn process_raw(pid: u32) -> verbatim_reader_rules_rewrite::answers::windows::ProcessRaw {
    use verbatim_reader_rules_rewrite::answers::windows::ProcessRaw;
    let handle = match open(pid, PROCESS_QUERY_LIMITED_INFORMATION) {
        Open::Opened(handle) => handle,
        Open::Refused => return ProcessRaw::Unopened(E_ACCESSDENIED.0),
        Open::NoProcess => return ProcessRaw::Unopened(ERROR_INVALID_PARAMETER.to_hresult().0),
        Open::Failed(error) => return ProcessRaw::Unopened(error.code().0),
    };
    let mut code = 0u32;
    // SAFETY: an open handle with query access and a local out-parameter.
    let exit = unsafe { GetExitCodeProcess(handle, &raw mut code) }
        .map(|()| code)
        .map_err(|error| error.code().0);
    let created = created(handle).map_err(|error| error.code().0);
    let image = image(handle, MAX_PATH).map_err(|error| error.code().0);
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(handle) };
    ProcessRaw::Opened {
        exit,
        created,
        image,
    }
}

/// When the process of `handle` was created, in Windows' count of 100
/// nanoseconds.
fn created(handle: HANDLE) -> windows::core::Result<u64> {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: an open handle and four local out-parameters.
    unsafe { GetProcessTimes(handle, created, exited, kernel, user) }?;
    Ok(u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime))
}

/// The buffer an image path is first read into, in UTF-16 units.
const MAX_PATH: usize = 260;

/// The longest path Windows gives, in UTF-16 units.
const LONGEST_PATH: usize = 32_768;

/// The executable's full path of the process of `handle`, read into a
/// buffer of `units`, grown while Windows says it is too short.
fn image(handle: HANDLE, units: usize) -> windows::core::Result<String> {
    let mut units = units.clamp(1, LONGEST_PATH);
    loop {
        let mut image = vec![0u16; units];
        let mut length = u32::try_from(units).unwrap_or(u32::MAX);
        let buffer = PWSTR(image.as_mut_ptr());
        // SAFETY: an open handle, and a buffer of the length given.
        let read = unsafe {
            QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer, &raw mut length)
        };
        match read {
            Ok(()) => {
                let length = usize::try_from(length).unwrap_or(units).min(units);
                image.truncate(length);
                return Ok(String::from_utf16_lossy(&image));
            }
            Err(error)
                if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && units < LONGEST_PATH =>
            {
                units = units.saturating_mul(2).min(LONGEST_PATH);
            }
            Err(error) => return Err(error),
        }
    }
}

/// A process opened to wait for its exit ([`ExitWait`]).
#[derive(Debug)]
pub struct Exiting(OwnedHandle);

impl Exiting {
    /// Waits on `process`, a handle of the process with `SYNCHRONIZE`
    /// access, such as the one `CreateProcess` gives its creator.
    #[must_use]
    pub const fn new(process: OwnedHandle) -> Self {
        Self(process)
    }

    /// Waits on `event`, an event's handle with `SYNCHRONIZE` access, as
    /// Core waits on its guardian's stop events: the pool's wait is the
    /// same for a process's exit and an event's set.
    #[must_use]
    pub const fn event(event: OwnedHandle) -> Self {
        Self(event)
    }
}

/// What a run of a program was found to be, read on one handle
/// ([`open_run`]).
#[derive(Debug)]
pub enum RunRead {
    /// It is the run asked for and has not exited: its integrity level,
    /// `None` when its token cannot be read.
    Running {
        /// Its mandatory label's relative identifier.
        integrity: Option<u32>,
    },
    /// No process has the id, the id names a process created since, or the
    /// run has exited, though a handle to it may still be open.
    Gone,
    /// Windows lets this process not open it.
    Refused,
    /// A call failed that says nothing of whether it runs.
    Failed(windows::core::Error),
}

/// Reads the run of process `pid` created at `created`, in Windows' count of
/// 100 nanoseconds, on one handle opened for it: its creation time, then a
/// wait of zero, since a process that has exited opens and keeps its
/// creation time while any handle to it is open, then its token's integrity
/// level, so that every fact is the one process's
/// (`docs/design/protocol.md`, change 1, `Open`). Local calls.
#[must_use]
pub fn open_run(run: ProcessRun) -> RunRead {
    let ProcessRun { pid, created } = run;
    let handle = match open(
        pid.0,
        PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
    ) {
        Open::Opened(handle) => handle,
        Open::Refused => return RunRead::Refused,
        Open::NoProcess => return RunRead::Gone,
        Open::Failed(error) => return RunRead::Failed(error),
    };
    let read = read_run(handle, created);
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(handle) };
    read
}

/// [`open_run`] of a process just opened.
fn read_run(handle: HANDLE, created: u64) -> RunRead {
    match check_run(handle, created) {
        Checked::Runs => RunRead::Running {
            integrity: crate::integrity::process_level(handle),
        },
        Checked::Gone => RunRead::Gone,
        Checked::Failed(error) => RunRead::Failed(error),
    }
}

/// Whether the process of `handle` is the run created at `created`.
enum Checked {
    /// It is, and has not exited.
    Runs,
    /// It is another run, or it has exited.
    Gone,
    /// A call failed that says nothing of whether it runs.
    Failed(windows::core::Error),
}

/// Checks the process of `handle`, opened with `SYNCHRONIZE` and
/// `PROCESS_QUERY_LIMITED_INFORMATION`: its creation time, then a wait of
/// zero, since a process that has exited keeps its creation time while any
/// handle to it is open.
fn check_run(handle: HANDLE, created: u64) -> Checked {
    match self::created(handle) {
        Ok(now) if now == created => {}
        Ok(_) => return Checked::Gone,
        Err(error) => return Checked::Failed(error),
    }
    // SAFETY: an open handle with `SYNCHRONIZE` access; a wait of zero only
    // reads whether it is signalled.
    let waited = unsafe { WaitForSingleObject(handle, 0) };
    if waited == WAIT_OBJECT_0 {
        return Checked::Gone;
    }
    if waited != WAIT_TIMEOUT {
        return Checked::Failed(windows::core::Error::from_thread());
    }
    Checked::Runs
}

/// A run of a program held open: while its handle is open, Windows gives
/// its id to no other process, so every window whose owner is that id is
/// the run's ([`hold_run`]).
#[derive(Debug)]
pub struct RunHeld(#[expect(dead_code, reason = "held for its drop, which closes it")] OwnedHandle);

/// What became of holding a run of a program open.
#[derive(Debug)]
pub enum Hold {
    /// It is the run asked for and has not exited, and is held.
    Held(RunHeld),
    /// No process has the id, the id names a process created since, or the
    /// run has exited.
    Gone,
    /// Windows lets this process not open it.
    Refused,
    /// A call failed that says nothing of whether it runs.
    Failed(windows::core::Error),
}

/// Opens the run of process `pid` created at `created`, in Windows' count
/// of 100 nanoseconds, checks it is that run and has not exited, and holds
/// it, as an outpost does at its program's assignment
/// (`docs/design/protocol.md`, change 6, `ProgramGone`). Local calls.
#[must_use]
pub fn hold_run(run: ProcessRun) -> Hold {
    let ProcessRun { pid, created } = run;
    let handle = match open(
        pid.0,
        PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
    ) {
        Open::Opened(handle) => handle,
        Open::Refused => return Hold::Refused,
        Open::NoProcess => return Hold::Gone,
        Open::Failed(error) => return Hold::Failed(error),
    };
    // SAFETY: a handle just opened, owned by nothing else; its drop closes
    // it.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    match check_run(handle, created) {
        Checked::Runs => Hold::Held(RunHeld(owned)),
        Checked::Gone => Hold::Gone,
        Checked::Failed(error) => Hold::Failed(error),
    }
}

/// What became of opening a process to wait for its exit.
#[derive(Debug)]
pub enum Opened {
    /// It is the process created at the time asked, and is waited on: a
    /// wait on one that has exited since ends at once.
    Running(Exiting),
    /// No process has the id, or it names a process created since.
    Exited,
    /// Windows lets this process not open it.
    Refused,
    /// A call failed that says nothing of whether it runs.
    Failed(windows::core::Error),
}

/// Opens process `pid`, created at `created` in Windows' count of 100
/// nanoseconds, to wait for its exit. Of the process it opens, only the
/// wait tells the exit. Local calls.
#[must_use]
pub fn open_to_wait(run: ProcessRun) -> Opened {
    let ProcessRun { pid, created } = run;
    let handle = match open(
        pid.0,
        PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
    ) {
        Open::Opened(handle) => handle,
        Open::Refused => return Opened::Refused,
        Open::NoProcess => return Opened::Exited,
        Open::Failed(error) => return Opened::Failed(error),
    };
    // SAFETY: a handle just opened, owned by nothing else.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    match self::created(handle) {
        Ok(now) if now == created => Opened::Running(Exiting(owned)),
        Ok(_) => Opened::Exited,
        Err(error) => Opened::Failed(error),
    }
}

/// What an [`ExitWait`] calls at its process's exit, on a thread of
/// Windows' pool: it posts to its owner's inbox and does nothing else.
type Told = Box<dyn Fn() + Send + Sync>;

/// A wait for a process's exit on Windows' thread pool, armed once: at the
/// exit, its `told` is called once, on a pool thread. Its drop cancels the
/// wait and returns only once no call of `told` runs or can start, so that
/// what `told` holds is freed with the wait and nothing is told after the
/// drop (`docs/design/protocol.md`, change 17).
pub struct ExitWait {
    wait: PTP_WAIT,
    /// The boxed [`Told`], read by the callback through the pointer the
    /// pool holds; freed only after the wait's callbacks are waited out.
    told: *mut Told,
    /// The process, whose handle the pool waits on while the wait lives.
    _process: Exiting,
}

impl std::fmt::Debug for ExitWait {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ExitWait").finish_non_exhaustive()
    }
}

/// The pool's callback: calls the wait's [`Told`].
unsafe extern "system" fn exited(
    _instance: PTP_CALLBACK_INSTANCE,
    context: *mut core::ffi::c_void,
    _wait: PTP_WAIT,
    _result: u32,
) {
    // SAFETY: `context` is the `Told` its `ExitWait` boxed, which is freed
    // only after `WaitForThreadpoolWaitCallbacks` has returned, so it lives
    // while any call of this runs; it is only read.
    let told = unsafe { &*context.cast::<Told>() };
    told();
}

impl ExitWait {
    /// Waits for `process`'s exit, at which `told` is called once. A
    /// process that has exited already is told at once.
    ///
    /// # Errors
    ///
    /// The error when the pool's wait cannot be made.
    pub fn start(
        process: Exiting,
        told: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let boxed: Told = Box::new(told);
        let told: *mut Told = Box::into_raw(Box::new(boxed));
        // SAFETY: a callback of the pool's signature and a context that
        // lives until the wait's callbacks are waited out (`Drop`).
        let made = unsafe { CreateThreadpoolWait(Some(exited), Some(told.cast()), None) };
        let wait = match made {
            Ok(wait) => wait,
            Err(error) => {
                // SAFETY: the box made above, which no wait holds.
                drop(unsafe { Box::from_raw(told) });
                return Err(std::io::Error::other(error));
            }
        };
        let handle = HANDLE(process.0.as_raw_handle());
        // SAFETY: a wait just made, and a handle that `_process` keeps open
        // until the wait is closed; no time out.
        unsafe { SetThreadpoolWait(wait, Some(handle), None) };
        Ok(Self {
            wait,
            told,
            _process: process,
        })
    }
}

impl Drop for ExitWait {
    fn drop(&mut self) {
        // Disarming the wait, then waiting out its callbacks and cancelling
        // those not begun, leaves none running or to come, so its context is
        // freed after; this is the one place that does so.
        // SAFETY: the wait this value made, open until it is closed below.
        unsafe { SetThreadpoolWait(self.wait, None, None) };
        // SAFETY: the same; called on no callback of its own, so it cannot
        // wait on itself.
        unsafe { WaitForThreadpoolWaitCallbacks(self.wait, true) };
        // SAFETY: the same, closed once, here.
        unsafe { CloseThreadpoolWait(self.wait) };
        // SAFETY: the box `start` made, which no callback can read now.
        drop(unsafe { Box::from_raw(self.told) });
    }
}

/// What an application is called, by its executable's path: the file's
/// name in lower case, without `.exe` in any case, such as `explorer` for
/// `Explorer.EXE`, as NVDA names an application's module.
#[must_use]
pub fn identity(image: &str) -> String {
    verbatim_reader_rules_rewrite::answers::windows::identity(image)
}

#[cfg(test)]
mod tests {
    use super::{
        ExitWait, Open, Opened, PROCESS_QUERY_LIMITED_INFORMATION, ProcessRead, RunRead, identity,
        image, open, open_failed, open_run, open_to_wait, read_process,
    };
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::Duration;

    /// The run of process `pid` created at `created`.
    fn run(pid: u32, created: u64) -> verbatim_model::peer::ProcessRun {
        verbatim_model::peer::ProcessRun {
            pid: verbatim_model::Pid(pid),
            created,
        }
    }

    /// This process runs, and its executable is the test binary's.
    #[test]
    fn this_process_runs() {
        let ProcessRead::Running { image, .. } = read_process(std::process::id()) else {
            panic!("this process does not run");
        };
        let path = std::env::current_exe().expect("this executable");
        assert_eq!(image, path.to_string_lossy());
    }

    /// An id no process has is ended: process ids are multiples of four.
    #[test]
    fn an_unused_id_is_ended() {
        assert_eq!(read_process(3), ProcessRead::Ended);
    }

    /// An image path longer than the buffer first tried is read whole,
    /// not taken for the process's end.
    #[test]
    fn a_path_longer_than_the_buffer_is_read_whole() {
        let path = std::env::current_exe().expect("this executable");
        assert!(
            path.as_os_str().len() > 4,
            "the path is longer than the buffer tried"
        );
        let ProcessRead::Running { image: read, .. } = read_process(std::process::id()) else {
            panic!("this process does not run");
        };
        let Open::Opened(handle) = open(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION)
        else {
            panic!("this process does not open");
        };
        let short = image(handle, 4);
        // SAFETY: the handle opened above, closed once.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
        assert_eq!(short.expect("the image"), read);
    }

    /// Only access denied is a refusal and only an id no process holds an
    /// end; any other failure to open says nothing of whether the process
    /// runs.
    #[test]
    fn an_open_failure_is_parsed_by_its_code() {
        use windows::Win32::Foundation::{
            E_ACCESSDENIED, ERROR_INVALID_PARAMETER, ERROR_NOT_ENOUGH_MEMORY,
        };
        let failed = |code| open_failed(windows::core::Error::from_hresult(code));
        assert!(matches!(failed(E_ACCESSDENIED), Open::Refused));
        assert!(matches!(
            failed(ERROR_INVALID_PARAMETER.to_hresult()),
            Open::NoProcess
        ));
        let Open::Failed(error) = failed(ERROR_NOT_ENOUGH_MEMORY.to_hresult()) else {
            panic!("any other failure is a failure");
        };
        assert_eq!(error.code(), ERROR_NOT_ENOUGH_MEMORY.to_hresult());
    }

    /// Windows' `sort`, which runs until its input is closed, and its
    /// creation time.
    fn sort() -> (std::process::Child, u64) {
        let child = std::process::Command::new("sort.exe")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a child");
        let ProcessRead::Running { created, .. } = read_process(child.id()) else {
            panic!("the child does not run");
        };
        (child, created)
    }

    /// A process opened with another creation time than its own has exited.
    #[test]
    fn a_process_of_another_creation_time_has_exited() {
        let (mut child, created) = sort();
        assert!(matches!(
            open_to_wait(run(child.id(), created + 1)),
            Opened::Exited
        ));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
    }

    /// A wait calls its `told` at its process's exit, and its drop then
    /// frees what `told` holds.
    #[test]
    fn a_wait_tells_its_process_exit() {
        let (mut child, created) = sort();
        let Opened::Running(exiting) = open_to_wait(run(child.id(), created)) else {
            panic!("the child cannot be waited on");
        };
        let (told, exits) = mpsc::channel();
        let wait = ExitWait::start(exiting, move || told.send(()).expect("sent")).expect("a wait");
        drop(child.stdin.take());
        assert_eq!(exits.recv_timeout(Duration::from_secs(30)), Ok(()));
        drop(wait);
        assert_eq!(exits.try_recv(), Err(TryRecvError::Disconnected));
        child.wait().expect("the child ends");
    }

    /// A wait dropped before its process exits frees what its `told` holds
    /// by the time its drop returns.
    #[test]
    fn a_dropped_wait_frees_what_it_tells() {
        let (mut child, created) = sort();
        let Opened::Running(exiting) = open_to_wait(run(child.id(), created)) else {
            panic!("the child cannot be waited on");
        };
        let (told, exits) = mpsc::channel();
        let wait = ExitWait::start(exiting, move || told.send(()).expect("sent")).expect("a wait");
        drop(wait);
        assert_eq!(exits.try_recv(), Err(TryRecvError::Disconnected));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
    }

    /// This process's own run reads as running, with the level its token
    /// gives; an id no process has, and a creation time not its own, read as
    /// gone.
    #[test]
    fn a_run_is_read_on_its_own_handle() {
        let ProcessRead::Running { created, .. } = read_process(std::process::id()) else {
            panic!("this process does not run");
        };
        let RunRead::Running { integrity } = open_run(run(std::process::id(), created)) else {
            panic!("this process's run does not read as running");
        };
        assert_eq!(integrity, crate::integrity::own_integrity());
        assert!(matches!(open_run(run(3, created)), RunRead::Gone));
        assert!(matches!(
            open_run(run(std::process::id(), created + 1)),
            RunRead::Gone
        ));
    }

    /// A run that has exited reads as gone while a handle to it is still
    /// open, as the test's `Child` holds one until it is dropped, though its
    /// creation time still reads.
    #[test]
    fn an_exited_run_whose_handle_is_held_is_gone() {
        let (mut child, created) = sort();
        drop(child.stdin.take());
        child.wait().expect("the child ends");
        assert!(matches!(open_run(run(child.id(), created)), RunRead::Gone));
        drop(child);
    }

    #[test]
    fn an_identity_is_the_executables_name() {
        assert_eq!(identity(r"C:\Windows\Explorer.EXE"), "explorer");
        assert_eq!(identity(r"C:\Office\WINWORD.EXE"), "winword");
        assert_eq!(identity(r"C:\Tools\Run.Exe"), "run");
        assert_eq!(identity(r"C:\Tools\script.cmd"), "script.cmd");
        assert_eq!(identity(r"C:\Windows\notepad.exe"), "notepad");
    }
}
