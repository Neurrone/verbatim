//! What Windows says of a process by its id, read with local calls: whether
//! it runs, when it was created and its executable, as the readers tell
//! Core of a process they meet (`verbatim_model::peer::Running`); and a
//! wait for processes' exits ([`open_to_wait`], [`wait_any`]), as a
//! reader's waiter thread makes it.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, FILETIME, HANDLE, STILL_ACTIVE, WAIT_FAILED, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, SetEvent,
    WaitForMultipleObjects,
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
}

/// What Windows says of process `pid`. Local calls.
#[must_use]
pub fn read_process(pid: u32) -> ProcessRead {
    // SAFETY: OpenProcess with a query-only right fails safely; the handle
    // is closed below.
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => handle,
        Err(error) if error.code() == E_ACCESSDENIED => return ProcessRead::Refused,
        Err(_) => return ProcessRead::Ended,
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
    if unsafe { GetExitCodeProcess(handle, &raw mut code) }.is_err()
        || code != STILL_ACTIVE.0.cast_unsigned()
    {
        return ProcessRead::Ended;
    }
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: an open handle and four local out-parameters.
    if unsafe { GetProcessTimes(handle, created, exited, kernel, user) }.is_err() {
        return ProcessRead::Ended;
    }
    let mut image = [0u16; 1024];
    let mut length = u32::try_from(image.len()).unwrap_or(0);
    let buffer = PWSTR(image.as_mut_ptr());
    // SAFETY: an open handle, and a buffer of the length given.
    if unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer, &raw mut length) }
        .is_err()
    {
        return ProcessRead::Ended;
    }
    let length = usize::try_from(length).unwrap_or(0).min(image.len());
    ProcessRead::Running {
        created: u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime),
        image: String::from_utf16_lossy(&image[..length]),
    }
}

/// A process opened to wait for its exit ([`wait_any`]).
#[derive(Debug)]
pub struct Exiting(OwnedHandle);

/// What became of opening a process to wait for its exit.
#[derive(Debug)]
pub enum Opened {
    /// It runs, and is the process created at the time asked.
    Running(Exiting),
    /// It has exited, or its id names a process created since.
    Exited,
    /// Windows lets this process not open it.
    Refused,
}

/// Opens process `pid`, created at `created` in Windows' count of 100
/// nanoseconds, to wait for its exit. Local calls.
#[must_use]
pub fn open_to_wait(pid: u32, created: u64) -> Opened {
    let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: OpenProcess fails safely; the handle is owned below.
    let handle = match unsafe { OpenProcess(rights, false, pid) } {
        Ok(handle) => handle,
        Err(error) if error.code() == E_ACCESSDENIED => return Opened::Refused,
        Err(_) => return Opened::Exited,
    };
    // SAFETY: a handle just opened, owned by nothing else.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    match read_open(handle) {
        ProcessRead::Running { created: now, .. } if now == created => {
            Opened::Running(Exiting(owned))
        }
        ProcessRead::Running { .. } | ProcessRead::Ended | ProcessRead::Refused => Opened::Exited,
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
    let mut handles = Vec::with_capacity(processes.len() + 1);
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
    let at = waited.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    match at {
        0 => Ok(Waited::Woken),
        at if at <= processes.len() => Ok(Waited::Exited(at - 1)),
        _ => Err(std::io::Error::other(format!(
            "a wait ended with {}",
            waited.0
        ))),
    }
}

/// What an application is called, by its executable's path: the file's
/// name without `.exe`, in lower case, such as `explorer`.
#[must_use]
pub fn identity(image: &str) -> String {
    let file = image.rsplit('\\').next().unwrap_or(image);
    file.strip_suffix(".exe").unwrap_or(file).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::{
        Opened, ProcessRead, Waited, Wake, identity, open_to_wait, read_process, wait_any,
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

    /// A process is waited on until it exits, and the wake ends a wait
    /// first; a process opened with another creation time has exited.
    #[test]
    fn a_wait_ends_at_its_wake_or_a_process_exit() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 2 127.0.0.1 >nul"])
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
        assert_eq!(
            wait_any(&wake, &processes).expect("waited"),
            Waited::Exited(0)
        );
        child.wait().expect("the child ends");
    }

    #[test]
    fn an_identity_is_the_executables_name() {
        assert_eq!(identity(r"C:\Windows\Explorer.EXE"), "explorer.exe");
        assert_eq!(identity(r"C:\Windows\notepad.exe"), "notepad");
    }
}
