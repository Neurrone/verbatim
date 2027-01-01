//! What Windows says of a process by its id, read with local calls, deciding
//! nothing: the process opened for limited query ([`QueryHandle`]), whose
//! calls are made through [`System`](crate::system::System) alone, but for its program's
//! version, which the readers' door asks for, and a wait for its exit
//! on Windows' thread pool ([`ExitWait`]). Whether a run has ended is
//! `verbatim_windows_calls::ended`'s to say, over these calls
//! (`crate::run`).

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use std::mem::ManuallyDrop;
use std::sync::Arc;

use verbatim_windows_calls::api::WaitedOn;
use windows::Win32::Foundation::{
    DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{
    CloseThreadpoolWait, CreateThreadpoolWait, GetCurrentProcess, GetExitCodeProcess,
    GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_FORMAT, PROCESS_NAME_NATIVE,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PTP_CALLBACK_INSTANCE, PTP_WAIT, QueryFullProcessImageNameW, SetThreadpoolWait,
    SetThreadpoolWaitEx, WaitForSingleObject,
};
use windows::core::PWSTR;

use crate::values::win32_error;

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
    pub(crate) fn open(pid: u32) -> Result<Self, i32> {
        let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: OpenProcess fails safely; the handle is owned here.
        let handle = unsafe { OpenProcess(rights, false, pid) }.map_err(|error| error.code().0)?;
        // SAFETY: a handle just opened, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle.0) }))
    }

    /// This process, by a handle of its own with the rights [`Self::open`]
    /// asks for. Local.
    ///
    /// # Errors
    ///
    /// The duplication's error.
    pub fn own() -> io::Result<Self> {
        own_with(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION).map(Self)
    }

    pub(crate) fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// `GetExitCodeProcess`. Local.
    ///
    /// # Errors
    ///
    /// The call's failure, as its `HRESULT`.
    pub(crate) fn exit_code(&self) -> Result<u32, i32> {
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
    pub(crate) fn created(&self) -> Result<u64, i32> {
        created(self.handle()).map_err(|error| error.code().0)
    }

    /// The executable's full path, as Windows' other calls take one. Windows
    /// asks the file system for the file's present name, which can wait for a
    /// file system filter, such as an antivirus's: a caller that needs the
    /// file's name alone calls [`Self::image_at_start`].
    ///
    /// # Errors
    ///
    /// The call's failure, as its `HRESULT`.
    pub(crate) fn image(&self) -> Result<String, i32> {
        image(self.handle(), PROCESS_NAME_WIN32, MAX_PATH).map_err(|error| error.code().0)
    }

    /// The executable's path as the process started, by its device
    /// (`\Device\HarddiskVolume3\...`): what Windows kept of it, with no call to
    /// the file system. Its last part is the file's name.
    ///
    /// # Errors
    ///
    /// The call's failure, as its `HRESULT`.
    pub(crate) fn image_at_start(&self) -> Result<String, i32> {
        image(self.handle(), PROCESS_NAME_NATIVE, MAX_PATH).map_err(|error| error.code().0)
    }

    /// Whether the process is signalled, which is whether it has exited:
    /// `WaitForSingleObject` for no time. Local.
    ///
    /// # Errors
    ///
    /// The wait's failure, as its `HRESULT`.
    pub(crate) fn has_exited(&self) -> Result<bool, i32> {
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
    pub(crate) fn integrity(&self) -> Option<u32> {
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

impl WaitedOn for QueryHandle {
    /// The duplication's error where there is none.
    type Exiting = std::io::Result<Exiting>;

    fn exiting(&self) -> Self::Exiting {
        self.try_clone().map(Into::into)
    }
}

impl AsRawHandle for QueryHandle {
    fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        self.0.as_raw_handle()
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

/// The executable's path of the process of `handle`, in `format`, read into a
/// buffer of `units`, grown while Windows says it is too short.
fn image(
    handle: HANDLE,
    format: PROCESS_NAME_FORMAT,
    units: usize,
) -> windows::core::Result<String> {
    let mut units = units.clamp(1, LONGEST_PATH);
    loop {
        let mut image = vec![0u16; units];
        let mut length = u32::try_from(units).unwrap_or(u32::MAX);
        let buffer = PWSTR(image.as_mut_ptr());
        // SAFETY: an open handle, and a buffer of the length given.
        let read = unsafe { QueryFullProcessImageNameW(handle, format, buffer, &raw mut length) };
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
type Told = Box<dyn FnOnce() + Send>;

/// Whether an [`ExitWait`] ended before what it waited for came, as Windows
/// says once. A process that has since taken its event's set back changes
/// nothing: the wait it met stays met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Met {
    /// It did not come: `told` was not called, never will be, and is freed.
    No,
    /// It came: `told` has been called, runs or is about to.
    Yes,
}

/// A wait for a process's exit on Windows' thread pool, armed once: at the
/// exit, its `told` is called once, on a pool thread, which then frees what
/// `told` holds. Its end, by [`Self::end`] or its drop, waits for nothing: a
/// wait not met is never told and frees what `told` holds there; one that was
/// met leaves both to the pool's thread, so `told` may still run after it.
pub struct ExitWait(ManuallyDrop<Armed>);

/// The pool's wait, held by its owner and by what the pool calls, and closed
/// by the last of them: a close before a queued callback begins can cancel it,
/// which its documentation does not say.
struct PoolWait(PTP_WAIT);

// SAFETY: the pool's wait is the process's, not a thread's: any thread may
// disarm or close it.
unsafe impl Send for PoolWait {}
// SAFETY: as above; the pool synchronizes the calls on it.
unsafe impl Sync for PoolWait {}

impl Drop for PoolWait {
    /// Where the callback is the last, Windows frees the wait once it returns
    /// ([`CloseThreadpoolWait`](https://learn.microsoft.com/en-us/windows/win32/api/threadpoolapiset/nf-threadpoolapiset-closethreadpoolwait)).
    fn drop(&mut self) {
        // SAFETY: the wait made for this value, closed once, here.
        unsafe { CloseThreadpoolWait(self.0) };
    }
}

/// What the pool gives the callback.
struct Context {
    told: Told,
    /// Given once the wait is made, which takes this value's address, and
    /// before it is armed.
    pool: Option<Arc<PoolWait>>,
}

/// An armed wait, ended once, by [`Armed::end`].
struct Armed {
    pool: Arc<PoolWait>,
    /// The box the pool was given, whose one owner Windows names: the
    /// callback once the wait is met, else whoever ends the wait.
    context: *mut Context,
    /// The process, held open while the wait lives.
    _process: Exiting,
}

// SAFETY: any thread may disarm the pool's wait; `context` points to a box
// that is `Send`, and is only read by `Armed::end`, which consumes the value,
// once Windows has said that no callback will.
unsafe impl Send for ExitWait {}

impl std::fmt::Debug for ExitWait {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ExitWait").finish_non_exhaustive()
    }
}

/// The pool's callback: calls the wait's [`Told`], and frees it.
unsafe extern "system" fn exited(
    _instance: PTP_CALLBACK_INSTANCE,
    context: *mut core::ffi::c_void,
    _wait: PTP_WAIT,
    _result: u32,
) {
    // SAFETY: `context` is the box its wait was given. The wait is armed once,
    // so this runs once; and `Armed::end` frees the box only where Windows
    // says no callback runs or will, so it is this call's alone.
    let context = unsafe { Box::from_raw(context.cast::<Context>()) };
    let Context { told, pool } = *context;
    told();
    drop(pool);
}

impl ExitWait {
    /// Waits for `process`'s exit, at which `told` is called once. A
    /// process that has exited already is told at once.
    ///
    /// # Errors
    ///
    /// The error when the pool's wait cannot be made.
    pub fn start(process: Exiting, told: impl FnOnce() + Send + 'static) -> std::io::Result<Self> {
        let context = Box::into_raw(Box::new(Context {
            told: Box::new(told),
            pool: None,
        }));
        // SAFETY: a callback of the pool's signature and a context that lives
        // until the callback, or the end of a wait never met, frees it.
        let made = unsafe { CreateThreadpoolWait(Some(exited), Some(context.cast()), None) };
        let wait = match made {
            Ok(wait) => wait,
            Err(error) => {
                // SAFETY: the box made above, which no wait holds.
                drop(unsafe { Box::from_raw(context) });
                return Err(std::io::Error::other(error));
            }
        };
        let pool = Arc::new(PoolWait(wait));
        // SAFETY: the box made above, which no callback reads before the wait
        // is armed below.
        unsafe { (*context).pool = Some(Arc::clone(&pool)) };
        let handle = HANDLE(process.0.as_raw_handle());
        // SAFETY: a wait just made, and a handle that `_process` keeps open
        // until the wait is disarmed; no time out.
        unsafe { SetThreadpoolWait(wait, Some(handle), None) };
        Ok(Self(ManuallyDrop::new(Armed {
            pool,
            context,
            _process: process,
        })))
    }

    /// Ends the wait, as its drop does, and says whether it was met.
    #[must_use = "a wait that was met leaves what it told to be taken"]
    pub fn end(self) -> Met {
        let mut ending = ManuallyDrop::new(self);
        // SAFETY: taken once: `ending` is never used or dropped after.
        unsafe { ManuallyDrop::take(&mut ending.0) }.end()
    }
}

impl Armed {
    /// Disarms the wait and lets go of it, waiting for no callback.
    fn end(self) -> Met {
        // The wait was set, once, as it was made, so FALSE says that "a
        // callback is in progress or about to commence", or has run, and
        // TRUE that it was cancelled, and none will be
        // (https://learn.microsoft.com/en-us/windows/win32/api/threadpoolapiset/nf-threadpoolapiset-setthreadpoolwaitex).
        // SAFETY: the wait `pool` keeps open while this value holds it.
        let cancelled = unsafe { SetThreadpoolWaitEx(self.pool.0, None, None, None) };
        let met = if cancelled.as_bool() {
            // SAFETY: the box `start` made, which no callback took or will.
            drop(unsafe { Box::from_raw(self.context) });
            Met::No
        } else {
            Met::Yes
        };
        // Before the process the wait was on.
        drop(self.pool);
        met
    }
}

impl Drop for ExitWait {
    fn drop(&mut self) {
        // SAFETY: taken once: this value is never used again.
        let armed = unsafe { ManuallyDrop::take(&mut self.0) };
        let _met = armed.end();
    }
}

/// This process, for a process it starts to wait for its end, and nothing
/// else.
///
/// # Errors
///
/// The duplication's error.
pub fn own_to_wait_on() -> io::Result<OwnedHandle> {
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

#[cfg(test)]
mod tests {
    use super::{ExitWait, Exiting, Met, PROCESS_NAME_WIN32, QueryHandle, image};
    use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
    use std::time::Duration;
    use windows::Win32::Foundation::{E_ACCESSDENIED, HANDLE};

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
        let short = image(handle.handle(), PROCESS_NAME_WIN32, 4);
        assert_eq!(short.expect("the image"), path.to_string_lossy());
    }

    /// The path as a process started is what Windows kept of it, by its
    /// device, where the full path is asked of the file system: only that one
    /// names a file renamed since.
    #[test]
    fn only_the_full_path_is_asked_of_the_file_system() {
        let folder = verbatim_test_temp::TempFolder::new("image-renamed");
        let (first, second) = (folder.path().join("a.exe"), folder.path().join("b.exe"));
        let system = std::env::var_os("SystemRoot").expect("Windows' folder");
        let sort = std::path::Path::new(&system).join("System32\\sort.exe");
        std::fs::copy(sort, &first).expect("a copy of sort");
        let (mut child, process) = started(&first);
        std::fs::rename(&first, &second).expect("a running program's file is renamed");
        let read = (process.image_at_start(), process.image());
        drop(child.stdin.take());
        child.wait().expect("the child ends");
        let (kept, asked) = (read.0.expect("a path"), read.1.expect("a path"));
        assert!(kept.starts_with("\\Device\\"), "{kept}");
        assert!(kept.ends_with("\\a.exe"), "{kept}");
        assert!(asked.ends_with("\\b.exe"), "{asked}");
    }

    /// The path a program's name is made from is read of a process that has
    /// ended while it is held; one that denies this process access is not
    /// opened, so there is nothing to ask its path of.
    #[test]
    fn an_ended_process_still_gives_its_path_and_one_that_denies_access_is_not_opened() {
        let (mut child, process) = sort();
        denies_all(&child);
        verbatim_test_temp::give_up_debugging();
        assert_eq!(QueryHandle::open(child.id()).err(), Some(E_ACCESSDENIED.0));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
        assert_eq!(process.has_exited(), Ok(true));
        let path = process.image_at_start().expect("a path");
        assert!(path.to_lowercase().ends_with("\\sort.exe"), "{path}");
    }

    /// Has `child` deny every access asked for from now on.
    fn denies_all(child: &std::process::Child) {
        use std::os::windows::io::AsRawHandle as _;
        use windows::Win32::Security::{
            ACL, ACL_REVISION, DACL_SECURITY_INFORMATION, InitializeAcl,
            InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR,
            SetKernelObjectSecurity, SetSecurityDescriptorDacl,
        };

        /// `winnt.h`'s, the only one there is.
        const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

        let mut list = ACL::default();
        let size = u32::try_from(size_of::<ACL>()).expect("a list's size");
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let described = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast());
        let process = HANDLE(child.as_raw_handle());
        // SAFETY: a local list, as long as it is said to be.
        unsafe { InitializeAcl(&raw mut list, size, ACL_REVISION) }.expect("an empty list");
        // SAFETY: a local descriptor.
        unsafe { InitializeSecurityDescriptor(described, SECURITY_DESCRIPTOR_REVISION) }
            .expect("a descriptor");
        // SAFETY: the two made above, the list outliving the descriptor's use.
        unsafe { SetSecurityDescriptorDacl(described, true, Some(&raw const list), false) }
            .expect("the list is the descriptor's");
        // SAFETY: the child's own handle, and the descriptor made above.
        unsafe { SetKernelObjectSecurity(process, DACL_SECURITY_INFORMATION, described) }
            .expect("the child's list is replaced");
    }

    /// Windows' `sort`, which runs until its input is closed, opened.
    fn sort() -> (std::process::Child, QueryHandle) {
        started(std::path::Path::new("sort.exe"))
    }

    /// The program `path`, a `sort`, started and opened.
    fn started(path: &std::path::Path) -> (std::process::Child, QueryHandle) {
        let child = std::process::Command::new(path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a child");
        let process = QueryHandle::open(child.id()).expect("the child opens");
        (child, process)
    }

    /// A wait calls its `told` at its process's exit, which then frees what
    /// it holds, and was met.
    #[test]
    fn a_wait_tells_its_process_exit() {
        let (mut child, process) = sort();
        let (told, exits) = mpsc::channel();
        let wait =
            ExitWait::start(process.into(), move || told.send(()).expect("sent")).expect("a wait");
        drop(child.stdin.take());
        assert_eq!(exits.recv_timeout(Duration::from_secs(10)), Ok(()));
        assert_eq!(wait.end(), Met::Yes);
        assert_eq!(
            exits.recv_timeout(Duration::from_secs(10)),
            Err(RecvTimeoutError::Disconnected)
        );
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
        assert_eq!(wait.end(), Met::No);
        assert_eq!(exits.try_recv(), Err(TryRecvError::Disconnected));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
    }

    /// A manual-reset event, not set.
    fn event() -> std::os::windows::io::OwnedHandle {
        use std::os::windows::io::FromRawHandle as _;
        // SAFETY: an unnamed event with default security, owned below.
        let event =
            unsafe { windows::Win32::System::Threading::CreateEventW(None, true, false, None) }
                .expect("an event");
        // SAFETY: a handle just made, owned by nothing else.
        unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(event.0) }
    }

    /// Each wait ended as soon as its event is set, and taken back, was met,
    /// and its `told` runs though the wait has gone; and an end waits for no
    /// `told`: the first is held until every wait, on a thread of its own, has
    /// ended.
    #[test]
    fn a_wait_once_met_is_told_though_its_event_is_reset_and_it_has_ended() {
        use std::os::windows::io::AsRawHandle as _;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::{ResetEvent, SetEvent};

        const WAITS: usize = 200;
        let bound = Duration::from_secs(10);
        let (told, came) = mpsc::channel();
        let (go, gone) = mpsc::channel::<()>();
        let mut gone = Some(gone);
        // The end of a wait on an event set, then taken back, the `number`th.
        let mut end = move |number: usize| {
            let event = event();
            let waited = Exiting::event(event.try_clone().expect("a second handle"));
            let (told, held) = (told.clone(), gone.take());
            let wait = ExitWait::start(waited, move || {
                if let Some(held) = held {
                    let _ = held.recv();
                }
                told.send(number).expect("the test waits");
            })
            .expect("a wait");
            let event = HANDLE(event.as_raw_handle());
            // SAFETY: the event this turn owns.
            unsafe { SetEvent(event) }.expect("set");
            // SAFETY: as above.
            unsafe { ResetEvent(event) }.expect("reset");
            wait.end()
        };
        let (answer, answered) = mpsc::channel();
        std::thread::spawn(move || {
            for number in 0..WAITS {
                let _ = answer.send(end(number));
            }
        });
        for _ in 0..WAITS {
            let met = answered.recv_timeout(bound);
            assert_eq!(met, Ok(Met::Yes), "an end waits for no `told`");
        }
        drop(go);
        let mut numbers: Vec<usize> = (0..WAITS)
            .map(|_| came.recv_timeout(bound).expect("told"))
            .collect();
        numbers.sort_unstable();
        assert!(numbers.into_iter().eq(0..WAITS));
    }
}
