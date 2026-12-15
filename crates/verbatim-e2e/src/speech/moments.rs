//! An utterance expected to be queued, to start, to end, to pause or to resume.

use std::time::Instant;

use verbatim_model::UtteranceEnding;

use super::expected::{Ending, Expected, heard};
use super::failure::describe_mismatch;
use super::{COMPARED, Heard, Mode, SpeechCollector, Utterance};

impl SpeechCollector {
    /// Asserts that the next utterance is exactly `text` and that its audio
    /// has started to play, without waiting for it to end: for a step that
    /// then interrupts it. Its ending is asserted later with
    /// [`expect_ended`](Self::expect_ended).
    ///
    /// # Panics
    ///
    /// Panics if the next utterance is anything else, if it ends without
    /// having played, or if it does not start within the reader's bound ([`Self::bound`]).
    pub fn expect_started(&mut self, text: &str) -> Heard {
        if self.record_interrupted([text]) {
            return Heard {
                text: text.to_owned(),
                utterance: COMPARED,
            };
        }
        let deadline = Instant::now() + self.step_timeout;
        let expected = [heard(text)];
        let Some(got) = self.next_utterance(deadline) else {
            self.fail_waited_out(&format!(
                "{}\nthe utterance {text:?} was not queued within {:?}",
                describe_mismatch(&expected, &[], &expected),
                self.step_timeout
            ));
        };
        if got.text != text {
            self.fail_at(
                &describe_mismatch(&expected, std::slice::from_ref(&got), &expected),
                got.utterance,
            );
        }
        while !self.started.contains(&got.utterance) {
            if let Some(ending) = self.endings.get(&got.utterance) {
                self.fail_at(
                    &format!("{text:?} ended {ending:?} without playing"),
                    got.utterance,
                );
            }
            if Instant::now() >= deadline {
                self.fail_at(
                    &format!(
                        "{text:?} did not start playing within {:?}",
                        self.step_timeout
                    ),
                    got.utterance,
                );
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
        Heard {
            text: got.text,
            utterance: got.utterance,
        }
    }

    /// Asserts that the next utterances are exactly `texts`, in order,
    /// queued, without waiting for them to end: for a step that then
    /// interrupts them, whose endings are asserted afterwards with
    /// [`expect_ended`](Self::expect_ended).
    ///
    /// # Panics
    ///
    /// As [`expect`](Self::expect), apart from the endings.
    pub fn expect_queued(&mut self, texts: &[&str]) -> Vec<Heard> {
        if self.record_interrupted(texts.iter().copied()) {
            return texts
                .iter()
                .map(|text| Heard {
                    text: (*text).to_owned(),
                    utterance: COMPARED,
                })
                .collect();
        }
        let expected: Vec<Expected> = texts.iter().map(|text| heard(text)).collect();
        let mut actual: Vec<Utterance> = Vec::new();
        for (index, want) in expected.iter().enumerate() {
            let deadline = Instant::now() + self.step_timeout;
            let Some(got) = self.next_utterance(deadline) else {
                self.fail_waited_out(&format!(
                    "{}\nutterance {index} ({:?}) was not queued within {:?}",
                    describe_mismatch(&expected, &actual, &expected),
                    want.text,
                    self.step_timeout
                ));
            };
            actual.push(got.clone());
            if got.text != want.text {
                self.fail_at(
                    &describe_mismatch(&expected, &actual, &expected),
                    got.utterance,
                );
            }
        }
        actual
            .into_iter()
            .map(|utterance| Heard {
                text: utterance.text,
                utterance: utterance.utterance,
            })
            .collect()
    }

    /// Asserts that `heard`, matched by
    /// [`expect_started`](Self::expect_started), ended as `ending` says,
    /// waiting up to the reader's bound ([`Self::bound`]) for it to end.
    ///
    /// # Panics
    ///
    /// Panics if it ended otherwise, or had not ended in time.
    pub fn expect_ended(&mut self, heard: &Heard, ending: Ending) {
        if self.mode == Mode::Compare {
            return;
        }
        let deadline = Instant::now() + self.step_timeout;
        let ended = self.ending_by(heard.utterance, deadline);
        let ok = matches!(
            (ending, &ended),
            (Ending::Completed, Some(UtteranceEnding::Completed))
                | (Ending::Cancelled, Some(UtteranceEnding::Cancelled))
        );
        if !ok {
            self.fail_at(
                &format!(
                    "the utterance {:?} was expected to end {ending:?}, but {}",
                    heard.text,
                    ended.map_or_else(
                        || "had not ended".to_owned(),
                        |ended| format!("ended {ended:?}")
                    )
                ),
                heard.utterance,
            );
        }
    }

    /// Requires, for a step meant to cut `heard` off while it plays, that
    /// `heard` had not been heard in full when the step's action had
    /// completed, which is now: every frame already on its way is read
    /// first. Its having been cut off already passes, as Verbatim may act
    /// on the change before the harness sees the action complete. An
    /// action that completes only after the utterance has played to its
    /// end did not test what the step was meant to, so that fails as a
    /// harness error, not as Verbatim's: the action was too slow, which
    /// `when` describes.
    ///
    /// # Panics
    ///
    /// Panics if `heard` had been heard in full.
    pub fn require_not_completed(&mut self, heard: &Heard, when: &str) {
        if self.mode == Mode::Compare {
            return;
        }
        self.read_arrived();
        if matches!(
            self.endings.get(&heard.utterance),
            Some(UtteranceEnding::Completed)
        ) {
            self.fail_at(
                &format!(
                    "harness error: {:?} had been heard in full {when}, so the step meant to cut it off came too late",
                    heard.text
                ),
                heard.utterance,
            );
        }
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
        if self.mode == Mode::Compare {
            return;
        }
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
                self.fail(&format!(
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
