//! An expected sequence matched against what was said.

use std::time::Instant;

use verbatim_model::UtteranceEnding;

use super::expected::{Ending, Expected};
use super::failure::describe_mismatch;
use super::{SpeechCollector, Utterance};

impl SpeechCollector {
    /// Asserts that the next utterances are exactly `expected`, in order,
    /// each with its exact text and ending as it says, with nothing else in
    /// between, each queued and then ended within the reader's bound
    /// ([`Self::bound`]).
    ///
    /// # Panics
    ///
    /// Panics on any difference, with the expected and heard sequences for
    /// one in what was said ([`SpeechFailure`](super::SpeechFailure)).
    pub fn expect_sequence(&mut self, expected: &[Expected]) {
        let timeout = self.step_timeout;
        let mut actual: Vec<Utterance> = Vec::new();
        for (at, want) in expected.iter().enumerate() {
            let Some(got) = self.next_utterance(Instant::now() + timeout) else {
                self.fail_waited_out(&format!(
                    "{}\nutterance {at} ({:?}) was not queued within {timeout:?}",
                    describe_mismatch(expected, &actual),
                    want.text
                ));
            };
            let utterance = got.utterance;
            let same = got.text == want.text;
            actual.push(got);
            if !same {
                self.fail_at(&describe_mismatch(expected, &actual), utterance);
            }
        }
        for (want, got) in expected.iter().zip(&actual) {
            let ending = self.ending_by(got.utterance, Instant::now() + timeout);
            let ok = matches!(
                (want.ending, &ending),
                (Ending::Completed, Some(UtteranceEnding::Completed))
                    | (Ending::Cancelled, Some(UtteranceEnding::Cancelled))
            );
            if !ok {
                self.fail_traced(
                    &format!(
                        "the utterance {:?} was expected to end {:?}, but {}",
                        want.text,
                        want.ending,
                        ending.as_ref().map_or_else(
                            || format!("had not ended after {timeout:?}"),
                            |ending| format!("ended {ending:?}")
                        )
                    ),
                    self.traces.get(&got.utterance).copied(),
                    ending.is_none(),
                );
            }
        }
    }
}
