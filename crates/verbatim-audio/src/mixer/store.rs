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
mod playing;
mod writing;

use std::collections::VecDeque;
use std::num::NonZeroUsize;

use super::records::{Unplayable, VoiceSound};
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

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

/// The largest device format the mixer accepts: 8 channels at 192 kHz.
const MAX_CHANNELS: usize = 8;
const MAX_RATE: usize = 192_000;

/// The margin a format must leave in the reserve beyond a source's
/// capacity: one device period of 10 ms, so a source at its bound still
/// has room for the frames a pass takes before it lets played ones go.
pub(crate) const MARGIN_MS: usize = 10;

/// The samples a source that takes frames reserves: its capacity, a 40 ms
/// device queue and 40 ms ahead, and the margin, at the largest format.
pub(crate) const SAMPLES: usize = MAX_RATE * (80 + MARGIN_MS) / 1_000 * MAX_CHANNELS;

/// One frame of one source's pending events.
pub(crate) struct Pending {
    position: u64,
    utterance: UtteranceId,
    trace_id: TraceId,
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
    /// Fires at once: an ending a cancel, a failure or a sound's end made.
    Ended(UtteranceEnding),
    /// Fires at once: the utterance failed for want of a device to play it
    /// on. The delivery thread writes the reason, so the audio thread
    /// allocates nothing for it.
    Unplayable(Unplayable),
}

/// One utterance registered and not yet ended.
struct Tracked {
    utterance: UtteranceId,
    trace_id: TraceId,
    /// The cancel generation it was registered under.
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
    /// The utterance it belongs to, ended with it; `None` for a sound
    /// played at once.
    utterance: Option<UtteranceId>,
    /// Its utterance ends when it has played to its end
    /// ([`Record::PlayToEnd`](super::records::Record::PlayToEnd)).
    ends: bool,
    /// The source position it starts at.
    trigger: u64,
    /// Interleaved device-format frames, or, until the device has opened, the
    /// sound as recorded, which only waits.
    sound: VoiceSound,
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
    /// Channels per frame of the device format the data is in.
    pub(crate) channels: usize,
    /// The samples this source may hold: [`SAMPLES`] for a source that
    /// takes frames, none for one that only plays sounds.
    sample_room: usize,
    /// Interleaved device-format frames from `data_start` onward.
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
    /// Utterances whose start has played, with the mix position of their
    /// first frame, until the device's clock passes it.
    awaiting_clock: Vec<(UtteranceId, TraceId, u64)>,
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
    /// A source with room for [`SAMPLES`] samples when `takes_frames`,
    /// allocated now, before the audio thread starts.
    pub(crate) fn new(takes_frames: bool) -> Self {
        let sample_room = if takes_frames { SAMPLES } else { 0 };
        Self {
            channels: 0,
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
            generation: 0,
            released: 0,
            released_now: false,
        }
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

/// A voice's length in frames of `channels` channels, once it is converted.
fn voice_len(voice: &Voice, channels: usize) -> Option<u64> {
    match &voice.sound {
        VoiceSound::Converted { frames, .. } => Some(voice_len_of(frames.len(), channels)),
        VoiceSound::Recorded(_) => None,
    }
}

/// The frames in `samples` samples of `channels` channels.
fn voice_len_of(samples: usize, channels: usize) -> u64 {
    count_u64(samples / NonZeroUsize::new(channels).unwrap_or(NonZeroUsize::MIN))
}
