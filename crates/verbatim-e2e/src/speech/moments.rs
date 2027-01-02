//! Speech expected to start, to pause or to resume.

use std::time::Instant;

use super::{FailureKind, Heard, SpeechCollector};

impl SpeechCollector {
    /// Waits until the audio of `heard` has started to play.
    ///
    /// # Panics
    ///
    /// Panics if it ends without having played, or if it does not start
    /// within the reader's bound ([`Self::bound`]).
    pub(crate) fn await_started(&mut self, heard: &Heard) {
        let deadline = Instant::now() + self.step_timeout;
        let Heard { text, utterance } = heard;
        while !self.started.contains(utterance) {
            if let Some(ending) = self.endings.get(utterance) {
                self.fail_at(
                    &format!("{text:?} ended {ending:?} without playing"),
                    *utterance,
                );
            }
            if Instant::now() >= deadline {
                self.fail_traced(
                    &format!(
                        "{text:?} did not start playing within {:?}",
                        self.step_timeout
                    ),
                    self.traces.get(utterance).copied(),
                    FailureKind::WaitedOut,
                );
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }

    /// Fails with `message` because `heard` had not ended when the wait for
    /// its end ran out ([`FailureKind::WaitedOut`]),
    /// traced by it.
    pub(crate) fn fail_unended(&self, heard: &Heard, message: &str) -> ! {
        let trace = self.traces.get(&heard.utterance).copied();
        self.fail_traced(message, trace, FailureKind::WaitedOut)
    }

    /// Asserts that speech was paused next, waiting up to the reader's bound ([`Self::bound`])
    /// for Verbatim to report it: the evidence that Shift's pause has been
    /// applied.
    ///
    /// # Panics
    ///
    /// Panics if speech was resumed instead, or no pause is reported in
    /// time.
    pub fn expect_paused(&mut self) {
        self.expect_pause(true);
    }

    /// Asserts that speech was resumed next, waiting up to
    /// the reader's bound ([`Self::bound`]) for Verbatim to report it.
    ///
    /// # Panics
    ///
    /// Panics if speech was paused instead, or no resume is reported in
    /// time.
    pub fn expect_resumed(&mut self) {
        self.expect_pause(false);
    }

    fn expect_pause(&mut self, paused: bool) {
        let what = |paused: bool| if paused { "paused" } else { "resumed" };
        let deadline = Instant::now() + self.step_timeout;
        loop {
            if let Some(got) = self.pauses.pop_front() {
                if got != paused {
                    self.fail(&format!(
                        "speech was expected to be {}, but was {}",
                        what(paused),
                        what(got)
                    ));
                }
                return;
            }
            if Instant::now() >= deadline {
                self.fail_waited_out(&format!(
                    "speech was not {} within {:?}",
                    what(paused),
                    self.step_timeout
                ));
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }
}
