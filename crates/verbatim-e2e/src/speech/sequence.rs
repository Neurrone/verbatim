//! An expected sequence matched against what was said.

use std::time::{Duration, Instant};

use verbatim_model::UtteranceEnding;

use super::expected::{Ending, Expected, OptionalOutcome, Said, heard};
use super::failure::{RuledOut, describe_mismatch};
use super::{SpeechCollector, Utterance};

impl SpeechCollector {
    /// Asserts that the next utterances are exactly `texts`, in order, each
    /// heard in full, with nothing else in between, each queued and ended
    /// within the reader's bound ([`Self::bound`]).
    ///
    /// # Panics
    ///
    /// Panics, printing the expected and actual sequences and the timeline,
    /// on any difference.
    pub fn expect(&mut self, texts: &[&str]) {
        let expected: Vec<Expected> = texts.iter().map(|text| heard(text)).collect();
        self.expect_sequence_within(&expected, self.step_timeout);
    }

    /// [`expect`](Self::expect) with each utterance's ending given, for a
    /// step that interrupts speech or whose speech replaces earlier speech.
    ///
    /// # Panics
    ///
    /// As [`expect`](Self::expect).
    pub fn expect_sequence(&mut self, expected: &[Expected]) {
        self.expect_sequence_within(expected, self.step_timeout);
    }

    /// [`expect`](Self::expect) waiting up to `timeout` for each utterance
    /// to be queued and to end, for a step that speaks for a long time,
    /// such as a flood of terminal output.
    ///
    /// # Panics
    ///
    /// As [`expect`](Self::expect).
    pub fn expect_within(&mut self, texts: &[&str], timeout: Duration) {
        let expected: Vec<Expected> = texts.iter().map(|text| heard(text)).collect();
        self.expect_sequence_within(&expected, timeout);
    }

    fn expect_sequence_within(&mut self, expected: &[Expected], timeout: Duration) {
        // In compare mode an optional utterance is left out: NVDA's speech
        // is compared with what is always expected.
        let required = expected.iter().filter(|want| want.said == Said::Once);
        if self.record_expected(required.map(|want| want.text.as_str())) {
            return;
        }
        Self::require_optional_followed(expected);
        // Each reading of the sequence, each optional utterance said a
        // given number of times, is matched against the speech as it
        // arrives. The first reading in order of preference whose texts
        // and endings all match is taken; a reading still short of speech
        // waits for the next utterance, and one that cannot match is ruled
        // out. An optional utterance is therefore taken only where the
        // rest of the sequence can still match.
        let readings = Self::readings(expected);
        let spoken: Vec<Vec<Expected>> = readings
            .iter()
            .map(|counts| {
                expected
                    .iter()
                    .zip(counts)
                    .flat_map(|(want, &count)| std::iter::repeat_n(want.clone(), count))
                    .collect()
            })
            .collect();
        let mut actual: Vec<Utterance> = Vec::new();
        let mut ruled_out: Vec<Option<RuledOut>> = vec![None; spoken.len()];
        let chosen = loop {
            let mut chosen = None;
            let mut waiting = false;
            for (index, said) in spoken.iter().enumerate() {
                if ruled_out[index].is_some() {
                    continue;
                }
                if let Some(at) = said
                    .iter()
                    .zip(&actual)
                    .position(|(want, got)| want.text != got.text)
                {
                    ruled_out[index] = Some(RuledOut::Differs(at));
                    continue;
                }
                // Readings come fewest utterances first, so none after
                // one still short of speech is complete.
                if said.len() > actual.len() {
                    waiting = true;
                    continue;
                }
                if let Some(ending) = self.wrong_ending(said, &actual, timeout) {
                    ruled_out[index] = Some(ending);
                    continue;
                }
                chosen = Some(index);
                break;
            }
            if let Some(index) = chosen {
                break index;
            }
            if waiting {
                if let Some(got) = self.next_utterance(Instant::now() + timeout) {
                    actual.push(got);
                    continue;
                }
                for slot in &mut ruled_out {
                    slot.get_or_insert(RuledOut::Missing(actual.len()));
                }
            }
            let ruled_out: Vec<RuledOut> = ruled_out
                .into_iter()
                .map(|slot| slot.expect("every reading is ruled out"))
                .collect();
            self.fail_reading(expected, &spoken, &ruled_out, &actual, timeout);
        };
        let mut start = 0;
        for (want, &count) in expected.iter().zip(&readings[chosen]) {
            if want.said != Said::Once {
                self.record_optional(&want.text, &actual[start..start + count], timeout);
            }
            start += count;
        }
    }

    /// Every reading of `expected`, as how many times each of its items is
    /// said, in order of preference: the fewest utterances first, so that
    /// the sequence is matched as soon as the speech so far completes it,
    /// and among as many, the earlier optional utterances said more times.
    fn readings(expected: &[Expected]) -> Vec<Vec<usize>> {
        let mut readings = vec![Vec::new()];
        for want in expected {
            let (least, most) = match want.said {
                Said::Once => (1, 1),
                Said::UpTo(times) => (0, times),
            };
            readings = readings
                .into_iter()
                .flat_map(|reading: Vec<usize>| {
                    (least..=most).rev().map(move |count| {
                        let mut reading = reading.clone();
                        reading.push(count);
                        reading
                    })
                })
                .collect();
        }
        // A stable sort keeps the order among as many utterances.
        readings.sort_by_key(|reading| reading.iter().sum::<usize>());
        readings
    }

