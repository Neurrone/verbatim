//! The speech reducer's lane: the parts it hands on, their audio, marks and
//! sounds, and what of it all the audio thread drops.
//!
//! The lane never answers and never waits. What the audio thread did comes
//! back only as [`Played`] events, by which the reducer counts what is out and
//! so never fills the ring. A [`Room`](RoomNumber) is given back once for each
//! asked: when all before it has played, or at once where its part is dropped
//! or lost.
//!
//! Limit: where the ring to the delivery thread is full just as an open fails,
//! which takes a delivery thread that has stalled, the ends of parts that had
//! played and were not yet told are lost with the rest: those parts are told
//! within [`Played::Lost`], and their utterances end as failed.
//!
//! Limit: a part all of whose audio has played, but whose finish or last mark is
//! taken only after the stream closed, wants to play still, and is lost if the
//! next open fails.

use std::num::{NonZeroU32, NonZeroU64};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use verbatim_model::{SpeechMark, UtteranceId};

use super::lane::Ring;
use super::records::{BLOCK, Block, Framing, NewVoice, Record};
use super::{Shared, source_capacity};
use crate::convert::Converter;
use crate::{AudioError, MIX, PcmFormat, Sound};

/// The records the lane's ring holds. What fills it has miscounted.
pub const RING: u32 = 1_024;

/// How many frames of [`MIX`] a record holds.
#[expect(
    clippy::as_conversions,
    reason = "neither is cut, and `From` cannot be used in a constant"
)]
const RECORD_FRAMES: NonZeroU64 =
    NonZeroU64::new(BLOCK as u64 / MIX.channels.get() as u64).unwrap();

/// How many records `frames` frames at `rate` are once converted to [`MIX`], one more
/// than they fill. A converter holds some frames back until a later push or the part's
/// end, so a push can bring a few records more than its own count. Over a part the
/// count is never too low.
#[must_use]
pub fn records_of(frames: u32, rate: NonZeroU32) -> u64 {
    u64::from(frames)
        .saturating_mul(u64::from(MIX.sample_rate.get()))
        .div_ceil(u64::from(rate.get()))
        .div_ceil(RECORD_FRAMES.get())
        .saturating_add(1)
}

/// The number each part of an utterance gets as it is handed on, never
/// reused: 32 bits, so that a range of them fits one atomic value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct OutputGeneration(pub u32);

impl OutputGeneration {
    /// The one after it. The last is given again: a run would take years at
    /// a hundred parts a second to reach it.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// The number of a room asked back, never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RoomNumber(pub u64);

/// What the audio thread did, each with the time of the pass that did it, on
/// the clock `At`: the mixer's is [`Instant`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Played<At = Instant> {
    /// The device took a part's first frame: of its audio, or of its sounds where
    /// it has none.
    Started {
        /// The part.
        generation: OutputGeneration,
        /// When: the time of the pass that saw it, or that at which the device's
        /// clock passed the frame, where the pass came only after.
        at: At,
        /// Whether the device's clock is to report the frame too.
        clocked: bool,
    },
    /// The device's clock passed a part's first frame.
    Heard {
        /// The part.
        generation: OutputGeneration,
        /// When; none where its time could not be placed on the clock.
        at: Option<At>,
    },
    /// Playback reached a mark.
    Mark {
        /// The part.
        generation: OutputGeneration,
        /// The mark.
        mark: SpeechMark,
        /// When.
        at: At,
    },
    /// A part played to its end, by the rule of [`PartLane::sound`].
    Finished {
        /// The part.
        generation: OutputGeneration,
        /// When.
        at: At,
    },
    /// Everything before this record has played, was dropped or is lost.
    Room(RoomNumber),
    /// A sound outside an utterance, the exit's, played to its end.
    SoundEnded(UtteranceId),
    /// No stream could be opened to play it, or another output device was chosen:
    /// everything given up to the part `through` is lost, and nothing more of it plays.
    Lost {
        /// The newest part lost.
        through: OutputGeneration,
    },
}

