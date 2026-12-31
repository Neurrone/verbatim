//! The process handles that the guardian and a launch hold, the processes that another
//! started, and handles to this process.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle as _, OwnedHandle};
use std::path::PathBuf;
use std::time::Duration;

use verbatim_recording::{before, recorder::Recorder};
use verbatim_win32::process::QueryHandle;
use verbatim_windows_calls::api::Told;
use verbatim_windows_calls::api::passed::GenerationApi as _;
use windows::Win32::Foundation::{
    DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, ERROR_NO_MORE_FILES, FILETIME, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessId, GetProcessTimes, PROCESS_ACCESS_RIGHTS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, WaitForSingleObject,
};

use super::calls::{Ended, calls};
use crate::ExitRead;
use crate::guardian::raw;
use crate::overlapped::win32_error;

/// The system's time now, as a `FILETIME`'s 100-nanosecond count, the unit
/// of a process's creation time: what a launch records just before it
/// opens the instance pipe, to check that the holder it then names was
/// created before (ADR 0010, "The guardian").
#[must_use]
pub fn system_time() -> u64 {
    // SAFETY: no arguments; reads the system's clock.
    let now = unsafe { GetSystemTimePreciseAsFileTime() };
    filetime(now)
}

fn filetime(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// The rights a process is opened with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// To wait for its exit and read its creation time, image and exit
    /// code.
    Watch,
    /// To watch it and end it.
    WatchAndEnd,
}

impl Access {
    pub(super) const fn rights(self) -> PROCESS_ACCESS_RIGHTS {
        match self {
            Self::Watch => {
                PROCESS_ACCESS_RIGHTS(PROCESS_SYNCHRONIZE.0 | PROCESS_QUERY_LIMITED_INFORMATION.0)
            }
            Self::WatchAndEnd => PROCESS_ACCESS_RIGHTS(
                PROCESS_SYNCHRONIZE.0 | PROCESS_QUERY_LIMITED_INFORMATION.0 | PROCESS_TERMINATE.0,
            ),
        }
    }
}

impl Told for Access {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Watch => "watch",
            Self::WatchAndEnd => "watch_and_end",
        }
        .into()
    }
}

/// A process handle the guardian or a launch holds.
#[derive(Debug)]
pub struct ProcessHandle {
    pub(super) handle: QueryHandle,
    /// What it was launched or opened by, and each call on it is written by.
    pub(super) recorder: &'static Recorder,
}

/// Held by what records this process so far.
impl From<QueryHandle> for ProcessHandle {
    fn from(process: QueryHandle) -> Self {
        Self {
            handle: process,
            recorder: before::recorder(),
        }
    }
}

impl ProcessHandle {
    /// This process, opened to be watched by a process it starts, which
    /// inherits the handle.
    ///
    /// # Errors
    ///
    /// The duplication's error.
    pub fn own() -> io::Result<Self> {
        own_with(Access::Watch.rights()).map(|own| QueryHandle::from(own).into())
    }

    /// Takes a process handle this process inherited, as its value.
    ///
    /// # Safety
    ///
    /// `value` must be a process handle this process inherited and that
    /// nothing else owns, taken once.
    ///
    /// # Errors
    ///
    /// The value names no open handle.
    pub unsafe fn inherited(value: usize) -> io::Result<Self> {
        // SAFETY: the caller's promise.
        let owned = unsafe { take_inherited(value) }?;
        Ok(QueryHandle::from(owned).into())
    }

    /// Opens process `pid` with `access`, by what records this process so far: for a
    /// launch before it has a recorder, and for the recording process, which has none.
    ///
    /// # Errors
    ///
    /// As [`Self::open_recorded`].
    pub fn open(pid: u32, access: Access) -> io::Result<Self> {
        Self::open_recorded(pid, access, before::recorder())
    }

    /// Opens process `pid` with `access`: a line of `recorder`, as the calls on it are.
    ///
    /// # Errors
    ///
    /// The open's error: a process gone, or one that refuses the rights.
    pub fn open_recorded(
        pid: u32,
        access: Access,
        recorder: &'static Recorder,
    ) -> io::Result<Self> {
        calls(recorder).open(pid, access)
    }

    /// The process's id.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn pid(&self) -> io::Result<u32> {
        // SAFETY: the process this value holds, opened to query.
        match unsafe { GetProcessId(HANDLE(self.handle.as_raw_handle())) } {
            0 => Err(io::Error::last_os_error()),
            pid => Ok(pid),
        }
    }

    /// The process's creation time, as [`system_time`] counts.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn created(&self) -> io::Result<u64> {
        calls(self.recorder).created(self)
    }

    /// The full path of the process's executable.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn image(&self) -> io::Result<PathBuf> {
        calls(self.recorder).image(self).map(PathBuf::from)
    }

    /// Ends the process with `code`, without waiting for its exit.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        calls(self.recorder).end(Ended::Process(self), code)
    }

    /// Whether it has exited, and with what code ([`ExitRead`]).
    #[must_use]
    pub fn exit(&self) -> ExitRead {
        calls(self.recorder).exit(self)
    }

    /// Waits up to `within` for the process's exit, as a launch waits for
    /// a holder it asked or ended: whether it exited.
    ///
    /// # Errors
    ///
    /// The wait's error.
    pub fn wait_exit(&self, within: Duration) -> io::Result<bool> {
        let limit = u32::try_from(within.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the process this value holds, opened to synchronize.
        let waited = unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), limit) };
        if waited == WAIT_OBJECT_0 {
            Ok(true)
        } else if waited == WAIT_TIMEOUT {
            Ok(false)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Whether a debugger is attached to the process.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn debugged(&self) -> io::Result<bool> {
        calls(self.recorder).debugged(self)
    }

    /// Its handle, for a wait or a snapshot.
    #[must_use]
    pub const fn handle(&self) -> &QueryHandle {
        &self.handle
    }
}

