//! The messages between Core's thread and speech's, each declared once, from the
//! one's reducer to the other's: what speech tells Core, and what Core asks of
//! speech beside what it says. Each is written to the recording as an item of the
//! inbox it goes to, under its own variant's name: the types that wrap it add none.

use serde::{Deserialize, Serialize};
use verbatim_model::synth::{RunningSynth, SynthRequest, Unstarted};
use verbatim_model::{CallerUtteranceId, SpeechMark, UtteranceId};
use verbatim_windows_calls::api::HandOff;
use verbatim_windows_calls::api::route::Route;

use crate::peer::{RequestNumber, Time};

/// The number of a synthesizer's host that the speech reducer asked for, never
/// reused. Its process is held by Core's thread, its pipe by speech's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HostNumber(pub u64);

/// What Core asks of speech, beside the utterances it says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechAsk {
    /// Core's first ask, and one at each change of a speech setting: run the first
    /// of some synthesizers, or the next that starts, with the settings it names,
    /// which are always all Core has. Speech finds what differs. The newest is
    /// answered by one [`SpeechAnswer::SpeechApplied`]; one not yet answered as a
    /// newer comes gets no answer.
    ApplySpeech {
        /// The number its answer repeats.
        request: RequestNumber,
        /// The synthesizers in order, with their settings.
        asked: SynthRequest,
    },
    /// Everything said ends, as by NVDA's `speech.cancelSpeech`.
    StopAllSpeech,
    /// These focus utterances end, each that speech still holds, as NVDA's speech
    /// manager drops cancelled speech (`speech/manager.py` 565 to 580): their
    /// subject is no longer current. An id it no longer holds is ignored.
    DropStaleSpeech(Vec<UtteranceId>),
}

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

/// Speech hands it over as it is, and Core's side makes it an item of its inbox,
/// whose line is the same.
impl HandOff for FromSpeech {
    fn route(&self) -> Route {
        Route::SpeechToCore
    }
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