    /// Waits for each utterance of `said`, a reading whose texts match
    /// `actual`, that is said once to end, and returns how the first whose
    /// ending is not the one expected rules the reading out.
    fn wrong_ending(
        &mut self,
        said: &[Expected],
        actual: &[Utterance],
        timeout: Duration,
    ) -> Option<RuledOut> {
        for (at, (want, got)) in said.iter().zip(actual).enumerate() {
            if want.said != Said::Once {
                continue;
            }
            let ending = self.ending_by(got.utterance, Instant::now() + timeout);
            let ok = matches!(
                (want.ending, &ending),
                (Ending::Completed, Some(UtteranceEnding::Completed))
                    | (Ending::Cancelled, Some(UtteranceEnding::Cancelled))
            );
            if !ok {
                return Some(RuledOut::Ending { at, ending });
            }
        }
        None
    }

    /// Fails the assertion of `expected` once every reading is ruled out,
    /// naming why the reading that matched the most speech was, the most
    /// preferred of those that matched as much.
    fn fail_reading(
        &self,
        expected: &[Expected],
        spoken: &[Vec<Expected>],
        ruled_out: &[RuledOut],
        actual: &[Utterance],
        timeout: Duration,
    ) -> ! {
        let reached = |index: usize| match &ruled_out[index] {
            RuledOut::Differs(at) | RuledOut::Missing(at) => *at,
            RuledOut::Ending { .. } => spoken[index].len(),
        };
        let mut best = 0;
        for index in 1..spoken.len() {
            if reached(index) > reached(best) {
                best = index;
            }
        }
        let said = &spoken[best];
        match &ruled_out[best] {
            RuledOut::Differs(at) => self.fail_at(
                &describe_mismatch(&said[..=*at], &actual[..=*at], expected),
                actual[*at].utterance,
            ),
            RuledOut::Ending { at, ending } => self.fail_traced(
                &format!(
                    "the utterance {:?} was expected to end {:?}, but {}",
                    said[*at].text,
                    said[*at].ending,
                    ending.as_ref().map_or_else(
                        || format!("had not ended after {timeout:?}"),
                        |ending| format!("ended {ending:?}")
                    )
                ),
                self.traces.get(&actual[*at].utterance).copied(),
                ending.is_none(),
            ),
            RuledOut::Missing(at) => {
                let at = *at;
                self.fail_waited_out(&format!(
                    "{}\nutterance {at} ({:?}) was not queued within {timeout:?}",
                    describe_mismatch(&said[..=at], actual, expected),
                    said[at].text
                ))
            }
        }
    }

    /// Waits for each of `said`, an optional utterance of `text` as many
    /// times as it was said, to end, heard in full or cut off, and records
    /// what became of it, on the timeline and in
    /// [`Self::optional_outcomes`].
    fn record_optional(&mut self, text: &str, said: &[Utterance], timeout: Duration) {
        let mut endings = Vec::new();
        for got in said {
            let deadline = Instant::now() + timeout;
            match self.ending_by(got.utterance, deadline) {
                Some(UtteranceEnding::Completed) => endings.push(Ending::Completed),
                Some(UtteranceEnding::Cancelled) => endings.push(Ending::Cancelled),
                ending => self.fail_at(
                    &format!(
                        "the optional utterance {:?} was expected to be heard in full or cut off, but {}",
                        got.text,
                        ending.map_or_else(
                            || format!("had not ended after {timeout:?}"),
                            |ending| format!("ended {ending:?}")
                        )
                    ),
                    got.utterance,
                ),
            }
        }
        let outcome = OptionalOutcome {
            text: text.to_owned(),
            step: self.timeline.step_at(crate::timeline::unix_ms()),
            endings,
        };
        self.timeline
            .push_note(&format!("optional utterance {outcome}"));
        self.optional_outcomes.push(outcome);
    }

    /// Fails as a harness error unless every optional utterance in
    /// `expected` is followed by an utterance said once with other text,
    /// whose arrival shows that the optional one was not said.
    fn require_optional_followed(expected: &[Expected]) {
        for (index, want) in expected.iter().enumerate() {
            if want.said != Said::Once
                && !expected[index + 1..]
                    .iter()
                    .any(|next| next.said == Said::Once && next.text != want.text)
            {
                panic!(
                    "harness error: the optional utterance {:?} is not followed by an utterance of other text that is always said",
                    want.text
                );
            }
        }
    }

    /// What became of each optional utterance asserted so far, in order.
    #[must_use]
    pub fn optional_outcomes(&self) -> &[OptionalOutcome] {
        &self.optional_outcomes
    }
}
