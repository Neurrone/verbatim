//! What the reducer takes and gives: its inputs, its effects, and what
//! crosses to a synthesizer's host and the audio thread.

use std::num::{NonZeroU32, NonZeroUsize};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use verbatim_audio::{OutputGeneration, RoomNumber};
use verbatim_core_rewrite::Path;
use verbatim_model::{
    CallerUtteranceId, KeySeq, SpeechMark, TraceId, UtteranceEnding, UtteranceId,
};
use verbatim_protocol::cause::SeenKey;
use verbatim_protocol::latency::LatencyRecord;
use verbatim_protocol::peer::{RequestNumber, Time};
use verbatim_recording::recorder::HandOff;
use verbatim_recording::recorder::route::Route;

use crate::driver::SoundCue;
use crate::hosting::{self, Samples};
pub use crate::hosting::{HostDescription, ToHost};
use crate::render::Handed;
use verbatim_model::synth::{RunningSynth, SettingId, SynthId, Unstarted, Wanted};

/// The number of a host the reducer asked for, never reused. Its process is
/// Core's shell's, its pipe the reducer's shell's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HostNumber(pub u64);

/// One input of the reducer's.
#[derive(Debug)]
pub enum Input {
    /// What was posted to its port.
    Item(ToSpeech),
    /// A read of a host's pipe completed with these whole frames, none
    /// where it brought only part of one. No other read is issued until
    /// [`Effect::ReadOn`].
    Read {
        /// The host.
        host: HostNumber,
        /// Its frames, in order.
        frames: Vec<FromHost>,
    },
    /// A host's pipe can be used no longer: its read ended or failed, a
    /// write failed, or a frame was malformed.
    Lost {
        /// The host.
        host: HostNumber,
        /// Why.
        why: String,
    },
    /// The time [`SpeechReducer::wake`](super::SpeechReducer::wake) gave has
    /// come.
    Timer,
}

/// An item of the reducer's port, on which every poster shares one order. Its
/// `send` and `take` lines hold it whole.
#[derive(Debug, Serialize)]
pub enum ToSpeech {
    /// Core's shell says something.
    Say(Box<Say>),
    /// Core has these synthesizers tried in order, once.
    ApplySpeech {
        /// The number its answer names.
        request: RequestNumber,
        /// Each with its final settings.
        synthesizers: Vec<Wanted>,
    },
    /// Everything said ends.
    StopAllSpeech,
    /// These utterances are stale, and end.
    DropStaleSpeech(Vec<UtteranceId>),
    /// Core's shell launched a host. The pipe's ends are the reducer's
    /// shell's.
    Launched(HostNumber),
    /// Core's shell could not launch a host.
    LaunchFailed {
        /// The host.
        host: HostNumber,
        /// Why.
        why: String,
    },
    /// A host's process exited.
    Exited {
        /// The host.
        host: HostNumber,
        /// Its exit code, where it could be read.
        code: Option<u32>,
    },
    /// Core quits. The channel it waits on is the reducer's shell's, which
    /// sends it each [`Effect::Told`] from then on.
    Quitting,
    /// The hook saw a key that cuts speech.
    KeyPressed(KeySeq),
    /// The hook saw Shift alone.
    TogglePause,
    /// The delivery thread reports what the audio thread did.
    Played(Played),
}

impl HandOff for ToSpeech {
    fn route(&self) -> Route {
        Route::ToSpeech
    }
}

/// An utterance said, whole as its line holds it: the parts of what was
/// handed on beside what it is measured from.
#[derive(Debug, Serialize)]
pub struct Say {
    /// Its finished sequence, with the newest key as it was said if a key
    /// caused it.
    #[serde(flatten)]
    pub handed: Handed,
    /// What its latency is measured from: none for what is not Core's own.
    pub measured: Option<Measured>,
}

/// What an utterance's latency line needs from before speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measured {
    /// Its way through Core.
    pub path: Path,
    /// The last key Core had taken as it was said.
    pub last_key: SeenKey,
}

/// What the audio thread did, on the run's clock.
pub type Played = verbatim_audio::Played<Time>;

/// What the reducer has its shell do, in the order given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Post this to Core's inbox.
    Core(ToCore),
    /// Post this to Core's shell.
    Hosts(ToHosts),
    /// Write this to a host.
    Host(HostNumber, ToHost),
    /// Issue the next read of a host's pipe.
    ReadOn(HostNumber),
    /// Push this to the audio thread's lane.
    Lane(Record),
    /// Store this in the audio thread's controls.
    Control(Control),
    /// Post this to the control plane, and to the recording.
    Plane(ToPlane),
    /// An utterance that is not Core's, or a sound outside one, ended: for
    /// who waits to quit, and no one before [`ToSpeech::Quitting`].
    Told(UtteranceId),
}

