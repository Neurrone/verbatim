//! What Windows says of a process by its id, read with local calls, deciding
//! nothing: the process opened for limited query ([`QueryHandle`]), its
//! calls as the recorded API names them ([`Live`]), and a wait for its exit
//! on Windows' thread pool ([`ExitWait`]). Whether a run has ended is the readers' one rule over these calls
//! (`verbatim_process::run`).

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use std::convert::Infallible;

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

    /// Whether the process is signalled, which is whether it has exited:
    /// `WaitForSingleObject` for no time. Local.
    ///
    /// # Errors
    ///
    /// The wait's failure, as its `HRESULT`.
    pub fn has_exited(&self) -> Result<bool, i32> {
        // SAFETY: an open handle with `SYNCHRONIZE` access.
        let waited = unsafe { WaitForSingleObject(self.handle(), 0) };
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

/// kernel32's process calls, each one call, deciding nothing
/// (`verbatim_windows_calls::api::ProcessApi`): the process opened for limited
/// query and closed as its handle drops.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live;

impl Objects for Live {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Ia2 = Infallible;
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
        Ok(QueryHandle::open(pid.get()))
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

    fn has_exited(&mut self, process: &QueryHandle) -> Result<Result<bool, i32>, Infallible> {
        Ok(process.has_exited())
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

/// What an [`ExitWait`] calls at its process's exit, or its event's set, on a
/// thread of Windows' pool: it posts to its owner's inbox, or does bounded
/// work that needs none of its owner's records, such as a child's snapshot.
type Told = Box<dyn Fn() + Send + Sync>;

/// A wait for a process's exit on Windows' thread pool, armed once: at the
/// exit, its `told` is called once, on a pool thread. Its drop cancels the
/// wait and returns only once no call of `told` runs or can start, so that
/// what `told` holds is freed with the wait and nothing is told after the
/// drop.
pub struct ExitWait {
    wait: PTP_WAIT,
    /// The boxed [`Told`], read by the callback through the pointer the
    /// pool holds; freed only after the wait's callbacks are waited out.
    told: *mut Told,
    /// The process, whose handle the pool waits on while the wait lives.
    _process: Exiting,
}

// SAFETY: the pool's wait is the process's, not a thread's, and may be
// disarmed and closed on any thread; the box behind `told` is `Send` and
// `Sync`, and the value that owns it frees it once.
unsafe impl Send for ExitWait {}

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

#[cfg(test)]
mod tests {
    use super::{ExitWait, QueryHandle, image};
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::Duration;

    /// An image path longer than the buffer first tried is read whole,
    /// not taken for the process's end.
    #[test]
    fn a_path_longer_than_the_buffer_is_read_whole() {
        let path = std::env::current_exe().expect("this executable");
        assert!(
            path.as_os_str().len() > 4,
            "the path is longer than the buffer tried"
        );
        let handle = QueryHandle::open(std::process::id()).expect("this process opens");
        let short = image(handle.handle(), 4);
        assert_eq!(short.expect("the image"), path.to_string_lossy());
    }

    /// Windows' `sort`, which runs until its input is closed, opened.
    fn sort() -> (std::process::Child, QueryHandle) {
        let child = std::process::Command::new("sort.exe")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a child");
        let process = QueryHandle::open(child.id()).expect("the child opens");
        (child, process)
    }

    /// A wait calls its `told` at its process's exit, and its drop then
    /// frees what `told` holds.
    #[test]
    fn a_wait_tells_its_process_exit() {
        let (mut child, process) = sort();
        let (told, exits) = mpsc::channel();
        let wait =
            ExitWait::start(process.into(), move || told.send(()).expect("sent")).expect("a wait");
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
        let (mut child, process) = sort();
        let (told, exits) = mpsc::channel();
        let wait =
            ExitWait::start(process.into(), move || told.send(()).expect("sent")).expect("a wait");
        drop(wait);
        assert_eq!(exits.try_recv(), Err(TryRecvError::Disconnected));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
    }
}
