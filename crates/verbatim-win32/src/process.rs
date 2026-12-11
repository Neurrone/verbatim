//! What Windows says of a process by its id, read with local calls: whether
//! it runs, when it was created and its executable, as the readers tell
//! Core of a process they meet (`verbatim_protocol::peer::Running`); and a
//! wait for a process's exit on Windows' thread pool ([`run_state`],
//! [`ExitWait`]; `docs/design/protocol.md`, change 17). Whether a run has
//! ended is the one neutral rule, `run_state`, over [`Live`]'s calls.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use std::convert::Infallible;

use verbatim_protocol::peer::ProcessRun;
pub use verbatim_reader_rules_rewrite::answers::windows::{Exit, Opening, RunState};
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::{Objects, ProcessApi};
use windows::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{
    CloseThreadpoolWait, CreateThreadpoolWait, GetExitCodeProcess, GetProcessTimes, OpenProcess,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PTP_CALLBACK_INSTANCE, PTP_WAIT, QueryFullProcessImageNameW, SetThreadpoolWait,
    WaitForSingleObject, WaitForThreadpoolWaitCallbacks,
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
pub fn program(pid: verbatim_model::Pid) -> Option<verbatim_protocol::peer::Program> {
    let read = verbatim_reader_rules_rewrite::answers::windows::program(&mut Live, pid);
    match read {
        Ok(program) => program,
        Err(never) => match never {},
    }
}

/// A process opened for limited query and to be waited on, closed when
/// dropped: the object of the process calls
/// (`verbatim_windows_calls::api::ProcessApi`).
#[derive(Debug)]
pub struct QueryHandle(OwnedHandle);

impl QueryHandle {
    /// Opens process `pid` for limited query and to be waited on. Local.
    ///
    /// # Errors
    ///
    /// `OpenProcess`'s failure, as its `HRESULT`.
    pub fn open(pid: u32) -> Result<Self, i32> {
        let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: OpenProcess fails safely; the handle is owned here.
        let handle = unsafe { OpenProcess(rights, false, pid) }.map_err(|error| error.code().0)?;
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

    /// `WaitForSingleObject` for `timeout` milliseconds: whether the
    /// process is signalled, which is whether it has exited. Local for a
    /// wait of zero.
    ///
    /// # Errors
    ///
    /// The wait's failure, as its `HRESULT`.
    pub fn wait(&self, timeout: u32) -> Result<bool, i32> {
        // SAFETY: an open handle with `SYNCHRONIZE` access.
        let waited = unsafe { WaitForSingleObject(self.handle(), timeout) };
        if waited == WAIT_OBJECT_0 {
            Ok(true)
        } else if waited == WAIT_TIMEOUT {
            Ok(false)
        } else {
            Err(windows::core::Error::from_thread().code().0)
        }
    }

    /// The integrity level of the process's token, its mandatory label's
    /// relative identifier; none when the token cannot be read. Local.
    #[must_use]
    pub fn integrity(&self) -> Option<u32> {
        crate::integrity::process_level(self.handle())
    }

    /// The handle itself, for a call that takes one, such as a child's
    /// inheritance of it.
    #[must_use]
    pub const fn owned(&self) -> &OwnedHandle {
        &self.0
    }

    /// A second handle to the same process, with the same rights.
    ///
    /// # Errors
    ///
    /// The duplication's error.
    pub fn try_clone(&self) -> std::io::Result<Self> {
        self.0.try_clone().map(Self)
    }
}

/// A process handle opened with at least `SYNCHRONIZE` and limited query
/// rights, such as the one `CreateProcess` gives its creator, held as the
/// process calls' object.
impl From<OwnedHandle> for QueryHandle {
    fn from(process: OwnedHandle) -> Self {
        Self(process)
    }
}

impl From<QueryHandle> for OwnedHandle {
    fn from(process: QueryHandle) -> Self {
        process.0
    }
}

impl AsRawHandle for QueryHandle {
    fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        self.0.as_raw_handle()
    }
}

/// What the run `run` is, by the one rule for "ended" over [`Live`]'s
/// calls, unrecorded: the process, opened, while it runs.
#[must_use]
pub fn run_state(run: ProcessRun) -> RunState<QueryHandle> {
    match verbatim_reader_rules_rewrite::answers::windows::run_state(&mut Live, run) {
        Ok(state) => state,
        Err(never) => match never {},
    }
}

/// Opens process `pid` for limited query and to be waited on, its failure
/// read by its code, unrecorded. Local.
#[must_use]
pub fn open(pid: verbatim_model::Pid) -> Opening<QueryHandle> {
    match verbatim_reader_rules_rewrite::answers::windows::opening(&mut Live, pid) {
        Ok(opening) => opening,
        Err(never) => match never {},
    }
}

/// What `process`, held open, says of its exit, by the one rule for
/// "ended" over [`Live`]'s calls, unrecorded. Local.
#[must_use]
pub fn exit(process: &QueryHandle) -> Exit {
    match verbatim_reader_rules_rewrite::answers::windows::exit(&mut Live, process) {
        Ok(exit) => exit,
        Err(never) => match never {},
    }
}

/// What Windows says of process `pid`. Local calls.
#[must_use]
pub fn read_process(pid: u32) -> ProcessRead {
    use verbatim_reader_rules_rewrite::answers::windows::{ProcessState, process_state};
    let state = match process_state(&mut Live, verbatim_model::Pid(pid)) {
        Ok(state) => state,
        Err(never) => match never {},
    };
    match state {
        ProcessState::Running { created, image } => ProcessRead::Running { created, image },
        ProcessState::Refused => ProcessRead::Refused,
        ProcessState::Ended => ProcessRead::Ended,
        ProcessState::Failed(code) => {
            ProcessRead::Failed(windows::core::Error::from(windows::core::HRESULT(code)))
        }
    }
}

/// kernel32's process calls, each one call, deciding nothing
/// (`verbatim_windows_calls::api::ProcessApi`): the process opened for limited
/// query and closed as its handle drops.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live;

impl Objects for Live {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Process = QueryHandle;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

impl ProcessApi for Live {
    fn open(&mut self, pid: &verbatim_model::Pid) -> Result<Result<QueryHandle, i32>, Infallible> {
        Ok(QueryHandle::open(pid.0))
    }

    fn exit_code(&mut self, process: &QueryHandle) -> Result<Result<u32, i32>, Infallible> {
        Ok(process.exit_code())
    }

    fn created(&mut self, process: &QueryHandle) -> Result<Result<u64, i32>, Infallible> {
        Ok(process.created())
    }

    fn image(&mut self, process: &QueryHandle) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(process.image().map(|image| Utf16::from(image.as_str())))
    }

    fn wait(
        &mut self,
        process: &QueryHandle,
        timeout: &u32,
    ) -> Result<Result<bool, i32>, Infallible> {
        Ok(process.wait(*timeout))
    }

    fn integrity(&mut self, process: &QueryHandle) -> Result<Option<u32>, Infallible> {
        Ok(process.integrity())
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

/// A process found running by [`run_state`] is waited on through the same
/// handle, opened with `SYNCHRONIZE`.
impl From<QueryHandle> for Exiting {
    fn from(process: QueryHandle) -> Self {
        Self(process.0)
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
        ExitWait, ProcessRead, QueryHandle, RunState, identity, image, read_process, run_state,
    };
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::Duration;

    /// The run of process `pid` created at `created`.
    fn run(pid: u32, created: u64) -> verbatim_protocol::peer::ProcessRun {
        verbatim_protocol::peer::ProcessRun {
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
        let handle = QueryHandle::open(std::process::id()).expect("this process opens");
        let short = image(handle.handle(), 4);
        assert_eq!(short.expect("the image"), read);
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
            run_state(run(child.id(), created + 1)),
            RunState::Ended
        ));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
    }

    /// A wait calls its `told` at its process's exit, and its drop then
    /// frees what `told` holds.
    #[test]
    fn a_wait_tells_its_process_exit() {
        let (mut child, created) = sort();
        let RunState::Runs(process) = run_state(run(child.id(), created)) else {
            panic!("the child cannot be waited on");
        };
        let exiting = process.into();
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
        let RunState::Runs(process) = run_state(run(child.id(), created)) else {
            panic!("the child cannot be waited on");
        };
        let exiting = process.into();
        let (told, exits) = mpsc::channel();
        let wait = ExitWait::start(exiting, move || told.send(()).expect("sent")).expect("a wait");
        drop(wait);
        assert_eq!(exits.try_recv(), Err(TryRecvError::Disconnected));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
    }

    /// This process's own run reads as running, with the level its token
    /// gives; an id no process has, and a creation time not its own, read as
    /// ended.
    #[test]
    fn a_run_is_read_on_its_own_handle() {
        let ProcessRead::Running { created, .. } = read_process(std::process::id()) else {
            panic!("this process does not run");
        };
        let RunState::Runs(process) = run_state(run(std::process::id(), created)) else {
            panic!("this process's run does not read as running");
        };
        assert_eq!(process.integrity(), crate::integrity::own_integrity());
        assert!(matches!(run_state(run(3, created)), RunState::Ended));
        assert!(matches!(
            run_state(run(std::process::id(), created + 1)),
            RunState::Ended
        ));
    }

    /// A run that has exited reads as ended while a handle to it is still
    /// open, as the test's `Child` holds one until it is dropped, though its
    /// creation time still reads.
    #[test]
    fn an_exited_run_whose_handle_is_held_is_gone() {
        let (mut child, created) = sort();
        drop(child.stdin.take());
        child.wait().expect("the child ends");
        assert!(matches!(
            run_state(run(child.id(), created)),
            RunState::Ended
        ));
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