/// Receives what the audio thread did with a source's parts. Called on the
/// mixer's delivery thread, which owns it, so it must be quick and must not call
/// back into the mixer.
pub type PlayedListener = Box<dyn FnMut(Played) + Send>;

/// Why a lane did not take what it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotPushed {
    /// The lane is full: where it is the speech source's, what is out was
    /// miscounted.
    Full,
    /// The mixer has stopped.
    Stopped,
    /// It cannot be converted to the mixer's format, for this reason.
    Unconvertible(String),
}

impl std::fmt::Display for NotPushed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Full => "the mixer's lane is full",
            Self::Stopped => "the mixer has stopped",
            Self::Unconvertible(why) => why,
        })
    }
}

impl From<AudioError> for NotPushed {
    fn from(error: AudioError) -> Self {
        Self::Unconvertible(error.to_string())
    }
}

/// The reducer's lane to the speech source. Everything pushed is of the part
/// registered last. Audio is converted to the mixer's format on the caller's
/// thread.
pub struct PartLane {
    pub(super) lane: Ring<Record>,
    /// The converter the last audio took. What a part cut short left in it is
    /// let go of as the next is registered.
    pub(super) converter: Option<Converter>,
    /// The frames being pushed, converted.
    pub(super) converted: Vec<f32>,
}

impl PartLane {
    fn push(&mut self, record: Record) -> Result<(), NotPushed> {
        self.lane.push(record)
    }

    /// Registers the part `generation`, which comes next.
    ///
    /// # Errors
    ///
    /// [`NotPushed`], as every method here.
    pub fn register(&mut self, generation: OutputGeneration) -> Result<(), NotPushed> {
        if let Some(converter) = &mut self.converter {
            converter.finish(&mut Vec::new());
        }
        self.push(Record::Register(generation))
    }

    /// Pushes `samples` of `generation`, interleaved in `format`.
    ///
    /// # Errors
    ///
    /// [`NotPushed`].
    pub fn frames(
        &mut self,
        generation: OutputGeneration,
        format: PcmFormat,
        samples: &[i16],
    ) -> Result<(), NotPushed> {
        let mut converter = match self.converter.take() {
            Some(converter) if converter.source() == format => converter,
            Some(_) | None => Converter::new(format, self.lane.shared.format)?,
        };
        let mut frames = std::mem::take(&mut self.converted);
        frames.clear();
        converter.push(samples, &mut frames);
        self.converter = Some(converter);
        let pushed = self
            .blocks(generation, &frames)
            .and_then(|blocks| self.lane.push_all(blocks));
        self.converted = frames;
        pushed
    }

