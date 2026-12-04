//! The world recorder of a recording run, behind the few calls a run makes:
//! it starts, takes the run's markers, and ends (`docs/design/rewrite/scenarios.md`,
//! "The recording's markers").

use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use verbatim_world::format::WorldTime;

/// The recording's clock, as the recorder prints it once it records.
#[derive(Clone, Copy, Debug, Deserialize)]
pub(crate) struct Clock {
    origin: i64,
    frequency: i64,
}

#[derive(Deserialize)]
struct Ready {
    ready: Clock,
}

impl Clock {
    /// The time in the world at `count` of the performance counter.
    pub(crate) fn at(self, count: i64) -> WorldTime {
        let since = i128::from(count - self.origin) * 1_000_000 / i128::from(self.frequency);
        // Before the recording is its start.
        WorldTime(u64::try_from(since).unwrap_or(0))
    }
}

/// What a recorder takes lines from. Its recording ends when the last copy
/// is dropped.
#[derive(Clone)]
pub(crate) struct Input(Arc<ChildStdin>);

impl Input {
    /// Tells the recorder `line`, in one write, which two threads' lines
    /// cannot mix.
    pub(crate) fn tell(&self, line: &impl Serialize) -> io::Result<()> {
        let mut text = serde_json::to_string(line)?;
        text.push('\n');
        (&*self.0).write_all(text.as_bytes())
    }
}

/// A recorder that is running.
pub(crate) struct Recorder {
    process: Child,
    /// `None` once it ends.
    input: Option<Input>,
    /// The clock its times are on.
    pub(crate) clock: Clock,
}

impl Recorder {
    /// Starts `program` recording to `output`, as of `commit`, and waits
    /// until it does.
    pub(crate) fn start(program: &Path, output: &Path, commit: &str) -> io::Result<Self> {
        let mut process = Command::new(program)
            .args(["record", "--commit", commit, "--output"])
            .arg(output)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(crate::CREATE_NO_WINDOW)
            .spawn()
            .map_err(|error| io::Error::other(format!("{}: {error}", program.display())))?;
        let input = process.stdin.take().map(|stdin| Input(Arc::new(stdin)));
        let stdout = process
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("the recorder has no output"))?;
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line)?;
        let ready: Ready = serde_json::from_str(&line)
            .map_err(|error| io::Error::other(format!("the recorder said {line:?}: {error}")))?;
        Ok(Self {
            process,
            input,
            clock: ready.ready,
        })
    }

    /// Tells it `line`.
    pub(crate) fn tell(&self, line: &impl Serialize) -> io::Result<()> {
        self.input()?.tell(line)
    }

    /// Its input, for a thread that tells it something as it happens.
    pub(crate) fn input(&self) -> io::Result<Input> {
        let input = self.input.clone();
        input.ok_or_else(|| io::Error::other("the recorder has no input"))
    }

    /// Ends the recording, and fails when it may not be kept.
    pub(crate) fn finish(mut self) -> io::Result<()> {
        self.input = None;
        let status = self.process.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "the recorder refused its recording ({status}), as it says above"
            )))
        }
    }
}

impl Drop for Recorder {
    /// A run that failed leaves no recorder behind.
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_in_the_world_is_the_microseconds_since_its_origin() {
        let line = r#"{"ready":{"origin":1000,"frequency":10000000}}"#;
        let ready: Ready = serde_json::from_str(line).expect("the recorder's line");
        assert_eq!(ready.ready.at(21_000), WorldTime(2_000));
        assert_eq!(ready.ready.at(900), WorldTime(0));
    }
}
