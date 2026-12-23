//! What a recording's `fault` lines say of speech.

use serde::Serialize;
use verbatim_model::UtteranceId;
use verbatim_model::synth::{SettingId, SynthId};

/// Why speech is not all that was asked for, where only the log said so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum SpeechFault<'a> {
    /// The synthesizer refused a setting, and keeps the value it had.
    SettingRefused {
        /// The synthesizer.
        synth: SynthId,
        /// The setting.
        setting: &'a SettingId,
        /// What it answered.
        why: String,
    },
    /// A synthesizer did not start, and the next is tried or the one before kept.
    Unstarted {
        /// The synthesizer.
        synth: &'a SynthId,
        /// What it was doing.
        step: &'a str,
        /// What went wrong.
        why: String,
    },
    /// A sound was not played: the mixer refused it, or no device could be
    /// opened to play it.
    SoundUnplayed {
        /// The utterance it stands in, or the event's own number.
        utterance: UtteranceId,
        /// The id of the indication it reports.
        indication: &'a str,
        /// What went wrong.
        why: String,
    },
}
