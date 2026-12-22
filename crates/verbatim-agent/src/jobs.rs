//! Watching the processes in each launched child's job object, for
//! [`Request::JobExits`](crate::protocol::Request::JobExits): every process
//! that joins the job is opened as it joins, so its image name and exit
//! code can still be read after it exits, and every exit is recorded with
//! whether Windows called it abnormal, which an unhandled exception, a
//! crash, makes it.
//!
//! One I/O completion port receives the messages of every job, and one
//! thread reads it; it blocks on the port between messages. A test that
//! needs to know a job changed waits on [`CHANGED`], which the thread
//! notifies after every message.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};

use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED};
use windows::Win32::System::JobObjects::{
    JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JobObjectAssociateCompletionPortInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    ResetEvent, SetEvent,
};

use crate::protocol::{ProcessExit, ProcessState};

/// A job message: no process in the job is running any more.
const JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO: u32 = 4;
/// A job message: a process joined the job.
const JOB_OBJECT_MSG_NEW_PROCESS: u32 = 6;
/// A job message: a process in the job exited.
const JOB_OBJECT_MSG_EXIT_PROCESS: u32 = 7;
/// A job message: a process in the job exited abnormally, on an unhandled
/// exception.
const JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS: u32 = 8;

/// What is known about one launched child's job.
#[derive(Default)]
pub(crate) struct JobRecord {
    /// The processes in the job that have not exited, each opened when it
    /// joined, with its image name.
    pub(crate) running: HashMap<u32, (Option<OwnedHandle>, String)>,
    /// The processes that have exited, in the order they exited.
    pub(crate) exits: Vec<ProcessExit>,
    /// Every process that has joined the job, in the order it joined.
    joined: Vec<u32>,
    /// Whether Windows has said no process in the job is running any more,
    /// since the last process joined it.
    pub(crate) empty: bool,
    /// A manual-reset event set at every exit in the job, for a wait that
    /// ends on one ([`failed_exit`]); made by [`watch_job`].
    exited: Option<OwnedHandle>,
}

/// Every launched child's job record, by the child's pid.
pub(crate) static JOBS: Mutex<BTreeMap<u32, JobRecord>> = Mutex::new(BTreeMap::new());

/// Notified after every job message the watching thread handles.
pub(crate) static CHANGED: Condvar = Condvar::new();

/// The completion port every job reports to, made with its watching thread
/// on first use.
fn port() -> io::Result<HANDLE> {
    static PORT: OnceLock<Result<usize, String>> = OnceLock::new();
    PORT.get_or_init(|| {
        // SAFETY: a new port, not associated with any file handle.
        let port = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
            .map_err(|error| error.to_string())?;
        let raw = port.0 as usize;
        std::thread::Builder::new()
            .name("verbatim-agent-jobs".to_owned())
            .spawn(move || watch(HANDLE(raw as *mut _)))
            .map_err(|error| error.to_string())?;
        Ok(raw)
    })
    .clone()
    .map(|raw| HANDLE(raw as *mut _))
    .map_err(io::Error::other)
}

/// Has `job`, the job of the child `pid` is being launched into, report to
/// the port under `pid`, before the child is assigned to it, so the child
/// joining is reported too.
pub(crate) fn watch_job(job: &OwnedHandle, pid: u32) -> io::Result<()> {
    // SAFETY: an unnamed manual-reset event, not set; owned below.
    let exited = unsafe { CreateEventW(None, true, false, None) }.map_err(io::Error::other)?;
    // SAFETY: a handle just created, owned here alone.
    let exited = unsafe { OwnedHandle::from_raw_handle(exited.0) };
    JOBS.lock().unwrap_or_else(PoisonError::into_inner).insert(
        pid,
        JobRecord {
            exited: Some(exited),
            ..JobRecord::default()
        },
    );
    let association = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
        CompletionKey: pid as usize as *mut _,
        CompletionPort: port()?,
    };
    // SAFETY: `association` is the structure this information class takes,
    // passed with its size; the job handle is open.
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectAssociateCompletionPortInformation,
            (&raw const association).cast(),
            u32::try_from(size_of::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>()).unwrap_or(u32::MAX),
        )
    }
    .map_err(io::Error::other)
}