/// What Core is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToCore {
    /// Playback reached a mark of an utterance's.
    Mark {
        /// The utterance.
        utterance: CallerUtteranceId,
        /// The mark.
        mark: SpeechMark,
        /// When.
        reached: Time,
    },
    /// An utterance ended, however it did.
    Ended(CallerUtteranceId),
    /// The answer to [`ToSpeech::ApplySpeech`].
    SpeechApplied {
        /// Its number.
        request: RequestNumber,
        /// The synthesizer that runs.
        running: RunningSynth,
    },
    /// None of the synthesizers started: these were tried.
    NoSpeech(Vec<Unstarted>),
}

/// What Core's shell does for a host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToHosts {
    /// Launch a host.
    Launch {
        /// The number it goes by.
        host: HostNumber,
        /// The synthesizer it runs.
        synthesizer: SynthId,
    },
    /// The reducer's shell lets go of the host's pipe, so it exits.
    ClosePipe(HostNumber),
    /// End the host's process.
    EndChild {
        /// The host.
        host: HostNumber,
        /// Why.
        why: &'static str,
    },
}

/// A host's message as the reducer takes it: audio by its measure alone, its
/// samples staying with the reducer's shell.
pub type FromHost = hosting::FromHost<Chunk>;

/// The measure of a chunk of audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// Frames per second.
    pub sample_rate: NonZeroU32,
    /// How many frames.
    pub frames: u32,
    /// How many of them, from its start, are silence
    /// ([`quiet_frames`](crate::quiet_frames)).
    pub quiet: u32,
}

impl Chunk {
    /// The measure of `audio`.
    #[must_use]
    pub fn of(audio: &Samples) -> Self {
        let channels = NonZeroUsize::from(audio.format.channels);
        let frames = u32::try_from(audio.samples.len() / channels).unwrap_or(u32::MAX);
        let quiet = crate::quiet_frames(audio.format, &audio.samples);
        Self {
            sample_rate: audio.format.sample_rate,
            frames,
            quiet: u32::try_from(quiet).unwrap_or(u32::MAX),
        }
    }
}

/// A record of the audio thread's lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    /// A part that comes next.
    Register {
        /// The part.
        generation: OutputGeneration,
    },
    /// Audio: the frames of a message of the read being taken, converted
    /// by the reducer's shell.
    Frames {
        /// The part.
        generation: OutputGeneration,
        /// Which of the read's messages holds them.
        message: usize,
        /// How many of its frames are left out from its start.
        skip: u32,
    },
    /// A mark at the end of the part's audio so far.
    Mark {
        /// The part.
        generation: OutputGeneration,
        /// The mark.
        mark: SpeechMark,
    },
    /// A sound there.
    Sound {
        /// The part.
        generation: OutputGeneration,
        /// Its utterance, by which one not played is told of.
        utterance: UtteranceId,
        /// The sound.
        cue: SoundCue,
    },
    /// The part has no more.
    Finish {
        /// The part.
        generation: OutputGeneration,
    },
    /// To be given back, once, as [`Played::Room`].
    Room(RoomNumber),
}

/// A control the audio thread reads at each pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    /// Every part below this one is dropped.
    Lowest(OutputGeneration),
    /// Every part in this range is dropped, and none for the range before.
    Dropped(Range<OutputGeneration>),
    /// Whether speech is held where it is.
    Pause(bool),
}

/// What the control plane and the recording are told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToPlane {
    /// An utterance's first frame played.
    Started {
        /// The utterance.
        utterance: UtteranceId,
        /// Its trace.
        trace: TraceId,
        /// When.
        at: Time,
    },
    /// An utterance ended.
    Ended {
        /// The utterance.
        utterance: UtteranceId,
        /// Its trace.
        trace: TraceId,
        /// How.
        ending: UtteranceEnding,
        /// When.
        at: Time,
    },
    /// Speech was paused, or resumed.
    Paused {
        /// Whether it is now paused.
        paused: bool,
        /// When.
        at: Time,
    },
    /// An utterance's latency.
    Latency(Box<LatencyRecord>),
    /// The synthesizer that runs.
    Synthesizer(SynthId),
    /// A synthesizer did not start.
    Unstarted(Unstarted),
    /// A synthesizer refused a setting and keeps its own value.
    SettingRefused {
        /// The synthesizer.
        synthesizer: SynthId,
        /// The setting.
        setting: SettingId,
        /// Why.
        why: String,
    },
}
