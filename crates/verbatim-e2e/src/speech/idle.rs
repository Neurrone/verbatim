//! The collector's wait for Verbatim to be idle.

use std::time::{Duration, Instant};

use verbatim_control::protocol::Request;

use super::{Absorbed, IDLE_ANSWER_MARGIN, IdleAnswer, SpeechCollector};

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
        self.await_idle_answer(id, Instant::now() + bound + IDLE_ANSWER_MARGIN);
    }

    /// Reads every frame until the answer to `AwaitIdle` numbered `id`, for
    /// [`Self::await_idle`], up to `deadline`.
    pub(super) fn await_idle_answer(&mut self, id: u64, deadline: Instant) {
        loop {
            match self.read_by(deadline) {
                Ok(Some(Absorbed::Reply { to, answer })) if to == id => match answer {
                    IdleAnswer::Idle => break,
                    IdleAnswer::NotIdle(outstanding) => self.fail_waited_out(&format!(
                        "Verbatim did not become idle: not idle: {outstanding:?}"
                    )),
                    IdleAnswer::Refused(error) => {
                        self.fail(&format!("Verbatim did not become idle: {error}"))
                    }
                },
                Ok(_) => {}
                Err(error) => self.fail(&format!("the speech connection failed: {error}")),
            }
            if Instant::now() >= deadline {
                self.fail_waited_out("Verbatim did not answer whether it is idle");
            }
        }
    }
}
