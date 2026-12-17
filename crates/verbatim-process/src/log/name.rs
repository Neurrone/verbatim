//! A process's name in the log, which its log file has too.

use std::num::{NonZeroU32, NonZeroU64};

/// The flag naming the process in the log, which the guardian gives Core
/// and Core gives an outpost: neither knows its own generation otherwise.
pub const LOG_NAME: &str = "--log-name";

/// A process's name, which each line of its log holds and its log file is
/// named by: one word of letters, digits, `-`, `_` and `.`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessName(String);

impl ProcessName {
    /// The guardian's.
    #[must_use]
    pub fn guardian() -> Self {
        Self("guardian".to_owned())
    }

    /// The name of the Core the guardian started as its `generation`.
    #[must_use]
    pub fn core(generation: NonZeroU32) -> Self {
        Self(format!("core-{generation}"))
    }

    /// The recording process's.
    #[must_use]
    pub fn recorder() -> Self {
        Self("recorder".to_owned())
    }

    /// The listener's.
    #[must_use]
    pub fn listener() -> Self {
        Self("listener".to_owned())
    }

    /// The name of the outpost Core launched as its `generation`.
    #[must_use]
    pub fn outpost(generation: NonZeroU64) -> Self {
        Self(format!("outpost-{generation}"))
    }

    /// The name of the host of `synthesizer`, an id; a character a name
    /// does not hold is written `_`.
    #[must_use]
    pub fn synth(synthesizer: &str) -> Self {
        let id = synthesizer
            .chars()
            .map(|character| if named(character) { character } else { '_' });
        Self("synth-".chars().chain(id).collect())
    }

    /// The name `text` is, as [`LOG_NAME`] gives it; none for text that is
    /// no name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        (!text.is_empty() && text.chars().all(named)).then(|| Self(text.to_owned()))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether a name holds `character`.
fn named(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
}