/// The watching thread: reads the port for as long as the agent runs.
fn watch(port: HANDLE) {
    loop {
        let mut message = 0u32;
        let mut key = 0usize;
        let mut overlapped: *mut OVERLAPPED = std::ptr::null_mut();
        // SAFETY: every out-parameter is a local of the right type.
        let read = unsafe {
            GetQueuedCompletionStatus(
                port,
                &raw mut message,
                &raw mut key,
                &raw mut overlapped,
                INFINITE,
            )
        };
        if read.is_err() {
            continue;
        }
        let root = u32::try_from(key).unwrap_or(0);
        // A job message carries the process id in place of the overlapped
        // structure's address.
        let pid = u32::try_from(overlapped as usize).unwrap_or(0);
        let mut jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(record) = jobs.get_mut(&root) {
            match message {
                JOB_OBJECT_MSG_NEW_PROCESS => {
                    record.empty = false;
                    let handle = open(pid);
                    let image = handle
                        .as_ref()
                        .and_then(crate::process::image_name_of)
                        .unwrap_or_else(|| "(exited before it could be opened)".to_owned());
                    record.running.insert(pid, (handle, image));
                    record.joined.push(pid);
                }
                JOB_OBJECT_MSG_EXIT_PROCESS | JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS => {
                    let entry = record
                        .running
                        .remove(&pid)
                        .unwrap_or((None, "(not seen joining)".to_owned()));
                    record.exits.push(exit_of(
                        pid,
                        entry,
                        message == JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS,
                    ));
                }
                // Windows sends no exit message for a process ended by
                // terminating its job, only this one once the job is empty:
                // every process still recorded as running has ended.
                JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO => {
                    let mut ended: Vec<_> = record.running.drain().collect();
                    ended.sort_by_key(|(pid, _)| *pid);
                    for (pid, entry) in ended {
                        record.exits.push(exit_of(pid, entry, false));
                    }
                    record.empty = true;
                }
                _ => {}
            }
            let exit = matches!(
                message,
                JOB_OBJECT_MSG_EXIT_PROCESS
                    | JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS
                    | JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO
            );
            if exit && let Some(event) = &record.exited {
                // SAFETY: an open event handle, set under the lock that
                // `failed_exit` resets it under, so no exit is missed.
                let _ = unsafe { SetEvent(HANDLE(event.as_raw_handle())) };
            }
        }
        drop(jobs);
        CHANGED.notify_all();
    }
}

/// The exit of process `pid`, from the handle and image name recorded as
/// it joined.
fn exit_of(
    pid: u32,
    (handle, image): (Option<OwnedHandle>, String),
    abnormal: bool,
) -> ProcessExit {
    let exit_code = handle.as_ref().and_then(|handle| {
        match crate::process::exit_state(HANDLE(handle.as_raw_handle())) {
            Ok(ProcessState::Exited { exit_code }) => exit_code,
            _ => None,
        }
    });
    ProcessExit {
        pid,
        image,
        exit_code,
        abnormal,
    }
}

