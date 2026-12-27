//! The messages between Core's thread and speech's, each declared once: what
//! speech tells Core, from speech's reducer to Core's. Each is written to the
//! recording under its variant's name, wherever it is on its way.

use serde::{Deserialize, Serialize};
use verbatim_model::synth::{RunningSynth, Unstarted};
use verbatim_model::{CallerUtteranceId, SpeechMark};

use crate::peer::{RequestNumber, Time};

/// What speech tells Core.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromSpeech {
    /// No synthesizer Core asked for could be started, each with why: Core
    /// ends. Taken between turns, never stepped.
    NoSpeech(Vec<Unstarted>),
    /// What Core's reducer takes, whose line is its own. The variant above may
    /// not have the name of one of its, which could be read back as that one.
    #[serde(untagged)]
    Answer(SpeechAnswer),
}

/// What speech tells Core's reducer: all that a step of its takes from speech.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechAnswer {
    /// What it reached of an utterance Core said.
    Spoke(SpeechProgress),
    /// The answer to Core's newest ask for its synthesizers: the one that runs,
    /// with its settings. Where none could start, there is
    /// [`FromSpeech::NoSpeech`] instead.
    SpeechApplied {
        /// The request it answers.
        request: RequestNumber,
        /// What runs.
        running: RunningSynth,
    },
}

/// What speech reached, in order with the utterances Core said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechProgress {
    /// Playback reached a mark.
    Mark {
        /// The utterance.
        utterance: CallerUtteranceId,
        /// The mark, as it went out in the utterance.
        mark: SpeechMark,
        /// When playback reached it, which begins the trace of what its job
        /// says (ADR 0011, "Logging and latency").
        reached: Time,
    },
    /// An utterance was spoken to its end or dropped, once for every
    /// utterance.
    Ended {
        /// The utterance.
        utterance: CallerUtteranceId,
    },
}
