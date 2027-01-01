//! The calls on the guardian's processes, live: [`GenerationApi`], and what the line of
//! each says of the job and the processes it is on.

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::Path;

use verbatim_recording::recorder::Recorder;
use verbatim_win32::process::QueryHandle;
use verbatim_win32::values::win32_error;
use verbatim_windows_calls::api::passed::GenerationApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::Debug::CheckRemoteDebuggerPresent;
use windows::Win32::System::JobObjects::{IsProcessInJob, TerminateJobObject};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, QueryFullProcessImageNameW, TerminateProcess,
};
use windows::core::{BOOL, PWSTR};

use super::process::created_of;
use super::{Access, GenerationJob, InJob, JobList, ProcessHandle, start_listed};
use crate::ExitRead;

/// The calls on the guardian's processes, each written by `recorder`, which a job or a
/// process that is had by them keeps for the calls on it.
pub(super) const fn calls<'a>(recorder: &'static Recorder) -> Recorded<Raw<'a>> {
    let raw = Raw {
        recorder,
        given: std::marker::PhantomData,
    };
    Recorded::new(raw, recorder)
}

/// The live calls, whose arguments are borrowed for `'a`.
pub(super) struct Raw<'a> {
    recorder: &'static Recorder,
    given: std::marker::PhantomData<&'a ()>,
}

/// What a process is launched with.
pub(super) struct Launch<'a> {
    /// The generation it is of; none for the recording process.
    pub(super) job: Option<&'a GenerationJob>,
    pub(super) exe: &'a Path,
    pub(super) arguments: &'a std::ffi::OsStr,
    pub(super) inherited: &'a [&'a OwnedHandle],
}

/// Its command line, as the process is given it, and its generation.
impl Told for Launch<'_> {
    fn told(&self) -> serde_json::Value {
        let line = crate::command_line(self.exe, self.arguments);
        serde_json::json!({
            "generation": self.job.map(|job| job.generation),
            "line": line.to_string_lossy(),
        })
    }
}

/// A process launched, and its id as its creation gave it.
pub(super) struct Launched {
    pub(super) process: ProcessHandle,
    pub(super) pid: u32,
}

impl Told for Launched {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid })
    }
}

impl Told for &GenerationJob {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "generation": self.generation })
    }
}

/// Its id, or none where Windows does not say.
impl Told for ProcessHandle {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "pid": self.pid().ok() })
    }
}

impl Told for &ProcessHandle {
    fn told(&self) -> serde_json::Value {
        (**self).told()
    }
}

impl Told for ExitRead {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Running => "running".into(),
            Self::Exited(code) => serde_json::json!({ "exited": code }),
            Self::Unread(error) => serde_json::json!({ "unread": error.told() }),
            Self::WaitFailed(error) => serde_json::json!({ "wait_failed": error.told() }),
        }
    }
}

/// What the guardian ends.
#[derive(Clone, Copy)]
pub(super) enum Ended<'a> {
    /// Every process of a generation.
    Generation(&'a GenerationJob),
    /// One process.
    Process(&'a ProcessHandle),
}

impl Told for Ended<'_> {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Generation(job) => job.told(),
            Self::Process(process) => process.told(),
        }
    }
}

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

impl<'a> GenerationApi for Raw<'a> {
    type Launch = Launch<'a>;
    type Launched = Launched;
    type Job = &'a GenerationJob;
    type Listed = JobList;
    type Access = Access;
    type Opened = ProcessHandle;
    type Process = &'a ProcessHandle;
    type InJob = InJob;
    type Exit = ExitRead;
    type Ended = Ended<'a>;

    fn launch(&mut self, launch: Launch<'a>) -> io::Result<Launched> {
        start_listed(&launch, self.recorder)
    }

    fn processes(&mut self, job: &'a GenerationJob) -> JobList {
        job.list()
    }

    fn open(&mut self, pid: u32, access: Access) -> io::Result<ProcessHandle> {
        // SAFETY: opens a process by id; the handle is owned below.
        let handle = unsafe { OpenProcess(access.rights(), false, pid) }.map_err(win32_error)?;
        // SAFETY: a valid handle just returned, owned by nothing else.
        let handle = QueryHandle::from(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        let recorder = self.recorder;
        Ok(ProcessHandle { handle, recorder })
    }

    fn holds(&mut self, job: &'a GenerationJob, process: &'a ProcessHandle) -> InJob {
        let mut result = BOOL(0);
        // SAFETY: a process and a job this process holds; `result` is a
        // local.
        match unsafe {
            IsProcessInJob(
                HANDLE(process.handle.as_raw_handle()),
                Some(HANDLE(job.job.as_raw_handle())),
                &raw mut result,
            )
        } {
            Ok(()) if result.as_bool() => InJob::Yes,
            Ok(()) => InJob::No,
            Err(error) => InJob::Unknown(win32_error(error)),
        }
    }

    fn debugged(&mut self, process: &'a ProcessHandle) -> io::Result<bool> {
        let mut present = BOOL(0);
        let process = HANDLE(process.handle.as_raw_handle());
        // SAFETY: the process the handle holds; `present` is a local.
        unsafe { CheckRemoteDebuggerPresent(process, &raw mut present) }.map_err(win32_error)?;
        Ok(present.as_bool())
    }

    fn created(&mut self, process: &'a ProcessHandle) -> io::Result<u64> {
        created_of(&process.handle)
    }

    fn image(&mut self, process: &'a ProcessHandle) -> io::Result<String> {
        let mut buffer = vec![0u16; 32_768];
        let mut length = u32::try_from(buffer.len()).map_err(io::Error::other)?;
        // SAFETY: `buffer` holds `length` UTF-16 units and outlives the
        // call, which writes at most that many and updates `length`.
        unsafe {
            QueryFullProcessImageNameW(
                HANDLE(process.handle.as_raw_handle()),
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut length,
            )
        }
        .map_err(win32_error)?;
        buffer.truncate(verbatim_win32::values::usize_from(length));
        Ok(String::from_utf16_lossy(&buffer))
    }

    fn exit(&mut self, process: &'a ProcessHandle) -> ExitRead {
        ExitRead::of(&process.handle)
    }

    fn end(&mut self, ended: Ended<'a>, code: u32) -> io::Result<()> {
        match ended {
            Ended::Generation(job) => {
                // SAFETY: the job the value holds.
                unsafe { TerminateJobObject(HANDLE(job.job.as_raw_handle()), code) }
            }
            Ended::Process(process) => {
                // SAFETY: the process the value holds; a handle without the
                // right to end it fails the call.
                unsafe { TerminateProcess(HANDLE(process.handle.as_raw_handle()), code) }
            }
        }
        .map_err(win32_error)
    }
}