/// Opens `pid` to read its image name and exit code later.
fn open(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: a query-and-wait open of a plain process id; the handle is
    // owned below.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }
    .ok()?;
    // SAFETY: a handle just opened, owned here alone.
    Some(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// A handle to the event set at every exit in the job of the launched
/// child `pid`, for a wait to include; `None` when the agent did not
/// launch it.
pub(crate) fn exit_event(pid: u32) -> Option<OwnedHandle> {
    let jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    jobs.get(&pid)?.exited.as_ref()?.try_clone().ok()
}

/// The first process other than `pid` itself that exited abnormally or with
/// a code other than 0 in the job of the launched child `pid`, after
/// resetting [`exit_event`]'s event, under the lock its watcher sets it
/// under: an exit after this read sets it again.
pub(crate) fn failed_exit(pid: u32) -> Option<ProcessExit> {
    let jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    let record = jobs.get(&pid)?;
    if let Some(event) = &record.exited {
        // SAFETY: an open event handle.
        let _ = unsafe { ResetEvent(HANDLE(event.as_raw_handle())) };
    }
    record
        .exits
        .iter()
        .find(|exit| exit.pid != pid && (exit.abnormal || exit.exit_code != Some(0)))
        .cloned()
}

/// The exit code recorded of `pid`, the last process of that id to exit in any
/// launched child's job; `None` where none did or it could not be read.
pub(crate) fn exit_code(pid: u32) -> Option<i32> {
    let jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    let exits = jobs
        .values()
        .rev()
        .flat_map(|record| record.exits.iter().rev());
    exits
        .filter(|exit| exit.pid == pid)
        .find_map(|exit| exit.exit_code)
}

/// The processes that have exited in the job of the launched child `pid`.
///
/// # Errors
///
/// Returns an error when the agent did not launch `pid`, or has forgotten
/// it.
pub(crate) fn exits(pid: u32) -> io::Result<Vec<ProcessExit>> {
    JOBS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&pid)
        .map(|record| record.exits.clone())
        .ok_or_else(|| io::Error::other(format!("the agent did not launch process {pid}")))
}

/// Waits up to `timeout` for Windows to say that no process in the job of
/// the launched child `pid` is running any more, on the job watcher's
/// notifications, and returns every exit in the job, in the order the
/// processes exited.
///
/// # Errors
///
/// Returns an error when the agent did not launch `pid`, or when processes
/// are still running in its job once the wait runs out, naming them.
pub(crate) fn wait_until_empty(
    pid: u32,
    timeout: std::time::Duration,
) -> io::Result<Vec<ProcessExit>> {
    let jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    let (jobs, _) = CHANGED
        .wait_timeout_while(jobs, timeout, |jobs| {
            jobs.get(&pid).is_some_and(|record| !record.empty)
        })
        .unwrap_or_else(PoisonError::into_inner);
    let record = jobs
        .get(&pid)
        .ok_or_else(|| io::Error::other(format!("the agent did not launch process {pid}")))?;
    if record.empty {
        return Ok(record.exits.clone());
    }
    let running: Vec<(u32, &str)> = record
        .running
        .iter()
        .map(|(pid, (_, image))| (*pid, image.as_str()))
        .collect();
    Err(io::Error::other(format!(
        "processes in the job of {pid} were still running {timeout:?} later: {running:?}"
    )))
}

/// Waits up to `timeout` for a process whose image is `image` and that
/// is new ([`newly_joined`]) to be running in the job of the launched
/// child `pid`, on the job watcher's notifications, and returns its id
/// with every process that joined the job before it, running or exited.
///
/// # Errors
///
/// Returns an error when the agent did not launch `pid`, or when no such
/// process has joined once the wait runs out, naming those running.
pub(crate) fn wait_for_joined(
    pid: u32,
    image: &str,
    known: &[u32],
    timeout: std::time::Duration,
) -> io::Result<(u32, Vec<u32>)> {
    let jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    let (jobs, _) = CHANGED
        .wait_timeout_while(jobs, timeout, |jobs| {
            jobs.get(&pid)
                .is_some_and(|record| newly_joined(record, image, known).is_none())
        })
        .unwrap_or_else(PoisonError::into_inner);
    let record = jobs
        .get(&pid)
        .ok_or_else(|| io::Error::other(format!("the agent did not launch process {pid}")))?;
    newly_joined(record, image, known).ok_or_else(|| {
        let running: Vec<(u32, &str)> = record
            .running
            .iter()
            .map(|(pid, (_, image))| (*pid, image.as_str()))
            .collect();
        io::Error::other(format!(
            "no new {image} joined the job of {pid} within {timeout:?}; running: {running:?}"
        ))
    })
}

/// The first process of `record`'s job, in join order, whose image is
/// `image`, that is still running, and that joined more times than
/// `known` names its id, with every process that joined before it: so a
/// process Windows gave a known process's id again, once that one had
/// exited, is new (Claude, 2026-12-20). Its running entry is its last
/// join, since the entry of an earlier one went at that one's exit.
fn newly_joined(record: &JobRecord, image: &str, known: &[u32]) -> Option<(u32, Vec<u32>)> {
    let mut seen: HashMap<u32, usize> = HashMap::new();
    record.joined.iter().enumerate().find_map(|(index, id)| {
        let times = seen.entry(*id).or_default();
        *times += 1;
        let last = !record.joined[index + 1..].contains(id);
        let running = record
            .running
            .get(id)
            .is_some_and(|(_, name)| name.eq_ignore_ascii_case(image));
        let new = *times > known.iter().filter(|known| *known == id).count();
        (last && running && new).then(|| (*id, record.joined[..index].to_vec()))
    })
}

/// Forgets the job of the launched child `pid`.
pub(crate) fn forget(pid: u32) {
    JOBS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&pid);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exit(pid: u32, exit_code: Option<i32>, abnormal: bool) -> ProcessExit {
        ProcessExit {
            pid,
            image: "a.exe".to_owned(),
            exit_code,
            abnormal,
        }
    }

    /// A clean exit waits on; a crash or a failing code of another process
    /// of the job ends the wait, and the launched process's own exit is
    /// its process handle's to report.
    #[test]
    fn only_another_processs_failed_exit_ends_a_wait() {
        let launched = u32::MAX - 7;
        let record = |exits| JobRecord {
            exits,
            ..JobRecord::default()
        };
        let set = |exits| {
            JOBS.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(launched, record(exits));
        };
        set(vec![
            exit(1, Some(0), false),
            exit(launched, Some(5), false),
        ]);
        assert_eq!(failed_exit(launched), None);
        set(vec![exit(1, Some(0), false), exit(2, Some(5), false)]);
        assert_eq!(failed_exit(launched), Some(exit(2, Some(5), false)));
        set(vec![exit(3, Some(0), true)]);
        assert_eq!(failed_exit(launched), Some(exit(3, Some(0), true)));
        JOBS.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&launched);
    }

    /// The process waited for is the first new one to join: a known id
    /// does not count, unless Windows gave it again to a process that
    /// joined after the known one exited; and every process that joined
    /// before it comes with it.
    #[test]
    fn a_known_id_given_again_to_a_later_process_counts_as_new() {
        let record = |joined: Vec<u32>, running: &[(u32, &str)]| JobRecord {
            joined,
            running: running
                .iter()
                .map(|(id, image)| (*id, (None, (*image).to_owned())))
                .collect(),
            ..JobRecord::default()
        };
        let core = "core.exe";
        let started = record(vec![1, 7, 8, 9], &[(1, "g.exe"), (8, core), (9, core)]);
        assert_eq!(newly_joined(&started, core, &[7]), Some((8, vec![1, 7])));
        assert_eq!(
            newly_joined(&started, core, &[7, 8]),
            Some((9, vec![1, 7, 8]))
        );
        let waiting = record(vec![1, 7], &[(1, "g.exe"), (7, core)]);
        assert_eq!(newly_joined(&waiting, core, &[7]), None);
        let reused = record(vec![1, 7, 3, 7], &[(1, "g.exe"), (7, core)]);
        assert_eq!(newly_joined(&reused, core, &[7]), Some((7, vec![1, 7, 3])));
        assert_eq!(newly_joined(&reused, "G.EXE", &[]), Some((1, Vec::new())));
    }
}