    /// The records of `frames`, converted, a block to each. A block is never more
    /// than half of what the source may hold, so that each finds room there.
    fn blocks<'a>(
        &self,
        part: OutputGeneration,
        mut frames: &'a [f32],
    ) -> Result<impl Iterator<Item = Record> + use<'a>, NotPushed> {
        let format = self.lane.shared.format;
        let framing = Framing::of(format.channels).ok_or_else(|| {
            NotPushed::Unconvertible(format!("{} channels do not fit a record", format.channels))
        })?;
        let most = usize::try_from(source_capacity(format) / 2).unwrap_or(usize::MAX);
        let most = most.max(1).saturating_mul(framing.channels().get());
        Ok(std::iter::from_fn(move || {
            let (piece, _) = frames.split_at(most.min(frames.len()));
            let (block, _) = Block::fill(piece, framing);
            let taken = block.samples().len();
            frames = frames.get(taken..).unwrap_or_default();
            // None is left, or a partial frame, which a converter never gives.
            (taken > 0).then_some(Record::Frames { part, block })
        }))
    }

    /// Places `mark` at the end of `generation`'s audio so far. A few frames
    /// may still be in the converter, so it is told up to a few milliseconds
    /// early.
    ///
    /// # Errors
    ///
    /// [`NotPushed`].
    pub fn mark(
        &mut self,
        generation: OutputGeneration,
        mark: SpeechMark,
    ) -> Result<(), NotPushed> {
        let part = generation;
        self.push(Record::Mark { part, mark })
    }

    /// Places `sound` there, at `gain`: it starts as playback reaches the
    /// place, plays on over what follows, and is dropped with its part. It does
    /// not delay the end of a part with audio of its own. A part with none begins
    /// and ends with its sounds, or ends as a later part begins over them.
    ///
    /// # Errors
    ///
    /// [`NotPushed`]: one that cannot be converted is not played, and the lane
    /// goes on.
    pub fn sound(
        &mut self,
        generation: OutputGeneration,
        sound: &Sound,
        gain: f32,
    ) -> Result<(), NotPushed> {
        let frames = sound.frames_for(self.lane.shared.format)?;
        let voice = NewVoice { frames, gain };
        let part = generation;
        self.push(Record::Sound { part, voice })
    }

    /// The part `generation` has no more.
    ///
    /// # Errors
    ///
    /// [`NotPushed`].
    pub fn finish(&mut self, generation: OutputGeneration) -> Result<(), NotPushed> {
        let mut tail = Vec::new();
        if let Some(converter) = &mut self.converter {
            converter.finish(&mut tail);
        }
        let blocks = self.blocks(generation, &tail)?;
        let finish = Record::Finish { part: generation };
        self.lane.push_all(blocks.chain([finish]))
    }

    /// Asks `room` back once all pushed so far has played, or its part is
    /// dropped or lost.
    ///
    /// # Errors
    ///
    /// [`NotPushed`].
    pub fn room(&mut self, room: RoomNumber) -> Result<(), NotPushed> {
        self.push(Record::Room(room))
    }
}

/// What the audio thread drops of a source's parts, and whether it holds them.
#[derive(Default)]
pub(crate) struct Controls {
    lowest: AtomicU32,
    /// The dropped range, `from` in the high half: both ends change at once.
    dropped: AtomicU64,
    paused: AtomicBool,
}

/// The controls as a pass read them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    pub(crate) paused: bool,
    pub(crate) dropped: Range<OutputGeneration>,
    pub(crate) lowest: OutputGeneration,
}

impl Controls {
    /// Reads them in the order opposite to their writing, so a pass that sees
    /// speech resumed, or the range replaced, also sees what was raised before.
    pub(crate) fn read(&self) -> Read {
        let paused = self.paused.load(Ordering::Acquire);
        let both = self.dropped.load(Ordering::Acquire).to_be_bytes();
        let [from @ .., _, _, _, _] = both;
        let [_, _, _, _, to @ ..] = both;
        let from = OutputGeneration(u32::from_be_bytes(from));
        let to = OutputGeneration(u32::from_be_bytes(to));
        let lowest = OutputGeneration(self.lowest.load(Ordering::Acquire));
        Read {
            paused,
            dropped: from..to,
            lowest,
        }
    }
}

/// The reducer's controls of its parts. Each is one store and a wake, and the
/// audio thread carries it out in its next pass. Within a step the lowest live
/// generation is stored first, then the range, then the pause.
pub struct PartControl {
    pub(super) shared: Arc<Shared>,
    pub(super) controls: Arc<Controls>,
}

impl PartControl {
    /// Drops every part below `lowest`.
    pub fn lowest(&self, lowest: OutputGeneration) {
        self.controls.lowest.store(lowest.0, Ordering::Release);
        (self.shared.waker)();
    }

    /// Drops every part in `range`, in place of the range before.
    pub fn dropped(&self, range: &Range<OutputGeneration>) {
        let both = u64::from(range.start.0) << 32 | u64::from(range.end.0);
        self.controls.dropped.store(both, Ordering::Release);
        (self.shared.waker)();
    }

