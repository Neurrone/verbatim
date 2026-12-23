//! What the reducer takes and gives: its inputs, its effects, and what
//! crosses to a synthesizer's host and the audio thread.

use std::num::{NonZeroU16, NonZeroU32};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use verbatim_core_rewrite::Path;
use verbatim_model::{
    CallerUtteranceId, KeySeq, SpeechMark, TraceId, UtteranceEnding, UtteranceId,
};
use verbatim_protocol::cause::SeenKey;
use verbatim_protocol::latency::LatencyRecord;
use verbatim_protocol::peer::{RequestNumber, Time};

use crate::driver::{IndexMark, SoundCue, SpeechSequence};
use crate::hosting::HostTiming;
use crate::render::Handed;
use crate::settings::{SettingDescriptor, SettingId, SettingValue, SynthId};

/// The number each part of an utterance gets as it is handed on, never
/// reused: 32 bits, so that a range of them fits one atomic value of the
/// audio thread's controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct OutputGeneration(pub u32);

impl OutputGeneration {
    /// The one after it. The last is given again: a run would take years at
    /// a hundred parts a second to reach it.
    pub(super) const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// The number of a host the reducer asked for, never reused. Its process is
/// Core's shell's, its pipe the reducer's shell's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HostNumber(pub u64);

/// The number of a [`Record::Room`], never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RoomNumber(pub u64);

/// The number of one stretch in which audio converted for the device can
/// play: it changes with the device's format and after an absence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Epoch(pub u32);

/// A device that plays: what the reducer counts its records by, and what its
/// shell converts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// Frames per second.
    pub sample_rate: NonZeroU32,
    /// Interleaved channel count.
    pub channels: NonZeroU16,
    /// The stretch it opened.
    pub epoch: Epoch,
}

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

/// An item of the reducer's port, on which every poster shares one order.
#[derive(Debug)]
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
        /// Its exit code.
        code: u32,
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

/// An utterance said.
#[derive(Debug)]
pub struct Say {
    /// Its finished sequence, with the newest key as it was said if a key
    /// caused it.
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

/// A synthesizer to try, with the settings to give it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// The synthesizer.
    pub synthesizer: SynthId,
    /// Its settings. One it does not have is ignored.
    pub settings: Values,
}

/// Settings with their values.
pub type Values = Vec<(SettingId, SettingValue)>;

/// What the audio thread did, each with the time of the pass that did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Played {
    /// The device took a part's first frame.
    Started {
        /// The part.
        generation: OutputGeneration,
        /// When.
        at: Time,
        /// Whether the device's clock is to report the frame too.
        clocked: bool,
    },
    /// The device's clock passed a part's first frame.
    Heard {
        /// The part.
        generation: OutputGeneration,
        /// When; none where its time could not be placed on the run's clock.
        at: Option<Time>,
    },
    /// Playback reached a mark.
    Mark {
        /// The part.
        generation: OutputGeneration,
        /// The mark.
        mark: SpeechMark,
        /// When.
        at: Time,
    },
    /// A part played to its end.
    Finished {
        /// The part.
        generation: OutputGeneration,
        /// When.
        at: Time,
    },
    /// Everything before this record has played or was dropped.
    Room(RoomNumber),
    /// A sound outside an utterance, the exit's, played to its end.
    SoundEnded(UtteranceId),
    /// The device's state changed.
    Device(DeviceState),
}

/// The device's state, as the audio thread tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceState {
    /// It is being opened: speech waits.
    Opening,
    /// It plays.
    Playing(Opened),
    /// There is none: speech is lost.
    Absent,
}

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

/// A synthesizer as it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningSynth {
    /// The synthesizer.
    pub synthesizer: SynthId,
    /// Its settings, in display order.
    pub settings: Vec<SettingDescriptor>,
    /// The value of each.
    pub values: Values,
}

/// Why a synthesizer did not start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unstarted {
    /// The synthesizer.
    pub synthesizer: SynthId,
    /// What it was doing.
    pub step: String,
    /// What went wrong.
    pub why: String,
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

/// A message to a host. [`hosting`](crate::hosting) has today's, keyed by the
/// utterance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToHost {
    /// Speak this part. The host answers with its audio and marks, then
    /// [`FromHost::Done`] or [`FromHost::Failed`].
    Speak {
        /// The part.
        generation: OutputGeneration,
        /// What it says, each sound the mark of its place.
        sequence: SpeechSequence,
    },
    /// Stop speaking this part, which still ends as it would.
    Cancel(OutputGeneration),
    /// Change a setting. The host answers with
    /// [`FromHost::SettingApplied`].
    SetSetting {
        /// The setting.
        id: SettingId,
        /// Its new value.
        value: SettingValue,
    },
}

/// What a host's synthesizer is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDescription {
    /// Its settings, in display order.
    pub settings: Vec<SettingDescriptor>,
    /// Their values.
    pub values: Values,
}

/// A host's message as the reducer takes it: audio by its measure alone, its
/// samples staying with the reducer's shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromHost {
    /// The synthesizer started; the first message a host sends.
    Ready(HostDescription),
    /// The synthesizer could not start.
    Unavailable(String),
    /// Sent just before a part's first audio.
    FirstAudio(OutputGeneration, HostTiming),
    /// Audio of a part.
    Pcm(OutputGeneration, Chunk),
    /// A part's audio sent so far reaches this mark.
    Mark(OutputGeneration, IndexMark),
    /// A part's synthesis ended, completely or because it was cancelled.
    Done(OutputGeneration),
    /// A part's synthesis failed.
    Failed(OutputGeneration, String),
    /// The answer to [`ToHost::SetSetting`].
    SettingApplied {
        /// Why it was refused, if it was.
        refused: Option<String>,
        /// Every value the host now runs.
        values: Values,
    },
}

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

/// A record of the audio thread's lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    /// A part that comes next, converted for `epoch`.
    Register {
        /// The part.
        generation: OutputGeneration,
        /// The device's stretch.
        epoch: Epoch,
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
