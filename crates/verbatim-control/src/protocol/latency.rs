//! A trace's latency, stage by stage: its first utterance's.

use serde::{Deserialize, Serialize};
use verbatim_model::TraceId;
use verbatim_protocol::peer::Time;

/// The latency of the first utterance of one trace, once it has played: its
/// moments and its stages, and nothing of what it said
/// (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatencyRecord {
    /// The trace the utterance is the first of.
    pub trace_id: TraceId,
    /// When its trace began: the hook saw the key, the reader received the
    /// event, speech reached the mark, or Core took an input of its own.
    pub began_at: Time,
    /// When the utterance entered the speech queue.
    pub speech_queued_at: Time,
    /// When the audio device took its first frame.
    pub audio_started_at: Time,
    /// How long it waited behind earlier speech, in microseconds: from
    /// `speech_queued_at` to its synthesis starting; `None` for one whose
    /// synthesis never started, whose wait is not known.
    #[serde(deserialize_with = "verbatim_model::required::present")]
    pub waited_us: Option<u64>,
    /// How long each stage it passed took, in pipeline order. A stage it
    /// did not pass is left out. Those up to
    /// [`ToSpeech`](LatencyStageKind::ToSpeech) add up to the time from
    /// `began_at` to `speech_queued_at`.
    pub stages: Vec<LatencyStage>,
}

/// One stage of a [`LatencyRecord`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatencyStage {
    /// Which stage, with its count of asks or calls if it has one.
    pub kind: LatencyStageKind,
    /// How long it took, in microseconds.
    pub duration_us: u64,
}

/// The stages of an announcement's latency, in pipeline order
/// (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions"). Time spent waiting
/// behind earlier speech is not a stage but
/// [`LatencyRecord::waited_us`]: it is the queue doing its job, not latency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LatencyStageKind {
    /// From the keyboard hook seeing a key to the step of Core's that took
    /// it.
    HookToCore,
    /// From the listener receiving an event to its worker beginning the
    /// check of it.
    ListenerQueue,
    /// The listener's check of the event.
    ListenerCheck {
        /// The calls into applications it made.
        calls: u32,
    },
    /// To the step of Core's that took the event, from the end of the
    /// listener's check, or from the reader receiving an event that no
    /// worker checked.
    ReaderToCore,
    /// From speech reaching a mark to the step of Core's that took it.
    MarkToCore,
    /// From the step that took the trace's input to the one that queued the
    /// saying job, for a job queued by an earlier job of the trace.
    EarlierInTrace,
    /// From the saying job joining Core's queue to it running.
    CoreQueue,
    /// Waiting for a reader to start before a request could be sent.
    ReaderStarting,
    /// From each asking step to its reader's worker job.
    ToReaders {
        /// The requests answered.
        asks: u32,
    },
    /// The worker jobs' own time.
    Reads {
        /// The calls into applications they made.
        calls: u32,
    },
    /// From each worker job's end to the step that took its answer.
    FromReaders,
    /// Requests that ended with no answer.
    AsksNeverAnswered {
        /// How many.
        asks: u32,
    },
    /// Blocking work.
    BlockingWork,
    /// The job's timed waits.
    Sleeping,
    /// Core's queue running other jobs inside the saying job's turn.
    RunningOtherJobs,
    /// The saying job's own steps.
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
    pub const fn label(self) -> &'static str {
        match self {
            Self::HookToCore => "hook to Core",
            Self::ListenerQueue => "waiting in the listener's queue",
            Self::ListenerCheck { .. } => "the listener's check",
            Self::ReaderToCore => "reader to Core",
            Self::MarkToCore => "mark to Core",
            Self::EarlierInTrace => "earlier in the trace",
            Self::CoreQueue => "waiting in Core's queue",
            Self::ReaderStarting => "waiting for a reader to start",
            Self::ToReaders { .. } => "to the readers",
            Self::Reads { .. } => "reads",
            Self::FromReaders => "back from the readers",
            Self::AsksNeverAnswered { .. } => "asks never answered",
            Self::BlockingWork => "blocking work",
            Self::Sleeping => "sleeping",
            Self::RunningOtherJobs => "running other jobs",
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

    /// The stage's count and what it counts, for a stage that has one, as
    /// the log line and `verbatim-inspect latency` print it.
    #[must_use]
    pub const fn count(self) -> Option<(u32, &'static str)> {
        match self {
            Self::ListenerCheck { calls } | Self::Reads { calls } => Some((calls, "calls")),
            Self::ToReaders { asks } | Self::AsksNeverAnswered { asks } => Some((asks, "asks")),
            Self::HookToCore
            | Self::ListenerQueue
            | Self::ReaderToCore
            | Self::MarkToCore
            | Self::EarlierInTrace
            | Self::CoreQueue
            | Self::ReaderStarting
            | Self::FromReaders
            | Self::BlockingWork
            | Self::Sleeping
            | Self::RunningOtherJobs
            | Self::Reducer
            | Self::ToSpeech
            | Self::Synthesis
            | Self::SynthRequest
            | Self::ToHost
            | Self::HostFirstChunk
            | Self::HostReturn
            | Self::LeadingSilence
            | Self::MixerAndDevice
            | Self::DeviceClock => None,
        }
    }
}
