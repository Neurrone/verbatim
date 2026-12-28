//! The audio thread's store: each source's frames, pending events,
//! parts and voices, allocated before the audio thread starts and
//! never grown on it.
//! The audio thread takes a record from a lane only when the store has
//! room for it (`run.rs`, `admits`), and nothing here allocates or
//! frees: memory the store is done with leaves through the outbound ring.
//!
//! Positions. Each source numbers its frames from zero as they arrive
//! (source positions); the mixer numbers the frames it writes to the device
//! (mix positions). When the mixer takes frames from a source it records a
//! segment saying which source positions went to which mix positions. The
//! device reports how many of the written frames are still queued, so the
//! number played is the number written minus the number queued, and a
//! source position has been heard once its mix position has been played.
//!
//! Retention. A source keeps its frames until they have played, not merely
//! until they were written to the device. So when the device's queue must
//! be discarded (a cut, a pause, a device that failed or asks
//! to be reopened) the mixer rewinds to what was played and mixes the other
//! sources again from there, and nothing they had queued is lost.

mod mixing;
mod parts;
mod playing;
mod writing;

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Instant;

use verbatim_model::{SpeechMark, UtteranceId};

use self::parts::Live;
pub(crate) use self::playing::{ClockAt, PassClock};
use super::part_lane::{OutputGeneration, RoomNumber};
use super::records::SoundEnd;
use crate::PcmFormat;
use crate::numbers::count_u64;

/// Parts a source tracks at once.
pub(crate) const TRACKED: usize = 64;

/// Pending events a source takes records for.
pub(crate) const EVENTS: usize = 1_024;

/// Voices a source mixes at once.
pub(crate) const VOICES: usize = 64;

/// Unplayed mixed runs a source keeps track of; a source that has this
/// many is not mixed until some have played.
const SEGMENTS: usize = 1_024;

/// How much audio a source that takes frames reserves room for: its capacity
/// ([`CAPACITY_MS`](super::CAPACITY_MS)) and one device period of 10 ms, so a
/// source at its bound still has room for the frames a pass takes before it lets
/// played ones go.
const RESERVE_MS: u32 = super::CAPACITY_MS + 10;

/// What is to be told once playback has reached a place in a part.
pub(crate) struct Pending {
    position: u64,
    part: OutputGeneration,
    kind: Kind,
}

pub(crate) enum Kind {
    /// Fires when the first frame of the part has played, on an open stream: of
    /// its audio, or of its sounds where it has none
    /// ([`SourceState::has_begun`]).
    Start,
    /// Fires when all of the part before the place has played, on an open stream
    /// ([`SourceState::is_over`]).
    Mark(SpeechMark, Behind),
    /// The same.
    End(Behind),
    /// Fires when every frame before the position has played, on an open
    /// stream, or once its part has ended.
    Room(RoomNumber),
}

/// What of its part stands before a mark or an end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Behind {
    /// Audio, or nothing: what stands before has played once its frames have.
    Frames,
    /// A sound, and no audio.
    Sounds,
}

/// What a part has had so far that is heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    Nothing,
    /// Sounds alone. They are the part's audio unless frames follow, which they
    /// are then mixed over.
    Sounds,
    /// Audio of its own, whatever sounds are mixed over it.
    Audio,
}

/// One part registered and not yet ended.
struct Tracked {
    part: OutputGeneration,
    /// Source position of its first frame.
    start: u64,
    /// Still accepting frames.
    writing: bool,
    /// Its start event is queued with the first of it.
    holds: Holds,
}

/// Source positions `source_start..source_start + len` were written to the
/// device at mix positions `mix_start..mix_start + len`.
#[derive(Clone, Copy, Debug)]
struct Segment {
    source_start: u64,
    mix_start: u64,
    len: u64,
}

/// Whose a sound is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    /// A part's, ended with it.
    Part(OutputGeneration),
    /// A sound of its own, played at once, whose end is told.
    Sound(UtteranceId),
}

/// A sound mixed over a source's audio.
struct Voice {
    owner: Owner,
    /// The source position it starts at.
    trigger: u64,
    /// Interleaved frames in the mixer's format.
    frames: Arc<[f32]>,
    gain: f32,
    state: VoiceState,
}