    /// Holds the parts where they are, or lets them go on. What the device had
    /// queued is taken back, so a pause is heard at once.
    pub fn pause(&self, paused: bool) {
        self.controls.paused.store(paused, Ordering::Release);
        (self.shared.waker)();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use rtrb::RingBuffer;

    use super::*;
    use crate::Waker;

    fn shared(waker: Waker) -> Arc<Shared> {
        Arc::new(Shared {
            waker,
            shutdown: AtomicBool::new(false),
            format: MIX,
            underruns: AtomicU64::new(0),
        })
    }

    /// The audio thread is woken once for the records pushed together, after the last
    /// that went, so none waits unseen: with a ring of three, by three and by four.
    #[test]
    fn the_wake_follows_the_last_record_that_went() {
        let (records, mut ring) = RingBuffer::new(3);
        let found = Arc::new(Mutex::new(Vec::new()));
        let wakes = Arc::clone(&found);
        let ring = Mutex::new(move || {
            let waiting = ring.slots();
            while ring.pop().is_ok() {}
            waiting
        });
        let waker: Waker = Arc::new(move || wakes.lock().unwrap().push((ring.lock().unwrap())()));
        let mut lane = Ring {
            shared: shared(waker.clone()),
            waker,
            records,
        };
        let mut push = |rooms| lane.push_all((0..rooms).map(|room| Record::Room(RoomNumber(room))));
        assert!(matches!(push(3), Ok(())));
        assert!(matches!(push(4), Err(NotPushed::Full)));
        assert_eq!(*found.lock().unwrap(), [3, 3]);
    }

    /// Both ends of the dropped range survive their one atomic value, the
    /// largest among them, and none is dropped at the start.
    #[test]
    fn the_dropped_range_is_read_as_it_was_written() {
        let controls = Arc::new(Controls::default());
        assert!(controls.read().dropped.is_empty());
        let control = PartControl {
            shared: shared(Arc::new(|| {})),
            controls: Arc::clone(&controls),
        };
        for range in [3..9, 0..1, 7..u32::MAX] {
            let range = OutputGeneration(range.start)..OutputGeneration(range.end);
            control.dropped(&range);
            assert_eq!(controls.read().dropped, range);
        }
    }
    /// The lane never pushes more records than are counted, by which the reducer keeps
    /// from overfilling the ring. Of the mixer's own format, of which no frame is held
    /// back, it pushes one fewer, and all that it was given.
    #[test]
    fn the_lane_pushes_no_more_records_than_are_counted() {
        let resampled = [22_050, 16_000].map(|rate| PcmFormat::parse(rate, 1).unwrap());
        for format in [MIX].into_iter().chain(resampled) {
            let (records, mut ring) = RingBuffer::new(1_024);
            let waker: Waker = Arc::new(|| {});
            let mut lane = PartLane {
                lane: Ring {
                    shared: shared(waker.clone()),
                    waker,
                    records,
                },
                converter: None,
                converted: Vec::new(),
            };
            let mut taken = || {
                let blocks = std::iter::from_fn(|| ring.pop().ok());
                blocks.fold((0, 0), |(records, samples), record| match record {
                    Record::Frames { block, .. } => (records + 1, samples + block.samples().len()),
                    _ => (records, samples),
                })
            };
            let part = OutputGeneration(1);
            let (mut counted, mut pushed) = (0, 0);
            for frames in [0, 1, 239, 240, 241, 480, 48_000] {
                let channels = u32::from(format.channels.get());
                let samples = usize::try_from(frames * channels).unwrap();
                lane.frames(part, format, &vec![1_000; samples]).unwrap();
                let (records, taken) = taken();
                let count = records_of(frames, format.sample_rate);
                if format == MIX {
                    assert_eq!((records + 1, taken), (count, samples), "{frames} frames");
                }
                counted += count;
                pushed += records;
                assert!(pushed <= counted, "{format:?}, {frames} frames: {pushed}");
            }
            lane.finish(part).unwrap();
            pushed += taken().0;
            assert!(pushed <= counted, "{format:?}: {pushed} of {counted}");
        }
    }
}
