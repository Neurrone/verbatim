//! The generation job, and the start of a Core inside it and of the recording process
//! outside (ADR 0010, "The guardian"); the process handles that the guardian and a
//! launch hold are [`ProcessHandle`]s.
//!
//! Every exit is learnt from a process handle, never from a job's
//! messages, whose delivery Windows does not guarantee; the job is read
//! only for the list of its processes.

mod calls;
mod process;

use std::io;
use std::num::NonZeroU32;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use verbatim_recording::recorder::Recorder;
use verbatim_win32::process::QueryHandle;
use verbatim_windows_calls::api::Told;
use verbatim_windows_calls::api::passed::GenerationApi as _;

use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_MORE_DATA, HANDLE};
use windows::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::JobObjects::{
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList, QueryInformationJobObject,
};
use windows::Win32::System::Threading::{GetCurrentProcess, PROCESS_CREATION_FLAGS};

use super::raw;
use crate::launch::{JobEnd, create_job, spawn_listed};
use crate::overlapped::win32_error;

pub(crate) use process::own_to_wait_on;
pub use process::{
    Access, Child, ProcessHandle, children, handle_value, system_time, take_inherited,
};

use calls::{Ended, Launch, Launched, calls};

/// Whether a process is in a job.
#[derive(Debug)]
pub enum InJob {
    /// It is.
    Yes,
    /// It is not: its pid now names another process.
    No,
    /// Windows could not say.
    Unknown(io::Error),
}

/// Whether it is, or why Windows could not say.
impl Told for InJob {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Yes => serde_json::json!({ "Ok": true }),
            Self::No => serde_json::json!({ "Ok": false }),
            Self::Unknown(error) => serde_json::json!({ "Err": error.told() }),
        }
    }
}

/// What reading a job's processes gave.
#[derive(Debug)]
pub enum JobList {
    /// The ids of the processes in it now.
    Read(Vec<u32>),
    /// The list could not be read.
    Failed(io::Error),
}

/// The processes' ids, or why they could not be read.
impl Told for JobList {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Read(pids) => serde_json::json!({ "Ok": pids }),
            Self::Failed(error) => serde_json::json!({ "Err": error.told() }),
        }
    }
}

/// A generation's job: kill-on-close, so the guardian's death ends every
/// process of its generation (ADR 0010, "The guardian").
#[derive(Debug)]
pub struct GenerationJob {
    job: OwnedHandle,
    /// The guardian's count of the Cores it started, with this one's.
    generation: NonZeroU32,
    /// What writes each call on it, and on a process launched or opened by it.
    recorder: &'static Recorder,
}

impl GenerationJob {
    /// A new job that kills on close, of the Core `generation`, each call on it
    /// written by `recorder`.
    ///
    /// # Errors
    ///
    /// The job's creation's error.
    pub fn recorded(generation: NonZeroU32, recorder: &'static Recorder) -> io::Result<Self> {
        Ok(Self {
            job: create_job(JobEnd::Generation)?,
            generation,
            recorder,
        })
    }

    /// A test's job, with no line written of it.
    #[cfg(test)]
    pub(crate) fn create() -> io::Result<Self> {
        Self::recorded(NonZeroU32::MIN, verbatim_recording::recorder::unrecorded())
    }

    /// The ids of its processes now.
    #[must_use]
    pub fn processes(&self) -> JobList {
        calls(self.recorder).processes(self)
    }

    /// Opens process `pid`, one listed, to be watched.
    ///
    /// # Errors
    ///
    /// As [`ProcessHandle::open_recorded`].
    pub fn open(&self, pid: u32) -> io::Result<ProcessHandle> {
        ProcessHandle::open_recorded(pid, Access::Watch, self.recorder)
    }

    /// [`Self::processes`], as the live call it is.
    fn list(&self) -> JobList {
        // The list's header is two `u32`s, one `usize` on the 64-bit targets
        // Verbatim builds for, then one `usize` per id.
        let mut room = 64usize;
        loop {
            let mut buffer = vec![0usize; room.saturating_add(2)];
            let size = size_of_val(buffer.as_slice());
            let Ok(size) = u32::try_from(size) else {
                return JobList::Failed(io::Error::other("a job's list past 4 GB"));
            };
            // SAFETY: the job this value holds; `buffer` is `size` bytes,
            // aligned for the list's `usize` fields, and outlives the call.
            let read = unsafe {
                QueryInformationJobObject(
                    Some(HANDLE(self.job.as_raw_handle())),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    size,
                    None,
                )
            };
            match read {
                Ok(()) => {}
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => {
                    room = room.saturating_mul(2);
                    continue;
                }
                Err(error) => return JobList::Failed(win32_error(error)),
            }
            // SAFETY: the call filled the buffer's start with the list's
            // header, which this aligned buffer holds whole.
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            let listed = crate::usize_from(list.NumberOfProcessIdsInList);
            if needs_more_room(
                room,
                listed,
                crate::usize_from(list.NumberOfAssignedProcesses),
            ) {
                room = room.saturating_mul(2);
                continue;
            }
            let ids = buffer
                .iter()
                .skip(IDS_AT)
                .take(listed)
                .filter_map(|&id| u32::try_from(id).ok())
                .collect();
            return JobList::Read(ids);
        }
    }

