//! What the reader's start is expected to say.

/// How an expected utterance must end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Heard in full.
    Completed,
    /// Cut off, by an input that interrupts it or by speech that replaces
    /// it.
    Cancelled,
}

/// One expected utterance: its exact text and how it must end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The exact text.
    pub text: String,
    /// How it must end.
    pub ending: Ending,
}

/// An utterance heard in full, for [`SpeechCollector::expect_sequence`](super::SpeechCollector::expect_sequence).
#[must_use]
pub fn heard(text: &str) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Completed,
    }
}

/// An utterance cut off, for [`SpeechCollector::expect_sequence`](super::SpeechCollector::expect_sequence).
#[must_use]
pub fn cut_off(text: &str) -> Expected {
    Expected {
        text: text.to_owned(),
        ending: Ending::Cancelled,
    }
}
