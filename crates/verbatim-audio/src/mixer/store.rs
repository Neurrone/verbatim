//! The audio thread's store: each source's frames, pending events,
//! utterances and voices, allocated before the audio thread starts and
//! never grown on it.
//! The audio thread takes a record from a lane only when the store has
//! room for it ([`SourceState::admits`](SourceState::admits)), and nothing here allocates or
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
//! be discarded (a cancel, a pause, a failure, a device that failed or asks
//! to be reopened) the mixer rewinds to what was played and mixes the other
//! sources again from there, and nothing they had queued is lost.

mod mixing;
mod parts;
mod playing;
mod writing;

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::Arc;

use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

use self::parts::Live;
use super::part_lane::{OutputGeneration, RoomNumber};
use super::records::Key;
use crate::PcmFormat;
use crate::numbers::count_u64;

/// Utterances a source tracks at once.
pub(crate) const TRACKED: usize = 64;

/// Pending events a source takes records for; it holds up to [`TRACKED`]
/// more, for the endings a cancel or a failure adds at once.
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

/// Whose audio it is, with what its events say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Utterance(UtteranceId, TraceId),
    Part(OutputGeneration),
}

impl Owner {
    fn key(self) -> Key {
        match self {
            Self::Utterance(utterance, _) => Key::Utterance(utterance),
            Self::Part(part) => Key::Part(part),
        }
    }
}

/// One frame of one source's pending events.
pub(crate) struct Pending {
    position: u64,
    owner: Owner,
    kind: Kind,
}

pub(crate) enum Kind {
    /// Fires when the frame at the position has played.
    Start,
    /// Fires when every frame before the position has played, on an open
    /// stream.
    Mark(SpeechMark),
    /// Fires when every frame before the position has played, on an open
    /// stream.
    End,
    /// Fires when every frame before the position has played, on an open
    /// stream, or once its part has ended.
    Room(RoomNumber),
    /// Fires at once: an ending a cancel, a failure or a sound's end made.
    Ended(UtteranceEnding),
    /// Fires at once: the utterance was lost for want of a device to play it
    /// on. The delivery thread writes the reason, so the audio thread
    /// allocates nothing for it.
    Unplayable,
}

/// One utterance or part registered and not yet ended.
struct Tracked {
    owner: Owner,
    /// The cancel generation it was registered under: 0 for a part, which
    /// [`Live`] judges.
    generation: u64,
    /// Source position of its first frame.
    start: u64,
    /// Still accepting frames.
    writing: bool,
    /// Its start event has been queued.
    started: bool,
}

/// Source positions `source_start..source_start + len` were written to the
/// device at mix positions `mix_start..mix_start + len`.
#[derive(Clone, Copy, Debug)]
struct Segment {
    source_start: u64,
    mix_start: u64,
    len: u64,
}

/// A sound mixed over a source's audio.
struct Voice {
    /// What it belongs to, ended with it; `None` for a sound played at once.
    key: Option<Key>,
    /// Its utterance ends when it has played to its end
    /// ([`Record::PlayToEnd`](super::records::Record::PlayToEnd)).
    ends: bool,
    /// The source position it starts at.
    trigger: u64,
    /// Interleaved frames in the mixer's format.
    frames: Arc<[f32]>,
    gain: f32,
    state: VoiceState,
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
    /// Which of the reducer's parts are live.
    live: Live,
    /// Rooms of parts dropped or lost, to be told.
    returned: VecDeque<RoomNumber>,
    /// What has a start that has played, with the mix position of their
    /// first frame, until the device's clock passes it.
    awaiting_clock: Vec<(Owner, u64)>,
    /// The source's cancel generation as this thread last read it.
    pub(crate) generation: u64,
    /// Frames of the source's lane let go of, played or discarded, in the
    /// lane's own count: what the producer compares its count with.
    released: u64,
    /// Frames were let go of since [`take_release`](Self::take_release)
    /// last published the count.
    released_now: bool,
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
            events: VecDeque::with_capacity(EVENTS + TRACKED + 1),
            tracked: Vec::with_capacity(TRACKED),
            paused: false,
            resumed: false,
            voices: Vec::with_capacity(VOICES),
            awaiting_clock: Vec::with_capacity(TRACKED),
            live: Live::new(),
            returned: VecDeque::with_capacity(if takes_frames { EVENTS } else { 0 }),
            generation: 0,
            released: 0,
            released_now: false,
        }
    }

    /// The generation a recorded pass shows: the cancel generation of a source
    /// of utterances, the lowest live part of one of parts, the other being 0.
    pub(crate) fn shown_generation(&self) -> u64 {
        self.generation.max(u64::from(self.live.lowest.0))
    }

    /// Whether it wants to play: it is not paused, and holds an utterance or a
    /// sound. An utterance does from its registering, so that a stream opens
    /// beside its synthesis.
    pub(crate) fn wants_to_play(&self) -> bool {
        !self.paused
            && (!self.tracked.is_empty()
                || self
                    .voices
                    .iter()
                    .any(|voice| voice.state != VoiceState::Retired))
    }

    /// Frames held, written and not yet played.
    pub(crate) fn held(&self) -> u64 {
        self.write_end.saturating_sub(self.data_start)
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

    pub(crate) fn admits_voice(&self) -> bool {
        self.voices.len() < VOICES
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
