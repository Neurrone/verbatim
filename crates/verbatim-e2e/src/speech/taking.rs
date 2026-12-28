//! Speech taken without expecting its words, for the caller to hold to a
//! scenario's snapshot: the next utterance, all until Verbatim is idle, or all
//! to the connection's end.

use std::io;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use verbatim_model::UtteranceEnding;

use super::{Heard, SpeechCollector};

impl SpeechCollector {
    /// The next utterance queued, whatever its text, waited for up to
    /// `timeout`. It counts as taken, and the caller judges it.
    ///
    /// # Panics
    ///
    /// Panics if nothing is queued within `timeout`.
    pub fn take_next(&mut self, timeout: Duration) -> Heard {
        let Some(got) = self.next_utterance(Instant::now() + timeout) else {
            self.fail_waited_out(&format!("nothing was queued for {timeout:?}"));
        };
        Heard {
            text: got.text,
            utterance: got.utterance,
        }
    }

    /// How `heard` ended, waiting up to `timeout` for it to end; `None`
    /// when it had not.
    pub fn ending_of(&mut self, heard: &Heard, timeout: Duration) -> Option<UtteranceEnding> {
        self.ending_by(heard.utterance, Instant::now() + timeout)
    }

    /// The indication of the sound `heard` is, where it is one played at once:
    /// none for an utterance, one that begins with a sound included.
    pub(crate) fn sound_of<'a>(&self, heard: &'a Heard) -> Option<&'a str> {
        (heard.utterance.0 > self.next_sound)
            .then(|| heard.text.strip_prefix("sound: "))
            .flatten()
    }

    /// Asserts that nothing more was said: Verbatim is asked, on this
    /// connection, to answer once it has handled the input numbered
    /// `after_input` (the last key or character the scenario injected, if
    /// any) and everything before it, and is idle; every utterance queued
    /// before the answer arrives first, and every one, with any that has
    /// reached the harness since, must already have been taken.
    ///
    /// # Panics
    ///
    /// Panics, naming the unexpected utterances, if anything was queued
    /// that was not taken, if Verbatim does not become idle, or if the
    /// connection fails.
    pub fn expect_nothing_more(&mut self, after_input: Option<u64>) {
        self.await_idle(after_input, self.step_timeout);
        self.collect_arrived();
        if let Some(first) = self.collected.first() {
            let late: Vec<&str> = self
                .collected
                .iter()
                .map(|heard| heard.text.as_str())
                .collect();
            self.fail_at(
                &format!("said after the last step: {late:?}"),
                first.utterance,
            );
        }
    }

    /// Every utterance not yet taken or collected that was queued before
    /// Verbatim reports it has handled the input numbered `after_input` and
    /// everything before it, and is idle, in order. Each counts as taken,
    /// and the caller judges it.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle.
    pub fn take_until_idle(&mut self, after_input: Option<u64>) -> Vec<Heard> {
        self.await_idle(after_input, self.step_timeout);
        let taken: Vec<Heard> = self
            .pending
            .drain(..)
            .map(|utterance| Heard {
                text: utterance.text,
                utterance: utterance.utterance,
            })
            .collect();
        taken
    }

    /// What was said before the last input and is not yet taken
    /// ([`Self::collect_arrived`]).
    pub(crate) fn take_collected(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.collected)
    }

    /// Absorbs every frame that has already reached the harness, without
    /// waiting for any and without failing on a connection that has gone,
    /// since the run may have failed for that: once a run whose quit of
    /// Verbatim failed has ended, when the connection's end may never come.
    pub fn take_remaining(&mut self) {
        while let Ok(Ok(arrived)) = self.frames.try_recv() {
            self.absorb(arrived);
        }
    }

    /// Absorbs every frame Verbatim sent, waiting for the speech
    /// connection's end, for at most the step timeout: called once Verbatim
    /// has quit cleanly. When Verbatim's pipe closes, the agent shuts the
    /// connection down, and the reader thread passes that end on after
    /// every frame it read, so the end, or the reader's channel closing
    /// after it, is the evidence that every frame has been absorbed. The
    /// latency rows then cover every utterance that started to play, the
    /// last one included, which a run that failed has not waited for. The
    /// reader records each frame on the timeline and then passes it on, so the timeline can
    /// hold a frame the collector has not yet absorbed; the end covers
    /// both.
    ///
    /// # Errors
    ///
    /// Returns the problem, for the run's report, when the connection has
    /// not ended within the step timeout.
    pub fn take_until_the_end(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + self.step_timeout;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(wait) {
                Ok(Ok(arrived)) => {
                    self.absorb(arrived);
                }
                Ok(Err(io::Error { .. })) | Err(RecvTimeoutError::Disconnected) => {
                    self.ended = true;
                    return Ok(());
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "the speech connection did not end within {:?} after Verbatim quit, so its last frames may be missing from the latency report",
                        self.step_timeout
                    ));
                }
            }
        }
    }

    /// Once the reader has exited at a scenario file's step, which holds
    /// all it heard to its snapshot: every utterance collected or not yet
    /// taken, up to the speech connection's end, waiting at most the step
    /// timeout, each counted as taken.
    ///
    /// # Errors
    ///
    /// Returns the problem when the connection does not end in time.
    pub(crate) fn take_to_the_end(&mut self) -> Result<Vec<Heard>, String> {
        let deadline = Instant::now() + self.step_timeout;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(wait) {
                Ok(Ok(arrived)) => {
                    let _ = self.take(Ok(arrived));
                }
                // The connection's end, as the agent shuts it once the
                // reader's pipe closes.
                Ok(Err(end)) if end.kind() == io::ErrorKind::UnexpectedEof => break,
                Ok(Err(error)) => return Err(format!("the speech connection failed: {error}")),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "the speech connection did not end within {:?} after the reader exited",
                        self.step_timeout
                    ));
                }
            }
        }
        self.ended = true;
        self.pauses.clear();
        let mut taken = std::mem::take(&mut self.collected);
        taken.extend(self.pending.drain(..).map(|utterance| Heard {
            text: utterance.text,
            utterance: utterance.utterance,
        }));
        Ok(taken)
    }
}
