//! ffmpeg as the recording process runs it, for the video's encoder, its join
//! and the trial of the join's encoder: started in a job that ends it with the
//! recording process, its output to a log of its own, and waited for until it
//! exits, or, the trial, for a time.

use std::ffi::OsString;
use std::fs::File;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

use verbatim_process::KillOnClose;
use verbatim_process::guardian::job::{Access, ProcessHandle};

/// A running ffmpeg, ended with its job.
pub struct Ffmpeg {
    /// Its process.
    pub child: Child,
    _job: KillOnClose,
}

impl Ffmpeg {
    /// Starts ffmpeg with `args`, its standard error written to `log` and
    /// its standard input `stdin`, in a job of its own.
    ///
    /// # Errors
    ///
    /// Why the log, the job or the process could not be made.
    pub fn start(args: Vec<OsString>, log: &Path, stdin: Stdio) -> Result<Self, String> {
        let name = log.file_name().map_or_else(
            || log.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let log = File::create(log).map_err(|error| format!("{name}: {error}"))?;
        let job = KillOnClose::new().map_err(|error| format!("ffmpeg's job: {error}"))?;
        let mut child = Command::new("ffmpeg")
            .args(args)
            .stdin(stdin)
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(|error| format!("ffmpeg could not be started: {error}"))?;
        if let Err(error) = job.assign(&child) {
            let _ = child.kill();
            return Err(format!("ffmpeg could not be put in its job: {error}"));
        }
        Ok(Self { child, _job: job })
    }

    /// Waits for ffmpeg's exit, however long it takes: the recording
    /// process's finishing has no bound.
    ///
    /// # Errors
    ///
    /// Why the process could not be waited for.
    pub fn wait(&mut self) -> Result<ExitStatus, String> {
        self.child
            .wait()
            .map_err(|error| format!("ffmpeg's exit could not be waited for: {error}"))
    }

    /// Waits for ffmpeg's exit for up to `within`: none when it still runs then,
    /// and is ended.
    ///
    /// # Errors
    ///
    /// Why the process could not be waited for.
    pub fn ends_within(mut self, within: Duration) -> Result<Option<ExitStatus>, String> {
        let exited = ProcessHandle::open(self.child.id(), Access::Watch)
            .and_then(|process| process.wait_exit(within))
            .map_err(|error| format!("ffmpeg's exit could not be waited for: {error}"))?;
        exited.then(|| self.wait()).transpose()
    }
}
