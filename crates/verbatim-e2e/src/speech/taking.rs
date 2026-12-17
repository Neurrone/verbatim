//! Speech taken without expecting its words: until it is idle, until a text, or
//! to the end.

use std::io;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use verbatim_model::{UtteranceEnding, UtteranceId};

use super::{Heard, Mode, SpeechCollector, Utterance};

impl SpeechCollector {
    /// The utterances queued from now until one whose text is exactly
    /// `until`, inclusive, each waited for up to `timeout`, for a step whose
    /// speech cannot be known before it runs. The caller asserts on every
    /// one returned; none of them is matched otherwise.
    ///
    /// # Panics
    ///
    /// Panics if `until` is not queued, or a gap between utterances is
    /// longer than `timeout`.
    pub fn take_until(&mut self, until: &str, timeout: Duration) -> Vec<Heard> {
        self.refuse_in_compare_mode("take_until");
        let mut taken = Vec::new();
        loop {
            let deadline = Instant::now() + timeout;
            let Some(got) = self.next_utterance(deadline) else {
                self.fail_waited_out(&format!(
                    "{until:?} was not queued; nothing was queued for {timeout:?} after {} utterances",
                    taken.len()
                ));
            };
            let last = got.text == until;
            taken.push(Heard {
                text: got.text,
                utterance: got.utterance,
            });
            if last {
                return taken;
            }
        }
    }

    /// The next utterance queued, whatever its text, waited for up to
    /// `timeout`, for a measurement step whose speech cannot be known
    /// before it runs. The caller asserts on it; it is matched otherwise
    /// by nothing.
    ///
    /// # Panics
    ///
    /// Panics if nothing is queued within `timeout`.
    pub fn take_next(&mut self, timeout: Duration) -> Heard {
        self.refuse_in_compare_mode("take_next");
        let Some(got) = self.next_utterance(Instant::now() + timeout) else {
            self.fail_waited_out(&format!("nothing was queued for {timeout:?}"));
        };
        Heard {
            text: got.text,
            utterance: got.utterance,
        }
    }