/// A process that an ended holder of the instance pipe started, found by
/// [`children`].
#[derive(Debug)]
pub enum Child {
    /// Opened to be watched.
    Watched {
        /// Its id.
        pid: u32,
        /// Its handle.
        process: ProcessHandle,
    },
    /// Listed, but not opened: gone already, or refusing the rights.
    Unopened {
        /// Its id.
        pid: u32,
        /// The open's error.
        error: io::Error,
    },
}

/// The processes `parent` started that a snapshot of every process lists
/// now: what a launch waits for after it ends a holder, since the holder's
/// kill-on-close job ends its Core only as the holder's handles close, and
/// that Core exits after it, still serving the control pipe a new Core
/// needs (ADR 0010, "The guardian"). A process naming
/// `parent`'s pid is kept only if it was created after `parent` and before
/// the snapshot: the pid is unique while `parent`'s handle is held, so an
/// earlier process of that pid made none of them, and a process made after
/// the snapshot under a freed pid is not the one listed. Its children's
/// own children are not listed: none holds a name a new generation needs.
///
/// # Errors
///
/// The snapshot's error, or `parent`'s id or creation time unread.
pub fn children(parent: &ProcessHandle) -> io::Result<Vec<Child>> {
    let (pid, parent_created) = (parent.pid()?, parent.created()?);
    let taken = system_time();
    let listed = every_parent()?;
    let mut found = Vec::new();
    for &(child, _) in listed.iter().filter(|&&(_, of)| of == pid) {
        let process = match ProcessHandle::open(child, Access::Watch) {
            Ok(process) => process,
            Err(error) => {
                found.push(Child::Unopened { pid: child, error });
                continue;
            }
        };
        match process.created() {
            Ok(created) if created >= parent_created && created < taken => {
                found.push(Child::Watched {
                    pid: child,
                    process,
                });
            }
            // Another process under a reused pid: no child of `parent`.
            Ok(_) => {}
            Err(error) => found.push(Child::Unopened { pid: child, error }),
        }
    }
    Ok(found)
}

/// Every process a snapshot lists: its id and its parent's.
fn every_parent() -> io::Result<Vec<(u32, u32)>> {
    // SAFETY: snapshots every process; the handle is owned below.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(win32_error)?;
    // SAFETY: a valid handle just returned, owned by nothing else.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).map_err(io::Error::other)?,
        ..Default::default()
    };
    // SAFETY: the snapshot this function holds; `entry` is a local whose
    // size field is set.
    unsafe { Process32FirstW(raw(&snapshot), &raw mut entry) }.map_err(win32_error)?;
    let mut listed = Vec::new();
    loop {
        listed.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as for the first entry.
        match unsafe { Process32NextW(raw(&snapshot), &raw mut entry) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(listed),
            Err(error) => return Err(win32_error(error)),
        }
    }
}

/// The raw value of `handle`, for logging.
#[must_use]
pub fn handle_value(handle: &OwnedHandle) -> usize {
    handle.as_raw_handle().expose_provenance()
}

/// This process, for a process it starts to wait for its end, and nothing
/// else.
///
/// # Errors
///
/// The duplication's error.
pub(crate) fn own_to_wait_on() -> io::Result<OwnedHandle> {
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

/// Takes a handle this process inherited, as its value, making it no
/// longer inheritable.
///
/// # Safety
///
/// `value` must be a handle this process inherited and that nothing else
/// owns, taken once.
///
/// # Errors
///
/// The value names no open handle.
pub unsafe fn take_inherited(value: usize) -> io::Result<OwnedHandle> {
    let handle = HANDLE(std::ptr::with_exposed_provenance_mut(value));
    let mut flags = 0_u32;
    // SAFETY: only reads the handle table, failing for a value that names
    // no open handle.
    unsafe { windows::Win32::Foundation::GetHandleInformation(handle, &raw mut flags) }
        .map_err(win32_error)?;
    // SAFETY: an open handle, which the caller promises nothing else owns.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    crate::inherited::set_inheritable(&[handle], false)?;
    Ok(owned)
}

/// The creation time of the process `process` holds, as [`system_time`]
/// counts, the key a recording's `exit` line names it by.
///
/// # Errors
///
/// The read's error.
pub(super) fn created_of(process: &impl AsRawHandle) -> io::Result<u64> {
    let mut created = FILETIME::default();
    let (mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: a process handle its owner keeps open for the call, with
    // the right to query; each out pointer is a local.
    unsafe {
        GetProcessTimes(
            HANDLE(process.as_raw_handle()),
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .map_err(win32_error)?;
    Ok(filetime(created))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::guardian::job::GenerationJob;

    /// A process this test's process started is among its children,
    /// watched, and its exit is seen through the handle `children` gives.
    #[test]
    fn a_started_process_is_listed_among_its_parents_children() {
        let job = GenerationJob::create().expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (_process, pid) = job
            .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
            .expect("started");
        let own = ProcessHandle::own().expect("this process");
        let children = children(&own).expect("the children");
        let watched = children
            .iter()
            .find_map(|child| match child {
                Child::Watched {
                    pid: listed,
                    process,
                } if *listed == pid => Some(process),
                Child::Watched { .. } | Child::Unopened { .. } => None,
            })
            .unwrap_or_else(|| panic!("{children:?} lacks {pid}"));
        job.terminate(77).expect("ended");
        assert!(watched.wait_exit(Duration::from_secs(5)).expect("the wait"));
        assert!(matches!(watched.exit(), ExitRead::Exited(77)));
    }
}
