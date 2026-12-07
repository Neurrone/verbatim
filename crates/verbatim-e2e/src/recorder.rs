//! The world recorder of a recording run, behind the few calls a run makes:
//! it starts, takes the run's markers, and ends (`docs/design/rewrite/scenarios.md`,
//! "The recording's markers").

use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt as _;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_capture::clock::ClockFault;
use verbatim_world::format::WorldTime;

/// How long it may take to start, and to end, which it bounds itself at 60 s.
const LIMIT: Duration = Duration::from_secs(70);

/// The recording's clock, as the recorder prints it once it records.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct Clock(verbatim_capture::clock::Clock);

#[derive(Deserialize)]
struct Ready {
    ready: Clock,
}

impl Clock {
    /// The time in the world at `count` of the performance counter. NVDA's
    /// lines read before the recording began are at its start, and none can
    /// be past what a world holds, which would be after 584,000 years.
    pub(crate) fn at(self, count: i64) -> WorldTime {
        match self.0.at(count) {
            Ok(t) => t,
            Err(ClockFault::TooLate) => WorldTime(u64::MAX),
            // Before the recording's start, the only other fault `at` answers.
            Err(_) => WorldTime(0),
        }
    }
}

/// What a recorder takes lines from, until the recorder ends. Two threads
/// tell it things, so the lock keeps each line whole.
#[derive(Clone)]
pub(crate) struct Input(Arc<Mutex<Option<ChildStdin>>>);

impl Input {
    /// Tells the recorder `line`.
    pub(crate) fn tell(&self, line: &impl Serialize) -> io::Result<()> {
        let mut text = serde_json::to_string(line)?;
        text.push('\n');
        let mut input = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let input = input.as_mut();
        input
            .ok_or_else(|| io::Error::other("the recording has ended"))?
            .write_all(text.as_bytes())
    }
}

/// A recorder that is running, ended when this is dropped.
pub(crate) struct Recorder {
    process: Child,
    /// Its output, which its end closes.
    output: mpsc::Receiver<String>,
    pub(crate) input: Input,
}

impl Recorder {
    /// Starts `command`, and waits until it records. Answers the clock its
    /// times are on.
    pub(crate) fn start(command: &mut Command) -> io::Result<(Self, Clock)> {
        let mut process = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(crate::CREATE_NO_WINDOW)
            .spawn()
            .map_err(|error| io::Error::other(format!("the recorder did not start: {error}")))?;
        let input = Input(Arc::new(Mutex::new(process.stdin.take())));
        let stdout = process.stdout.take();
        let (said, output) = mpsc::channel();
        thread::spawn(move || {
            let lines = stdout
                .into_iter()
                .flat_map(|out| BufReader::new(out).lines());
            for line in lines.map_while(Result::ok) {
                if said.send(line).is_err() {
                    return;
                }
            }
        });
        let recorder = Self {
            process,
            output,
            input,
        };
        let line = recorder
            .output
            .recv_timeout(LIMIT)
            .map_err(|_| io::Error::other("the recorder does not record"))?;
        let ready: Ready = serde_json::from_str(&line)
            .map_err(|error| io::Error::other(format!("the recorder said {line:?}: {error}")))?;
        Ok((recorder, ready.ready))
    }

    /// Ends the recording, and fails when it may not be kept.
    pub(crate) fn finish(&mut self) -> io::Result<()> {
        drop(
            self.input
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        while match self.output.recv_timeout(LIMIT) {
            Ok(_) => true,
            Err(mpsc::RecvTimeoutError::Disconnected) => false,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.process.kill()?;
                false
            }
        } {}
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
    fn drop(&mut self) {
        // A run that finished it has its answer already.
        let _ = self.finish();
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