impl Voice {
    /// Is done with it, `ended` taking the end of one whose end is told.
    fn retire(&mut self, how: SoundEnd, ended: &mut VecDeque<(UtteranceId, SoundEnd)>) {
        if self.state == VoiceState::Retired {
            return;
        }
        self.state = VoiceState::Retired;
        if let Owner::Sound(sound) = self.owner {
            ended.push_back((sound, how));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoiceState {
    /// Waiting for the source's audio to reach its start.
    Waiting,
    /// Started and partly heard, then rewound: it goes on from frame
    /// `heard` at the next frames mixed.
    Resume { heard: u64 },
    /// Playing: frame `n` of it is at mix position `start + n`.
    Playing { start: u64 },
    /// Done with, waiting for room in the outbound ring to leave.
    Retired,
}

/// One source's state, owned by the audio thread.
pub(crate) struct SourceState {
    /// Channels per frame of the mixer's format.
    channels: usize,
    /// The samples this source may hold: [`RESERVE_MS`] of them for a source
    /// that takes frames, none for one that only plays sounds.
    sample_room: usize,
    /// Interleaved frames from `data_start` onward.
    data: VecDeque<f32>,
    data_start: u64,
    /// Position after the last frame written.
    write_end: u64,
    /// Position after the last frame mixed.
    mixed_end: u64,
    /// Mixed frames not yet played, oldest first.
    segments: VecDeque<Segment>,
    events: VecDeque<Pending>,
    tracked: Vec<Tracked>,
    /// Held where it is: none of its frames are mixed.
    pub(crate) paused: bool,
    /// Resumed from a pause, and not mixed from since: the device running
    /// dry meanwhile was the pause, not an underrun.
    resumed: bool,
    /// Sounds mixed over the source's audio, until they have played.
    voices: Vec<Voice>,
    /// Sounds that ended, to be told.
    ended: VecDeque<(UtteranceId, SoundEnd)>,
    /// Which of the reducer's parts are live.
    live: Live,
    /// Rooms of parts dropped or lost, to be told.
    returned: VecDeque<RoomNumber>,
    /// The parts whose start has played, with the mix position of their
    /// first frame and the time their start was told at, until the device's clock
    /// passes it.
    awaiting_clock: Vec<(OutputGeneration, u64, Instant)>,
}

impl SourceState {
    /// A source of a mixer that renders `format`, with room for
    /// [`RESERVE_MS`] of it when `takes_frames`, allocated now, before the audio
    /// thread starts.
    pub(crate) fn new(takes_frames: bool, format: PcmFormat) -> Self {
        let channels = usize::from(format.channels.get());
        let frames = format.sample_rate.get().saturating_mul(RESERVE_MS) / 1_000;
        let sample_room = if takes_frames {
            usize::try_from(frames)
                .unwrap_or(usize::MAX)
                .saturating_mul(channels)
        } else {
            0
        };
        Self {
            channels,
            sample_room,
            data: VecDeque::with_capacity(sample_room),
            data_start: 0,
            write_end: 0,
            mixed_end: 0,
            segments: VecDeque::with_capacity(SEGMENTS),
            events: VecDeque::with_capacity(EVENTS),
            tracked: Vec::with_capacity(TRACKED),
            paused: false,
            resumed: false,
            voices: Vec::with_capacity(VOICES),
            // Every voice may end while as many ends wait.
            ended: VecDeque::with_capacity(VOICES * 2),
            awaiting_clock: Vec::with_capacity(TRACKED),
            live: Live::new(),
            returned: VecDeque::with_capacity(if takes_frames { EVENTS } else { 0 }),
        }
    }

    /// The lowest live part, which a recorded pass shows: 0 for a source of
    /// sounds.
    pub(crate) fn lowest(&self) -> OutputGeneration {
        self.live.lowest
    }

    /// Whether it wants to play: it is not paused, and holds a part or a
    /// sound. A part does from its registering, so that a stream opens
    /// beside its synthesis.
    pub(crate) fn wants_to_play(&self) -> bool {
        !self.paused
            && (!self.tracked.is_empty()
                || self
                    .voices
                    .iter()
                    .any(|voice| voice.state != VoiceState::Retired))
    }

    /// Whether the store has room for what a record of each kind adds.
    pub(crate) fn admits_register(&self) -> bool {
        self.tracked.len() < TRACKED && self.events.len() < EVENTS
    }

    /// Whether `samples` more samples fit, with the start event they may
    /// add.
    pub(crate) fn admits_frames(&self, samples: usize) -> bool {
        self.data.len().saturating_add(samples) <= self.sample_room && self.events.len() < EVENTS
    }

    pub(crate) fn admits_event(&self) -> bool {
        self.events.len() < EVENTS
    }

    fn admits_voice(&self) -> bool {
        self.voices.len() < VOICES
    }

    /// Whether a part's sound fits, with the start event it may add.
    pub(crate) fn admits_sound(&self) -> bool {
        self.admits_voice() && self.admits_event()
    }

    /// Whether a sound whose end is told fits, with that end.
    pub(crate) fn admits_play(&self) -> bool {
        self.admits_voice() && self.ended.len() < VOICES
    }
}

/// A voice's length in frames of `channels` channels.
fn voice_len(voice: &Voice, channels: usize) -> u64 {
    voice_len_of(voice.frames.len(), channels)
}

/// The frames in `samples` samples of `channels` channels.
fn voice_len_of(samples: usize, channels: usize) -> u64 {
    count_u64(samples / NonZeroUsize::new(channels).unwrap_or(NonZeroUsize::MIN))
}
