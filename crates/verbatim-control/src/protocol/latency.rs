//! One key press's or event's latency, stage by stage.

use serde::{Deserialize, Serialize};
use verbatim_model::TraceId;
use verbatim_protocol::peer::Time;

/// One end-to-end latency timeline (legacy:books/dev/src/reference/crates/verbatim-app.md, the latency ledger).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatencyRecord {
    /// The trace the timeline belongs to.
    pub trace_id: TraceId,
    /// When the OS event or keypress was first observed.
    pub event_observed_at: Time,
    /// When the resulting utterance entered the speech queue.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub speech_queued_at: Option<Time>,
    /// When the first audio buffer reached the device.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub audio_started_at: Option<Time>,
    /// How long each stage the timeline passed took, in pipeline order. A
    /// stage the timeline did not pass, or has not reached yet, is left
    /// out.
    pub stages: Vec<LatencyStage>,
}

/// One stage of a [`LatencyRecord`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatencyStage {
    /// Which stage.
    pub kind: LatencyStageKind,
    /// How long it took, in microseconds.
    pub duration_us: u64,
}

/// The stages of a latency timeline, in pipeline order (legacy:books/dev/src/reference/crates/verbatim-app.md, the latency ledger). Time spent waiting behind earlier speech is not a stage: it
/// is the queue doing its job, not latency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LatencyStageKind {
    /// From the keyboard hook seeing a caret key to the reducer having
    /// handled it and asked the outpost for the caret.
    HookToCore,
    /// The reducer.
    Reducer,
    /// From the reducer to the speech queue.
    ToSpeech,
    /// From synthesis starting to the synthesizer's first audio, for a
    /// synthesizer that does not tell its parts apart; one that does has
    /// [`SynthRequest`](Self::SynthRequest), [`ToHost`](Self::ToHost),
    /// [`HostFirstChunk`](Self::HostFirstChunk) and
    /// [`HostReturn`](Self::HostReturn) instead.
    Synthesis,
    /// From the synthesizer's driver asked to speak to its request's write
    /// to the synthesizer host beginning.
    SynthRequest,
    /// From the request's write beginning to the synthesizer host having
    /// read it: the encoding, the pipe, and the host's reader.
    ToHost,
    /// From the synthesizer host taking the request to its synthesizer's
    /// first chunk of audio.
    HostFirstChunk,
    /// From the synthesizer host beginning to write the first chunk to the
    /// synth thread handling it: the encoding, the pipe, the synth thread's
    /// wake and read, and any frames read with the chunk and handled first.
    HostReturn,
    /// The synthesizer's leading silence, skipped before the mixer.
    LeadingSilence,
    /// From the mixer to the audio device starting.
    MixerAndDevice,
    /// From the audio device taking the first frame to its own clock
    /// passing it: the device's buffer and the engine, read from the
    /// device's clock, for a device that has one.
    DeviceClock,
}

impl LatencyStageKind {
    /// The stage's developer-facing name, as the latency log line and
    /// `verbatim-inspect latency` print it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::HookToCore => "hook to Core",
            Self::Reducer => "reducer",
            Self::ToSpeech => "to speech",
            Self::Synthesis => "synthesis",
            Self::SynthRequest => "synthesizer request",
            Self::ToHost => "to the synthesizer host",
            Self::HostFirstChunk => "the host's first chunk",
            Self::HostReturn => "back from the synthesizer host",
            Self::LeadingSilence => "leading silence",
            Self::MixerAndDevice => "mixer and device",
            Self::DeviceClock => "device clock",
        }
    }
}
