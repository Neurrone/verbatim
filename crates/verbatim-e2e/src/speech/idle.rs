//! The collector's wait for Verbatim to be idle.

use std::time::{Duration, Instant};

use verbatim_control::protocol::Request;

use super::{Absorbed, IDLE_ANSWER_MARGIN, SpeechCollector};

impl SpeechCollector {
    /// Asks Verbatim, on this connection, to answer once it has handled
    /// the input numbered `after_input` and everything before it, and is
    /// idle, and reads every frame until the answer: every utterance
    /// queued before it is then read. `bound` bounds the wait for idleness.
    pub(super) fn await_idle(&mut self, after_input: Option<u64>, bound: Duration) {
        let id = match self.sink.send(Request::AwaitIdle {
            after_input,
            timeout_us: u64::try_from(bound.as_micros()).unwrap_or(u64::MAX),
        }) {
            Ok(id) => id,
            Err(error) => self.fail(&format!(
                "could not ask Verbatim whether it is idle: {error}"
            )),
        };
        let deadline = Instant::now() + bound + IDLE_ANSWER_MARGIN;
        loop {
            match self.read_by(deadline) {
                Ok(Some(Absorbed::Reply { to, error })) if to == id => {
                    if let Some(error) = error {
                        self.fail(&format!("Verbatim did not become idle: {error}"));
                    }
                    break;
                }
                Ok(_) => {}
                Err(error) => self.fail(&format!("the speech connection failed: {error}")),
            }
            if Instant::now() >= deadline {
                self.fail("Verbatim did not answer whether it is idle");
            }
        }
    }
}
