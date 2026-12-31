//! What this crate's unit tests share: a process that only runs, and a frame of
//! plain bytes.

use std::ffi::OsStr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use crate::crash::Snapshot;
use crate::guardian::job::{GenerationJob, ProcessHandle};
use crate::transport::put_frame;
use verbatim_recording::recorder::unrecorded;

/// A program that only runs, for longer than any test, and its arguments.
pub(crate) fn only_runs() -> (PathBuf, &'static OsStr) {
    let system = std::env::var_os("SystemRoot").expect("SystemRoot");
    let exe = Path::new(&system).join("System32").join("PING.EXE");
    (exe, "-n 120 127.0.0.1".as_ref())
}

/// A process that only runs, started as the guardian starts Core, until its job
/// is dropped.
pub(crate) struct Target {
    pub(crate) job: GenerationJob,
    pub(crate) process: ProcessHandle,
    pub(crate) pid: NonZeroU32,
}

impl Target {
    pub(crate) fn start() -> Self {
        let job = GenerationJob::create().expect("a job");
        let (exe, arguments) = only_runs();
        let (process, pid) = job.start(&exe, arguments, &[]).expect("started");
        Self {
            job,
            process,
            pid: NonZeroU32::new(pid).expect("a process id"),
        }
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot::capture(&self.process, self.pid.get(), unrecorded()).expect("the snapshot")
    }
}

/// The frame of `body`.
pub(crate) fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    put_frame(&mut frame, |buffer| {
        buffer.extend_from_slice(body);
        Ok(())
    })
    .expect("framed");
    frame
}
