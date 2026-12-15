//! What a step expects to be said, and what became of an optional utterance.

/// How an expected utterance must end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Heard in full.
    Completed,
    /// Cut off, by the step that interrupts it or by speech that replaces
    /// it.
    Cancelled,
}

/// How many times an expected utterance is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Exactly once, ending as [`Expected::ending`] says.
    Once,
    /// An optional utterance ([`optional`]): not at all, or up to this
    /// many times in a row, each heard in full or cut off.
    UpTo(usize),
}

/// One expected utterance: its exact text, how it must end, and how many
/// times it is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The exact text.
    pub text: String,
    /// How it must end; not checked for an optional utterance, which may
    /// end either way.
    pub ending: Ending,
    /// Once, or, for an optional utterance, up to how many times.
    pub said: Said,
}

/// An utterance heard in full, for [`SpeechCollector::expect_sequence`](super::SpeechCollector::expect_sequence).
#[must_use]
pub fn heard(text: &str) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Completed,
        said: Said::Once,
    }
}

/// An utterance cut off, for [`SpeechCollector::expect_sequence`](super::SpeechCollector::expect_sequence).
#[must_use]
pub fn cut_off(text: &str) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Cancelled,
        said: Said::Once,
    }
}

/// An optional utterance, for [`SpeechCollector::expect_sequence`]: speech
/// whose presence the application decides by its own timing, accepted at
/// this place in the sequence heard in full, cut off, whatever cut it
/// off, or not said at all, and nothing else in its place. Each use is approved
/// and listed in `books/dev/src/reference/testing.md` ("Optional utterances"), and what
/// became of it is reported with the run ([`OptionalOutcome`]). It must be
/// followed in the same sequence by an utterance of other text, which
/// shows that it was not said.
#[must_use]
pub fn optional(text: &str) -> Expected {
    optional_up_to(text, 1)
}

/// [`optional`] said up to `times` times in a row, for speech the
/// application may repeat.
#[must_use]
pub fn optional_up_to(text: &str, times: usize) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Completed,
        said: Said::UpTo(times),
    }
}

/// What became of one optional utterance ([`optional`]) in a run: how
/// each time it was said ended, none when it was not said, reported in the
/// run's output, timeline and summary so a change in how often it comes
/// stays visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionalOutcome {
    /// Its text.
    pub text: String,
    /// The input its step answers, as the timeline describes it; `None`
    /// before any input.
    pub step: Option<String>,
    /// How each time it was said ended, in order; empty when it was not
    /// said.
    pub endings: Vec<Ending>,
}

impl std::fmt::Display for OptionalOutcome {
    /// `"text" after keys enter: absent`, `in full`, `cut off`, or, said
    /// more than once, `2 times: cut off, in full`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.text)?;
        if let Some(step) = &self.step {
            write!(f, " after {step}")?;
        }
        let endings: Vec<&str> = self
            .endings
            .iter()
            .map(|ending| match ending {
                Ending::Completed => "in full",
                Ending::Cancelled => "cut off",
            })
            .collect();
        match endings.as_slice() {
            [] => f.write_str(": absent"),
            [one] => write!(f, ": {one}"),
            all => write!(f, ": {} times: {}", all.len(), all.join(", ")),
        }
    }
}