    /// Whether `process` is in this job.
    #[must_use]
    pub fn holds(&self, process: &ProcessHandle) -> InJob {
        calls(self.recorder).holds(self, process)
    }

    /// Ends every process in it with `code`, without waiting.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        calls(self.recorder).end(Ended::Generation(self), code)
    }

    /// Starts `exe` with `arguments` inside this job, inheriting exactly
    /// `inherited` and this process's standard handles, which it is given
    /// as its own, so its log goes where the guardian's does with no pipe
    /// between them (ADR 0010, "The guardian").
    ///
    /// # Errors
    ///
    /// The error of a standard handle that could not be copied, or of the
    /// process's creation.
    pub fn start(
        &self,
        exe: &Path,
        arguments: &std::ffi::OsStr,
        inherited: &[&OwnedHandle],
    ) -> io::Result<(ProcessHandle, u32)> {
        launch(Some(self), (exe, arguments, inherited), self.recorder)
    }
}

/// Starts `exe` with `arguments` in no job of its own, only those this
/// process is in, inheriting exactly `inherited` and this process's
/// standard handles, as [`GenerationJob::start`] does: the recording
/// process, which must outlive the guardian. The launch and the process's end are
/// written by `recorder`.
///
/// # Errors
///
/// As [`GenerationJob::start`].
pub(crate) fn launch_outside_jobs(
    exe: &Path,
    arguments: &std::ffi::OsStr,
    inherited: &[&OwnedHandle],
    recorder: &'static Recorder,
) -> io::Result<(ProcessHandle, u32)> {
    launch(None, (exe, arguments, inherited), recorder)
}

/// Starts a test's process as the recording process is started, with no line written
/// of it or of its end.
///
/// # Errors
///
/// As [`GenerationJob::start`].
#[cfg(any(test, feature = "test-support"))]
pub fn start_outside_jobs(
    exe: &Path,
    arguments: &std::ffi::OsStr,
    inherited: &[&OwnedHandle],
) -> io::Result<(ProcessHandle, u32)> {
    launch_outside_jobs(
        exe,
        arguments,
        inherited,
        verbatim_recording::recorder::unrecorded(),
    )
}

/// [`GenerationJob::start`] in `job`, or in none of its own: a line of `recorder`.
fn launch(
    job: Option<&GenerationJob>,
    (exe, arguments, inherited): (&Path, &std::ffi::OsStr, &[&OwnedHandle]),
    recorder: &'static Recorder,
) -> io::Result<(ProcessHandle, u32)> {
    let launched = calls(recorder).launch(Launch {
        job,
        exe,
        arguments,
        inherited,
    });
    launched.map(|Launched { process, pid }| (process, pid))
}

/// The live launch, whose process keeps `recorder`.
fn start_listed(launch: &Launch<'_>, recorder: &'static Recorder) -> io::Result<Launched> {
    let Launch {
        job,
        exe,
        arguments,
        inherited,
    } = *launch;
    let standard = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(copy_standard);
    let mut listed: Vec<HANDLE> = inherited.iter().map(|handle| raw(handle)).collect();
    let mut given = [HANDLE::default(); 3];
    for (slot, copy) in given.iter_mut().zip(&standard) {
        if let Some(copy) = copy {
            let handle = raw(copy);
            if !listed.contains(&handle) {
                listed.push(handle);
            }
            *slot = handle;
        }
    }
    let command = crate::command_line(exe, arguments);
    let spawned = spawn_listed(
        &command,
        job.map(|job| &job.job),
        &listed,
        Some(given),
        PROCESS_CREATION_FLAGS(0),
    )?;
    // SAFETY: the process handle the creation returned, owned by
    // nothing else.
    let process = unsafe { OwnedHandle::from_raw_handle(spawned.process.0) };
    drop(standard);
    let handle = QueryHandle::from(process);
    Ok(Launched {
        process: ProcessHandle { handle, recorder },
        pid: spawned.pid,
    })
}

/// Whether a job's list read with room for `room` ids, which listed
/// `listed` of the `assigned` processes the job counts, is read again with
/// more room: only when the list filled its room. A job counts a process
/// whose exit is under way until that exit completes, but no longer lists
/// it, so the count can exceed what any room lists; growing on the count
/// alone then never ended until the room passed 4 GB (a panic in Core's
/// keyboard hook, 2026-12-20). Such a process runs no more code, and the
/// generation wait does not wait on it.
const fn needs_more_room(room: usize, listed: usize, assigned: usize) -> bool {
    assigned > listed && listed >= room
}

/// Where a job's list of ids starts, counted in `usize`s.
const IDS_AT: usize =
    std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();

