//! ffmpeg as the recording process runs it, for the video's encoder and its
//! join: started in a job that ends it with the recording process, its
//! output to a log of its own, and waited for within a bound.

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

/// How a wait for ffmpeg ended.
pub enum Waited {
    /// It exited.
    Exited(ExitStatus),
    /// It ran past the bound, and was ended.
    Ended,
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

    /// Waits up to `limit` for ffmpeg's exit, and past it ends ffmpeg and
    /// waits up to `killed` for that.
    ///
    /// # Errors
    ///
    /// Why the process could not be waited for; it is ended.
    pub fn wait(&mut self, limit: Duration, killed: Duration) -> Result<Waited, String> {
        let process = ProcessHandle::open(self.child.id(), Access::WatchAndEnd);
        let exited = process
            .as_ref()
            .map_err(ToString::to_string)
            .and_then(|process| process.wait_exit(limit).map_err(|error| error.to_string()));
        match exited {
            Ok(true) => self
                .child
                .wait()
                .map(Waited::Exited)
                .map_err(|error| error.to_string()),
            Ok(false) => {
                self.end(process.ok().as_ref(), killed);
                Ok(Waited::Ended)
            }
            Err(why) => {
                self.end(process.ok().as_ref(), killed);
                Err(format!("ffmpeg's exit could not be waited for: {why}"))
            }
        }
    }

    /// Ends ffmpeg and waits up to `killed` for its exit.
    fn end(&mut self, process: Option<&ProcessHandle>, killed: Duration) {
        let _ = self.child.kill();
        if let Some(process) = process {
            let _ = process.wait_exit(killed);
        }
        let _ = self.child.try_wait();
    }
}
