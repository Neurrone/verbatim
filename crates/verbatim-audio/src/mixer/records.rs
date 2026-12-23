//! What crosses into and out of the audio thread: the records a lane
//! carries in, and the records the outbound ring carries out to the
//! delivery thread.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Instant;

use verbatim_model::{SpeechMark, TraceId, UtteranceId};

use crate::PlaybackEvent;
use crate::numbers::count_u64;
use crate::sound::Recorded;

/// One request from a producing thread, in its lane, in the order made.
#[expect(
    clippy::large_enum_variant,
    reason = "a block of frames travels by value, so the audio thread has nothing to free; the lane's ring is allocated once"
)]
pub(crate) enum Record {
    /// An utterance that will be written next, registered under the
    /// source's cancel generation the queue thread gave it.
    Register {
        utterance: UtteranceId,
        trace_id: TraceId,
        generation: u64,
    },
    /// A block of `utterance`'s frames in the device format of format
    /// generation `format`.
    Frames {
        utterance: UtteranceId,
        format: u64,
        block: Block,
    },
    /// An index mark at the current end of `utterance`'s audio.
    Mark {
        utterance: UtteranceId,
        mark: SpeechMark,
    },
    /// A sound placed at the current end of `utterance`'s audio.
    Sound {
        utterance: UtteranceId,
        voice: NewVoice,
    },
    /// A sound played at once.
    Play { voice: NewVoice },
    /// A sound played at once as the utterance `utterance`, which ends when
    /// the sound has played to its end: an event's sound, the exit's among them.
    PlayToEnd {
        utterance: UtteranceId,
        trace_id: TraceId,
        voice: NewVoice,
    },
    /// `utterance` has written all its audio.
    Finish { utterance: UtteranceId },
    /// `utterance` failed, for `reason`.
    Fail {
        utterance: UtteranceId,
        reason: String,
    },
}

/// Samples a block holds: 10 ms of a 48 kHz mono voice. A device format
/// whose one frame is larger fails the utterance written for it
/// ([`Framing::of`]); every format the reserve accepts at a real rate
/// fits.
pub(crate) const BLOCK: usize = 480;

/// Frames carried inside their record, so a record cannot name samples
/// that are not there: whole frames, at most [`BLOCK`] samples of them.
pub(crate) struct Block {
    samples: [f32; BLOCK],
    len: BlockLen,
}

/// How much of a block is filled, as [`Block::fill`] counted it.
#[derive(Clone, Copy)]
pub(crate) struct BlockLen {
    samples: usize,
    frames: u64,
}

/// How a lane cuts frames into blocks: frames of `channels` samples,
/// `frames` of them to a block. Made only by [`Framing::of`], so a block
/// always holds at least one frame.
#[derive(Clone, Copy)]
pub(crate) struct Framing {
    channels: NonZeroUsize,
    frames: NonZeroUsize,
}

impl Framing {
    /// The framing of `channels` channels, or `None` when there are none or
    /// one frame is larger than a block.
    pub(crate) fn of(channels: u16) -> Option<Self> {
        let channels = NonZeroUsize::new(usize::from(channels))?;
        let frames = NonZeroUsize::new(BLOCK / channels)?;
        Some(Self { channels, frames })
    }

    pub(crate) fn channels(self) -> NonZeroUsize {
        self.channels
    }

    /// Frames a block holds.
    pub(crate) fn block_frames(self) -> NonZeroUsize {
        self.frames
    }
}

impl Block {
    /// A block of as many whole frames from the front of `from` as it
    /// holds, with what is left of `from`. A partial frame at the end of
    /// `from` is never taken.
    pub(crate) fn fill(from: &[f32], framing: Framing) -> (Self, &[f32]) {
        let frames = (from.len() / framing.channels).min(framing.frames.get());
        let count = frames.saturating_mul(framing.channels.get());
        // `frames` whole frames are within `from`.
        let (taken, rest) = from.split_at(count);
        let mut samples = [0.0; BLOCK];
        for (sample, taken) in samples.iter_mut().zip(taken) {
            *sample = *taken;
        }
        let block = Self {
            samples,
            len: BlockLen {
                samples: taken.len(),
                frames: count_u64(frames),
            },
        };
        (block, rest)
    }