    /// Waits up to the reader's bound ([`Self::bound`]) until an utterance no assertion has
    /// matched yet is queued, without matching it: evidence that Verbatim
    /// has spoken for a change, after which the scenario reads state it
    /// fixes its expectation from, then asserts the utterance exactly. In
    /// compare mode it returns at once, since the step before waited for
    /// NVDA to be quiet.
    ///
    /// # Panics
    ///
    /// Panics if nothing is queued in time.
    pub fn await_next_queued(&mut self) {
        if self.mode == Mode::Compare {
            return;
        }
        let deadline = Instant::now() + self.step_timeout;
        while self.pending.is_empty() {
            if Instant::now() >= deadline {
                self.fail_waited_out(&format!("nothing was queued for {:?}", self.step_timeout));
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
    }

    /// How `heard` ended, waiting up to `timeout` for it to end; `None`
    /// when it had not.
    pub fn ending_of(&mut self, heard: &Heard, timeout: Duration) -> Option<UtteranceEnding> {
        if self.mode == Mode::Compare {
            return None;
        }
        self.ending_by(heard.utterance, Instant::now() + timeout)
    }

    /// Asserts that nothing more was said: Verbatim is asked, on this
    /// connection, to answer once it has handled the input numbered
    /// `after_input` (the last key or character the scenario injected, if
    /// any) and everything before it, and is idle; every utterance queued
    /// before the answer arrives first, and every one must already have
    /// been matched. Every matched utterance must also have ended.
    ///
    /// # Panics
    ///
    /// Panics, naming the unexpected utterances, if anything was queued
    /// that no assertion matched, or if Verbatim does not become idle.
    pub fn expect_nothing_more(&mut self, after_input: Option<u64>) {
        if self.mode == Mode::Compare {
            self.close_step();
            return;
        }
        self.await_idle(after_input, self.step_timeout);
        if self.mode == Mode::CollectOnly {
            // Collected, never failed on: the timeline keeps every
            // utterance with its time, and Verbatim's log its latency.
            self.require_all_asserted("after the scenario's last step");
            return;
        }
        self.require_all_asserted("after the scenario's last assertion");
        let unended: Vec<UtteranceId> = self.unended.iter().copied().collect();
        for utterance in unended {
            let deadline = Instant::now() + self.step_timeout;
            if self.ending_by(utterance, deadline).is_none() {
                self.fail_at(
                    &format!(
                        "{:?} had not ended {:?} after the scenario's last assertion",
                        self.text_of(utterance),
                        self.step_timeout
                    ),
                    utterance,
                );
            }
        }
        self.require_all_asserted("while the last utterances ended");
    }

    /// Every utterance not yet matched that was queued before Verbatim
    /// reports it has handled the input numbered `after_input` and
    /// everything before it, and is idle, in order: for the one step whose
    /// speech cannot be known before it runs (`books/dev/src/reference/testing.md`, "Exact
    /// assertions"). The caller asserts on every one returned; each counts
    /// as matched.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle.
    pub fn take_until_idle(&mut self, after_input: Option<u64>) -> Vec<Heard> {
        self.refuse_in_compare_mode("take_until_idle");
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

    /// For the measurement workloads, which assert no speech: every
    /// utterance collected or not yet matched once Verbatim is idle after
    /// the input numbered `after_input`, and every frame that has reached
    /// the harness since, each counted as matched without its content
    /// being asserted. Taken just before an input, it leaves nothing for
    /// that input's own check, including speech that comes after Verbatim
    /// reports itself idle, such as an application's event after a key.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle or the connection fails.
    pub fn take_all_queued(&mut self, after_input: Option<u64>) -> Vec<Heard> {
        self.take_all_queued_within(after_input, self.step_timeout)
    }

    /// [`Self::take_all_queued`], letting Verbatim take up to `bound` to
    /// become idle: for a measurement whose keys Verbatim is known to keep
    /// waiting longer than the reader's bound ([`Self::bound`]). A bound on a hang.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle within `bound` or the
    /// connection fails.
    pub fn take_all_queued_within(
        &mut self,
        after_input: Option<u64>,
        bound: Duration,
    ) -> Vec<Heard> {
        self.refuse_in_compare_mode("take_all_queued");
        let mut taken = std::mem::take(&mut self.collected);
        self.await_idle(after_input, bound);
        self.read_arrived();
        self.pauses.clear();
        taken.extend(self.pending.drain(..).map(|utterance| Heard {
            text: utterance.text,
            utterance: utterance.utterance,
        }));
        taken
    }

    /// From now on this scenario asserts no speech, as the measurement
    /// workloads do. Every utterance is still read, timed and kept on the
    /// timeline, and unmatched ones are collected for
    /// [`Self::take_all_queued`] rather than failing the scenario, before
    /// an input or at its end. Only a scenario file's live run sets it,
    /// which holds all it heard to its snapshot ([`Self::take_collected`]).
    pub fn collect_only(&mut self) {
        self.mode = Mode::CollectOnly;
    }

    /// What was said before the last input and is not yet taken, once this
    /// scenario asserts no speech ([`Self::collect_only`]).
    pub(crate) fn take_collected(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.collected)
    }

    /// Absorbs every frame that has already reached the harness, without
    /// waiting for any and without failing on a connection that has gone,
    /// since the run may have failed for that: for compare mode's report
    /// ([`Self::take_steps`]), and once a run whose quit of Verbatim
    /// failed has ended, when the connection's end may never come.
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
    /// last one included, which a run that asserts no endings (the measure
    /// set) or that failed has not waited for. The reader records each
    /// frame on the timeline and then passes it on, so the timeline can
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

    /// Once Verbatim has exited by itself, at a step that makes it exit:
    /// takes every frame up to the speech connection's end, waiting at
    /// most the step timeout, and asserts that the last utterance is
    /// exactly `last`. The utterances before it, said between the step's
    /// input and the exit, are taken unasserted: which come depends on when
    /// the exit overtakes the application's events (`books/dev/src/reference/testing.md`,
    /// "Exact assertions").
    ///
    /// # Panics
    ///
    /// Panics if the connection does not end in time, or the last
    /// utterance is not `last`.
    pub fn expect_last_at_the_end(&mut self, last: &str) {
        self.refuse_in_compare_mode("expect_last_at_the_end");
        let deadline = Instant::now() + self.step_timeout;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(wait) {
                Ok(Ok(arrived)) => {
                    let _ = self.take(Ok(arrived));
                }
                Ok(Err(io::Error { .. })) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => self.fail(&format!(
                    "the speech connection did not end within {:?} after Verbatim exited",
                    self.step_timeout
                )),
            }
        }
        self.ended = true;
        let taken: Vec<Utterance> = self.pending.drain(..).collect();
        if taken.last().is_none_or(|utterance| utterance.text != last) {
            let texts: Vec<&str> = taken
                .iter()
                .map(|utterance| utterance.text.as_str())
                .collect();
            self.fail(&format!(
                "expected {last:?} to be the last thing said before Verbatim exited; after the step came {texts:?}"
            ));
        }
    }

    /// Once the reader has exited at a scenario file's step, which holds
    /// all it heard to its snapshot: every utterance collected or not yet
    /// matched, up to the speech connection's end, waiting at most the step
    /// timeout, each counted as matched.
    ///
    /// # Errors
    ///
    /// Returns the problem when the connection does not end in time.
    pub(crate) fn take_to_the_end(&mut self) -> Result<Vec<Heard>, String> {
        self.refuse_in_compare_mode("take_to_the_end");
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
