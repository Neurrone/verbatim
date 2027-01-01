//! What the unit tests share of this crate and of `verbatim-process-record`, whose
//! tests crash and snapshot a process that this one starts: one that only runs.

// Only a test's build has it.
#![allow(clippy::expect_used)]

use std::ffi::OsStr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use crate::job::{GenerationJob, ProcessHandle};

/// A program that only runs, for longer than any test, and its arguments.
///
/// # Panics
///
/// Windows names no folder of its own.
#[must_use]
pub fn only_runs() -> (PathBuf, &'static OsStr) {
    let system = std::env::var_os("SystemRoot").expect("SystemRoot");
    let exe = Path::new(&system).join("System32").join("PING.EXE");
    (exe, "-n 120 127.0.0.1".as_ref())
}

/// A process that only runs, started as the guardian starts Core, until its job
/// is dropped.
pub struct Target {
    /// Its job.
    pub job: GenerationJob,
    /// Its process, with every right its creation gave.
    pub process: ProcessHandle,
    /// Its id.
    pub pid: NonZeroU32,
}

impl Target {
    /// A new one.
    ///
    /// # Panics
    ///
    /// It could not be started.
    #[must_use]
    pub fn start() -> Self {
        let job = GenerationJob::create().expect("a job");
        let (exe, arguments) = only_runs();
        let (process, pid) = job.start(&exe, arguments, &[]).expect("started");
        Self {
            job,
            process,
            pid: NonZeroU32::new(pid).expect("a process id"),
        }
    }
}