/// A copy of this process's standard handle `which`, not inheritable, or
/// `None` when it has none.
fn copy_standard(which: STD_HANDLE) -> Option<OwnedHandle> {
    // SAFETY: reads this process's standard handle.
    let handle = unsafe { GetStdHandle(which) }.ok()?;
    if handle.is_invalid() {
        return None;
    }
    let mut copy = HANDLE::default();
    // SAFETY: this process's pseudo-handle; no precondition.
    let own = unsafe { GetCurrentProcess() };
    // SAFETY: duplicates a handle of this process for this process; the
    // copy is owned below.
    let copied = unsafe {
        DuplicateHandle(
            own,
            handle,
            own,
            &raw mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    };
    copied.ok()?;
    // SAFETY: the copy just made, owned by nothing else.
    Some(unsafe { OwnedHandle::from_raw_handle(copy.0) })
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Threading::WaitForSingleObject;

    use super::*;
    use crate::ExitRead;

    /// A list that filled its room is read again with more; one that did
    /// not is whole, though the job counts more than it lists.
    #[test]
    fn a_job_list_grows_only_when_it_filled_its_room() {
        assert!(needs_more_room(64, 64, 70));
        assert!(!needs_more_room(64, 3, 4));
        assert!(!needs_more_room(64, 64, 64));
    }

    /// A process started in a generation job is in it, by
    /// `IsProcessInJob` and by the job's list, and the job's end ends it.
    #[test]
    fn a_started_process_is_in_its_generation_job() {
        let job = GenerationJob::create().expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let (process, pid) = job
            .start(&exe, "-n 30 127.0.0.1".as_ref(), &[])
            .expect("started");
        assert!(matches!(job.holds(&process), InJob::Yes));
        let JobList::Read(pids) = job.processes() else {
            panic!("the list could not be read");
        };
        assert!(pids.contains(&pid), "{pids:?} lacks {pid}");
        job.terminate(77).expect("ended");
        // SAFETY: the process handle this test holds, waited on for its
        // exit.
        unsafe { WaitForSingleObject(raw(process.handle().owned()), 5000) };
        assert!(matches!(process.exit(), ExitRead::Exited(77)));
        let other = GenerationJob::create().expect("a second job");
        assert!(matches!(other.holds(&process), InJob::No));
    }

    /// Each call on a generation, and on a process launched outside one, is a line that
    /// names what it was made on, with what it came to.
    #[test]
    fn the_calls_on_a_generation_are_lines() {
        let log = verbatim_recording::ids::LogId::Guardian;
        let memory = verbatim_recording::memory::Memory::start(log).expect("a log");
        let generation = NonZeroU32::new(3).expect("not 0");
        let job = GenerationJob::recorded(generation, memory.recorder).expect("a job");
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let exe = Path::new(&system).join("System32").join("PING.EXE");
        let arguments = "-n 30 127.0.0.1".as_ref();
        let (process, pid) = job.start(&exe, arguments, &[]).expect("started");
        assert!(matches!(job.processes(), JobList::Read(_)));
        let opened = job.open(pid).expect("opened");
        assert!(matches!(job.holds(&opened), InJob::Yes));
        assert!(!process.debugged().expect("read"));
        assert!(opened.created().is_ok() && opened.image().is_ok());
        assert!(matches!(opened.exit(), ExitRead::Running));
        job.terminate(77).expect("ended");
        let outside = launch_outside_jobs(&exe, arguments, &[], memory.recorder);
        let (outside, outside_pid) = outside.expect("started");
        outside.terminate(78).expect("ended");
        assert!(ProcessHandle::open_recorded(0, Access::Watch, memory.recorder).is_err());

        let lines = memory.written().expect("its lines");
        let of = |kind: &str| -> Vec<String> {
            let lines = lines.iter().filter(|(of, _)| *of == kind);
            lines.map(|(_, line)| line.clone()).collect()
        };
        let made = [
            ("launch", "\"generation\":3".to_owned()),
            ("processes", "\"generation\":3".to_owned()),
            ("open", format!("{pid},\"watch\"")),
            ("holds", format!("\"pid\":{pid}")),
            ("debugged", format!("\"pid\":{pid}")),
            ("created", format!("\"pid\":{pid}")),
            ("image", format!("\"pid\":{pid}")),
            ("exit", format!("\"pid\":{pid}")),
            ("end", "\"generation\":3},77".to_owned()),
            ("launch", "\"generation\":null".to_owned()),
            ("end", format!("\"pid\":{outside_pid}}},78")),
            ("open", "0,\"watch\"".to_owned()),
        ];
        let typed = of("typed");
        assert_eq!(typed.len(), made.len(), "{typed:#?}");
        for (line, (call, on)) in typed.iter().zip(made) {
            let call = format!("[\"outside generation {call}\",");
            assert!(
                line.contains(&call) && line.contains(&on),
                "{line} is not {call} {on}"
            );
        }
        assert_eq!(of("returned").len(), typed.len());
    }
}