    /// The block's frames, interleaved.
    #[expect(
        clippy::indexing_slicing,
        reason = "`len.samples` is at most `BLOCK`: `fill` takes no more than a block holds"
    )]
    pub(crate) fn samples(&self) -> &[f32] {
        &self.samples[..self.len.samples]
    }

    /// How many frames the block holds.
    pub(crate) fn frames(&self) -> u64 {
        self.len.frames
    }
}

/// A sound to play.
pub(crate) struct NewVoice {
    pub(crate) sound: VoiceSound,
    pub(crate) gain: f32,
}

/// The frames of a sound to play.
pub(crate) enum VoiceSound {
    /// Converted on the producer's thread for the device format of format
    /// generation `format`.
    Converted { frames: Arc<[f32]>, format: u64 },
    /// As it was recorded: asked for before any device had opened, and
    /// converted once one has, on the audio thread's recovery path.
    Recorded(Recorded),
}

impl NewVoice {
    /// Whether it can play in the device format of format generation
    /// `generation`.
    pub(crate) fn current(&self, generation: u64) -> bool {
        match &self.sound {
            VoiceSound::Converted { format, .. } => *format == generation,
            VoiceSound::Recorded(_) => true,
        }
    }
}

/// Why an utterance failed, for want of a device to play it on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unplayable {
    /// Its frames were converted for a device format no longer in use.
    FormatChanged,
    /// No device can play.
    NoDevice,
}

impl Unplayable {
    /// The reason its ending gives.
    pub(crate) const fn why(self) -> &'static str {
        match self {
            Self::FormatChanged => "the audio device changed format",
            Self::NoDevice => NO_DEVICE,
        }
    }
}

/// Why nothing plays while no device can.
pub(crate) const NO_DEVICE: &str = "no audio device can play";

/// What the audio thread hands the delivery thread: a report, or memory it
/// is done with, which the delivery thread frees so the audio thread never
/// does.
pub(crate) enum Outbound {
    /// A playback event of source `source`, with the time the audio thread
    /// read in the pass that reported it.
    Event {
        source: usize,
        event: PlaybackEvent,
        at: Instant,
    },
    /// Utterance `utterance` of source `source` failed for `why`; the delivery
    /// thread reports it ended, writing the reason.
    Unplayable {
        source: usize,
        why: Unplayable,
        utterance: UtteranceId,
        trace_id: TraceId,
        at: Instant,
    },
    /// The device ran dry in the middle of an utterance; the count so far.
    Underrun(u64),
    /// A voice's sound, done with.
    Sound(VoiceSound),
    /// A failure's reason, for an utterance already ended.
    Reason(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames are cut into blocks of whole frames, as many as a block
    /// holds, and the rest is given back to cut next.
    #[test]
    fn a_block_takes_whole_frames_up_to_its_size_and_gives_back_the_rest() {
        let framing = Framing::of(3).unwrap();
        assert_eq!(framing.block_frames().get(), 160);
        let frames: Vec<f32> = (0..1_000_u16).map(f32::from).collect();

        let (block, rest) = Block::fill(&frames, framing);
        assert_eq!(block.frames(), 160);
        assert_eq!(block.samples(), &frames[..480]);
        assert_eq!(rest, &frames[480..]);

        let (block, rest) = Block::fill(rest, framing);
        assert_eq!(block.samples(), &frames[480..960]);
        // Forty samples are thirteen whole frames and one sample over,
        // which stays behind.
        let (block, rest) = Block::fill(rest, framing);
        assert_eq!(block.frames(), 13);
        assert_eq!(block.samples(), &frames[960..999]);
        assert_eq!(rest, &frames[999..]);
    }

    /// A format with no channels, or whose one frame is larger than a
    /// block, has no framing, so a block always has room for a frame.
    #[test]
    fn a_frame_larger_than_a_block_has_no_framing() {
        assert!(Framing::of(0).is_none());
        assert_eq!(Framing::of(480).unwrap().block_frames().get(), 1);
        assert!(Framing::of(481).is_none());
    }
}
