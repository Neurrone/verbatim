//! The proof that a process is the run's: the one way to a process that may be
//! killed, crashed or held still.

use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::PoisonError;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::IsProcessInJob;
use windows::Win32::System::Threading::{PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION};

use super::{LAUNCHED, already_exited, open_process};

/// A process held open and shown, by the handle kept here, to be in the job of
/// a child [`launch`](super::launching::launch) started: a launch, or something
/// one of them started. Only [`find`] makes one. What is done to it goes
/// through that handle, so an id Windows has given another process since is
/// never acted on.
#[derive(Debug)]
pub(crate) struct LaunchedProcess {
    pid: u32,
    handle: OwnedHandle,
}

/// What the process id a request names stands for.
#[derive(Debug)]
pub(crate) enum Found {
    /// No running process.
    Gone,
    /// A process in no launched job, such as the owner's own Notepad or the
    /// desktop's `explorer.exe`, which is left alone.
    NotLaunched,
    /// A process the run started.
    Launched(LaunchedProcess),
}

/// Opens process `pid` once, with `access`, and judges it by that handle.
///
/// # Errors
///
/// Returns an error if the process exists but cannot be opened.
pub(crate) fn find(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> io::Result<Found> {
    let Some(handle) = open_process(pid, access | PROCESS_QUERY_LIMITED_INFORMATION)? else {
        return Ok(Found::Gone);
    };
    let process = LaunchedProcess { pid, handle };
    Ok(if process.has_exited() {
        Found::Gone
    } else if process.is_in_a_launched_job() {
        Found::Launched(process)
    } else {
        Found::NotLaunched
    })
}

/// [`find`], for a request that is refused for a process the run did not
/// start: `None` when it has exited.
///
/// # Errors
///
/// As [`find`], and when the process is in no launched job.
pub(crate) fn find_to(
    act: &str,
    pid: u32,
    access: PROCESS_ACCESS_RIGHTS,
) -> io::Result<Option<LaunchedProcess>> {
    match find(pid, access)? {
        Found::Gone => Ok(None),
        Found::Launched(process) => Ok(Some(process)),
        Found::NotLaunched => Err(io::Error::other(format!(
            "process {pid} is not in the job of a program the agent launched, so it was not {act}"
        ))),
    }
}

impl LaunchedProcess {
    /// Its process id, which stays its own while this is held.
    pub(crate) fn pid(&self) -> u32 {
        self.pid
    }

    /// The handle it was judged by, open while this is held.
    pub(super) fn handle(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    /// Whether it has exited since.
    pub(super) fn has_exited(&self) -> bool {
        already_exited(self.handle())
    }

    fn is_in_a_launched_job(&self) -> bool {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        launched.values().any(|entry| {
            let mut result = windows::core::BOOL(0);
            // SAFETY: both handles are open for the call; `result` is a local.
            unsafe {
                IsProcessInJob(
                    self.handle(),
                    Some(HANDLE(entry.job.as_raw_handle())),
                    &raw mut result,
                )
            }
            .is_ok_and(|()| result.as_bool())
        })
    }
}

/// Whether process `pid` is in the job of a child
/// [`launch`](super::launching::launch) started. A process that cannot be
/// opened is in none, whatever the cause: each caller then leaves it alone, or
/// counts its window as foreign.
pub(crate) fn in_launched_job(pid: u32) -> bool {
    matches!(
        find(pid, PROCESS_QUERY_LIMITED_INFORMATION),
        Ok(Found::Launched(_))
    )
}
