//! What Windows says of a process by its id, read with local calls: whether
//! it runs, when it was created and its executable, as the readers tell
//! Core of a process they meet (`verbatim_model::peer::Running`); and a
//! wait for processes' exits ([`open_to_wait`], [`wait_any`]), as a
//! reader's waiter thread makes it.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, FILETIME,
    HANDLE, STILL_ACTIVE, WAIT_FAILED, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess,
    PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, SetEvent, WaitForMultipleObjects,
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

/// What Windows says of process `pid`. Local calls.
#[must_use]
pub fn read_process(pid: u32) -> ProcessRead {
    let handle = match open(pid, PROCESS_QUERY_LIMITED_INFORMATION) {
        Open::Opened(handle) => handle,
        Open::Refused => return ProcessRead::Refused,
        Open::NoProcess => return ProcessRead::Ended,
        Open::Failed(error) => return ProcessRead::Failed(error),
    };
    let read = read_open(handle);
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(handle) };
    read
}

/// [`read_process`] of a process just opened.
fn read_open(handle: HANDLE) -> ProcessRead {
    let mut code = 0u32;
    // SAFETY: an open handle with query access and a local out-parameter.
    if let Err(error) = unsafe { GetExitCodeProcess(handle, &raw mut code) } {
        return ProcessRead::Failed(error);
    }
    if code != STILL_ACTIVE.0.cast_unsigned() {
        return ProcessRead::Ended;
    }
    let created = match created(handle) {
        Ok(created) => created,
        Err(error) => return ProcessRead::Failed(error),
    };
    match image(handle, MAX_PATH) {
        Ok(image) => ProcessRead::Running { created, image },
        Err(error) => ProcessRead::Failed(error),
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

/// A process opened to wait for its exit ([`wait_any`]).
#[derive(Debug)]
pub struct Exiting(OwnedHandle);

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
pub fn open_to_wait(pid: u32, created: u64) -> Opened {
    let handle = match open(pid, PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION) {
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

/// How many processes one [`wait_any`] waits on beside its wake:
/// `WaitForMultipleObjects`'s limit of 64 handles, less the wake.
pub const MOST_WAITED: usize = 63;

/// What a waiter waits on beside its processes, set by another thread to
/// wake it: an auto-reset event.
#[derive(Debug)]
pub struct Wake(OwnedHandle);

impl Wake {
    /// A new wake, not set.
    ///
    /// # Errors
    ///
    /// The error when the event cannot be made.
    pub fn new() -> std::io::Result<Self> {
        // SAFETY: an unnamed auto-reset event, not set, with no security
        // attributes.
        let event =
            unsafe { CreateEventW(None, false, false, None) }.map_err(std::io::Error::other)?;
        // SAFETY: a handle just made, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    /// Wakes the waiter.
    pub fn set(&self) {
        // SAFETY: the event this value owns, open for its life.
        let _ = unsafe { SetEvent(HANDLE(self.0.as_raw_handle())) };
    }
}

/// What ended a [`wait_any`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The wake was set.
    Woken,
    /// This process, by its place in the slice waited on, has exited.
    Exited(usize),
}

/// Waits until `wake` is set or one of `processes`, at most
/// [`MOST_WAITED`], exits; the wake first when both are.
///
/// # Errors
///
/// The error when the wait fails, or when `processes` holds more than
/// [`MOST_WAITED`].
pub fn wait_any(wake: &Wake, processes: &[Exiting]) -> std::io::Result<Waited> {
    if processes.len() > MOST_WAITED {
        return Err(std::io::Error::other("more processes than one wait takes"));
    }
    let mut handles = Vec::with_capacity(processes.len().saturating_add(1));
    handles.push(HANDLE(wake.0.as_raw_handle()));
    handles.extend(
        processes
            .iter()
            .map(|process| HANDLE(process.0.as_raw_handle())),
    );
    // SAFETY: every handle is open, owned by `wake` or `processes`, which
    // outlive the wait.
    let waited = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
    if waited == WAIT_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    // A result below `WAIT_OBJECT_0` wraps to a large index, which is
    // answered as an unknown result below.
    let at =
        usize::try_from(waited.0.wrapping_sub(WAIT_OBJECT_0.0)).map_err(std::io::Error::other)?;
    match at.checked_sub(1) {
        None => Ok(Waited::Woken),
        Some(index) if index < processes.len() => Ok(Waited::Exited(index)),
        Some(_) => Err(std::io::Error::other(format!(
            "a wait ended with {}",
            waited.0
        ))),
    }
}

/// What an application is called, by its executable's path: the file's
/// name in lower case, without `.exe` in any case, such as `explorer` for
/// `Explorer.EXE`, as NVDA names an application's module.
#[must_use]
pub fn identity(image: &str) -> String {
    let file = image.rsplit('\\').next().unwrap_or(image).to_lowercase();
    match file.strip_suffix(".exe") {
        Some(stem) => stem.to_owned(),
        None => file,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Open, Opened, PROCESS_QUERY_LIMITED_INFORMATION, ProcessRead, Waited, Wake, identity,
        image, open, open_failed, open_to_wait, read_process, wait_any,
    };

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

    /// A process is waited on until it exits, and the wake ends a wait
    /// first; a process opened with another creation time has exited. The
    /// child, Windows' `sort`, runs until the test closes its input.
    #[test]
    fn a_wait_ends_at_its_wake_or_a_process_exit() {
        let mut child = std::process::Command::new("sort.exe")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a child");
        let ProcessRead::Running { created, .. } = read_process(child.id()) else {
            panic!("the child does not run");
        };
        assert!(matches!(
            open_to_wait(child.id(), created + 1),
            Opened::Exited
        ));
        let Opened::Running(exiting) = open_to_wait(child.id(), created) else {
            panic!("the child cannot be waited on");
        };
        let wake = Wake::new().expect("a wake");
        wake.set();
        let processes = [exiting];
        assert_eq!(wait_any(&wake, &processes).expect("waited"), Waited::Woken);
        drop(child.stdin.take());
        assert_eq!(
            wait_any(&wake, &processes).expect("waited"),
            Waited::Exited(0)
        );
        child.wait().expect("the child ends");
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
