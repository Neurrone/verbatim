//! The mixer (decision D17): one audio thread that sums every source into
//! the device and reports when each utterance and index mark is heard.
//!
//! The audio thread owns the mixer's state, and nothing outside it reads or
//! writes that state. Everything it takes in comes through queues built
//! before it starts: each producing thread has a lane of its own, a
//! single-producer, single-consumer ring of [records](records::Record),
//! which carry the synth thread's frames inside them ([`Lane`],
//! [`SpeechLane`]), whose push never waits; a cancel and a pause are counters the speech queue thread
//! sets ([`SourceControl`]). Everything it gives out leaves through one
//! outbound ring to a delivery thread, which runs the playback listeners,
//! logs, and frees what the audio thread is done with. The audio thread
//! takes no lock, waits only on the device, and allocates and frees nothing
//! but where the device opens or fails.
//!
//! The device. Its state is one value the audio thread owns, `state::State`:
//! opening, playing or absent. While it is opening, before the first open and
//! after a loss, everything waits: a producer with audio to write, a sound,
//! kept as recorded until there is a format to convert it to, and what the
//! sources held of the lost stream, which goes on where it stopped if the
//! device comes back in its format. That lasts until an open succeeds, the
//! system has no device, or the retry of a failed open fails too, one second
//! after the first that failed, however many are tried between. Meanwhile
//! nothing is told as reached, not even a mark with nothing unplayed before it;
//! only what a cancel cuts or a failure ends leaves. Then nothing
//! can play: everything held ends as failed, with no mark reached, so that
//! nothing seems heard that was not, and so does everything that comes, until a
//! notice or a retry opens a device ([`DeviceNotices`](crate::DeviceNotices)).
//! Silence never stands for the device. A device that opens and then fails
//! before it has played a frame and within a second counts as an open that
//! failed, so it is never opened again at once, over and over; one lost after it
//! was long idle is lost as any other. No thread but the audio thread waits
//! for an open: the mixer starts at once.
//!
//! Wakes are plain events. A producer sets the audio thread's wake event
//! after every push, and the speech queue thread after every cancel and
//! pause. The audio thread sets a source's room event after a pass that
//! let go of its frames and left at least half its room free, or that took
//! at least half its lane's records or took from it when it was full; the
//! synth thread waits on it in a loop when its source or its lane is full.
//! The room event is a level, so a wait that begins after it was set
//! returns at once. The audio thread sets the delivery thread's event after
//! a pass that sent it anything, and the delivery thread wakes the audio
//! thread after draining a full ring.
//!
//! A failed wait, the audio thread's on the device or the delivery thread's,
//! which only an event handle that is not live causes, would leave Verbatim
//! silent, so it panics, which has Core started again
//! (`docs/design/containment.md`, 1.5). A driver may hold a call into the
//! device, and the audio thread with it; each call is timed, and one that
//! stalls is logged (`timed.rs`).
//!
//! Ordering. The speech queue thread raises a source's cancel generation
//! before it cancels the job's token, and every utterance is registered
//! under the generation current when it was handed on; a pass drains every
//! lane, then reads the generations, then fires events. So a record the
//! synth thread pushed after it saw the token cancelled is taken in the
//! same pass as the raised generation, and an utterance the cancel cut
//! ends cancelled, never completed.
//!
//! Endings. Every utterance a lane registers ends exactly once with a
//! [`PlaybackEvent::Ended`]: completed when the device has played its last
//! frame, cancelled by a raised generation or at shutdown, or failed by
//! [`SpeechLane::fail`], by the device changing format under it, or for want of
//! any device that can play.
//!
//! Sounds. A source also mixes sounds over
//! its own audio, each a *voice*: one placed in an utterance
//! ([`SpeechLane::sound`]) starts when the source's audio reaches its place
//! and plays on over what follows, and one played at once ([`Lane::play`])
//! starts with the next frames mixed. A voice is counted in mix positions
//! from the frame it started at, so it rewinds with everything else when
//! the device's queue is discarded, resuming where it had been heard, and a
//! cancel ends every voice of the source.

mod delivery;
mod passes;

mod builder;
mod lane;
mod records;
mod recover;
#[cfg(feature = "faults")]
mod room_waits;
mod run;
mod speech_lane;
mod state;
mod store;
mod timed;

pub use passes::PassRecorder;

use std::num::{NonZeroU16, NonZeroU32};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

use crate::{DeviceFormat, Signal, Waker};

pub use builder::MixerBuilder;
pub use lane::Lane;
pub use speech_lane::SpeechLane;

#[cfg(test)]
mod measure;

/// How far ahead of the device a source may write, beyond the device's own
/// queue: 40 ms. This is the backpressure that keeps a fast synthesizer
/// from running ahead of what is heard.
const AHEAD_MS: u32 = 40;

/// Records the synth thread's lane holds.
const SPEECH_RECORDS: usize = 1_024;

/// Records a lane that only plays sounds holds: earcons come at most a few
/// a second, so these fill only when the audio thread has stalled.
const SOUND_RECORDS: usize = 256;

/// Records the outbound ring holds.
const OUTBOUND: usize = 1_024;

/// Something the mixer reports about one utterance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackEvent {
    /// The utterance's first frame has played: the device has taken it
    /// from its queue.
    Started {
        /// The utterance.
        utterance: UtteranceId,
        /// Its trace.
        trace_id: TraceId,
        /// Whether the device's clock is to report the frame: the device
        /// has one ([`AudioDevice::has_clock`](crate::AudioDevice::has_clock)),
        /// so a [`Heard`](Self::Heard) follows unless playback stops first
        /// or the clock cannot be read.
        clocked: bool,
    },
    /// The device's own clock has passed the utterance's first frame, `ago`
    /// before the time this is reported with: reported only by a device
    /// with a clock
    /// ([`AudioDevice::clock_position`](crate::AudioDevice::clock_position)),
    /// after [`Started`](Self::Started), unless playback stopped first.
    Heard {
        /// The utterance.
        utterance: UtteranceId,
        /// Its trace.
        trace_id: TraceId,
        /// How long before the report's time the clock passed the frame.
        ago: Duration,
    },
    /// Playback has reached an index mark.
    Mark {
        /// The utterance.
        utterance: UtteranceId,
        /// Its trace.
        trace_id: TraceId,
        /// The mark, as it was written.
        mark: SpeechMark,
    },
    /// The utterance has ended; nothing more is reported about it.
    Ended {
        /// The utterance.
        utterance: UtteranceId,
        /// Its trace.
        trace_id: TraceId,
        /// How it ended.
        ending: UtteranceEnding,
    },
}

/// Receives the mixer's output as it plays (see [`MixerBuilder::tap`]).
/// Called on the audio thread, so `played` must not lock, wait or allocate.
pub trait AudioTap: Send {
    /// Whether it takes what is played now, asked a few times a pass: while it
    /// does not, the mixer keeps nothing for it.
    fn on(&self) -> bool {
        true
    }

    /// Interleaved frames in `format` that have just played, following the
    /// frames of the previous call.
    fn played(&mut self, samples: &[f32], format: DeviceFormat);
}

/// Receives a source's [`PlaybackEvent`]s, each with the time the audio
/// thread read in the pass that reported it. Called on the mixer's delivery
/// thread, so it must be quick and must not call back into the mixer.
pub type PlaybackListener = Arc<dyn Fn(PlaybackEvent, Instant) + Send + Sync>;

/// What the audio thread publishes, and the flag that stops it.
pub(crate) struct Shared {
    /// Ends the audio thread's wait on the device.
    waker: Waker,
    shutdown: AtomicBool,
    /// What [`Published`] says: the format generation, sample rate and channels
    /// ([`pack_format`]), 0 until a device first opens, or [`PUBLISHED_ABSENT`].
    format: AtomicU64,
    /// The device's buffer, in frames.
    buffer_frames: AtomicU32,
    underruns: AtomicU64,
}

/// One source's counters, shared between the audio thread and the threads
/// that play on it.
pub(crate) struct SourceShared {
    /// Raised by the speech queue thread to cancel every utterance
    /// registered before.
    cancel_generation: AtomicU64,
    /// Set by the speech queue thread to hold the source where it is.
    paused: AtomicBool,
    /// Frames of the source's lane the audio thread has let go of, played
    /// or discarded, in the lane's count.
    released: AtomicU64,
    /// Set when the source or its lane has room again.
    room: Arc<dyn Signal>,
    /// The producers' waits for room begun, for tests.
    #[cfg(feature = "faults")]
    room_waits: room_waits::RoomWaits,
}

impl SourceShared {
    /// A producer's wait for room: on the room event, until the audio
    /// thread sets it. `Break` when the wait failed, which only an event
    /// handle that is not live causes: logged as a defect, and the
    /// producer stops as if the mixer had, rather than spinning.
    fn wait_for_room(&self) -> ControlFlow<()> {
        #[cfg(feature = "faults")]
        self.room_waits.begin();
        if let Err(error) = self.room.wait() {
            log::defect!(Category::Audio, %error,
                "a wait for room in the mixer failed; the producer stops");
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}

/// The format generation's bits in a packed format.
const GENERATION_MASK: u64 = 0xFFFF;

/// Packs the format generation's low bits, the channels and the sample rate
/// into one word, so a producer reads them together.
pub(crate) fn pack_format(generation: u64, format: DeviceFormat) -> u64 {
    ((generation & GENERATION_MASK) << 48)
        | (u64::from(format.channels.get()) << 32)
        | u64::from(format.sample_rate.get())
}

/// The format generation, as records name it: its low bits.
fn record_generation(generation: u64) -> u64 {
    generation & GENERATION_MASK
}

/// How many frames a source may hold unplayed: the device's queue and
/// [`AHEAD_MS`] beyond it.
pub(crate) fn source_capacity(format: DeviceFormat) -> u64 {
    u64::from(format.buffer_frames.get()).saturating_add(u64::from(
        format.sample_rate.get().saturating_mul(AHEAD_MS) / 1_000,
    ))
}

/// The published word while nothing can play: a rate, and no channels, as no
/// format has.
const PUBLISHED_ABSENT: u64 = 1;

/// The device format the mixer renders in, as the audio thread published
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Published {
    /// No device has opened yet, and one may soon.
    Opening,
    /// No device can play.
    Absent,
    /// A device opened in `format`, its format generation `generation`; it may
    /// have been lost since, while another is opened, which goes on in the same
    /// format if it can.
    Open {
        /// The format generation.
        generation: u64,
        /// The format.
        format: DeviceFormat,
    },
}

impl Shared {
    /// The published format generation and device format, which always has a
    /// rate and channels, or why there is none.
    fn format(&self) -> Published {
        let packed = self.format.load(Ordering::Acquire);
        if packed == PUBLISHED_ABSENT {
            return Published::Absent;
        }
        let [r0, r1, r2, r3, c0, c1, ..] = packed.to_le_bytes();
        // The packed word is 0 until the first open publishes a format,
        // whose rate, channels and buffer are never 0.
        let (Some(sample_rate), Some(channels), Some(buffer_frames)) = (
            NonZeroU32::new(u32::from_le_bytes([r0, r1, r2, r3])),
            NonZeroU16::new(u16::from_le_bytes([c0, c1])),
            NonZeroU32::new(self.buffer_frames.load(Ordering::Acquire)),
        ) else {
            return Published::Opening;
        };
        let format = DeviceFormat {
            sample_rate,
            channels,
            buffer_frames,
        };
        Published::Open {
            generation: packed >> 48,
            format,
        }
    }

    fn stopped(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }
}

/// A source made with [`MixerBuilder::source`], to make lanes and a
/// control for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceKey(usize);

/// The running mixer. Dropping it stops the audio thread, ending every
/// utterance still registered as cancelled, then the delivery thread once
/// it has delivered every report.
pub struct Mixer {
    shared: Arc<Shared>,
    /// The delivery thread's event.
    delivery_wake: Arc<dyn Signal>,
    audio: Option<JoinHandle<()>>,
    delivery: Option<JoinHandle<()>>,
}

impl Mixer {
    /// The device format the mixer renders in now.
    #[must_use]
    pub fn format(&self) -> Published {
        self.shared.format()
    }

    /// How many times the device ran dry in the middle of an utterance: a
    /// gap the listener could hear. Used to size the device buffer.
    #[must_use]
    pub fn underruns(&self) -> u64 {
        self.shared.underruns.load(Ordering::Acquire)
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        (self.shared.waker)();
        if let Some(thread) = self.audio.take() {
            let _ = thread.join();
        }
        // The audio thread's ends of the delivery thread's rings have gone with
        // it, even by a panic: the delivery thread, woken, finds them abandoned
        // and ends.
        self.delivery_wake.set();
        if let Some(thread) = self.delivery.take() {
            let _ = thread.join();
        }
    }
}

/// The control of one source's cancel generation and pause, for the
/// speech queue thread. Neither waits for the audio thread: each is one
/// atomic store and a wake or two, and the audio thread carries it out at its
/// next pass, discarding the device's queue.
#[derive(Clone)]
pub struct SourceControl {
    shared: Arc<Shared>,
    source: Arc<SourceShared>,
}

impl SourceControl {
    /// The source's cancel generation now, to register the next utterance
    /// under.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.source.cancel_generation.load(Ordering::Acquire)
    }

    /// Raises the cancel generation, which ends every utterance registered
    /// under an older one as cancelled, discarding everything of them not
    /// yet played, and stops every voice of the source. Utterances
    /// registered under the generation it raised to are spared. Raise it
    /// before cancelling a job's token, so a record pushed after the token
    /// was seen is ordered after the cancel.
    pub fn cancel(&self) {
        self.source.cancel_generation.fetch_add(1, Ordering::AcqRel);
        (self.shared.waker)();
        // A producer waiting to write what this cancels stops now, whatever the
        // audio thread is held by, such as an open that has not returned.
        self.source.room.set();
    }

    /// Holds the source's audio where it is, or lets it go on. What the
    /// device had queued is taken back, so a pause is heard at once, and
    /// playback events wait with the audio.
    pub fn pause(&self, paused: bool) {
        self.source.paused.store(paused, Ordering::Release);
        (self.shared.waker)();
    }

    /// Waits up to `timeout` until the producers on this source have begun
    /// at least `count` waits for room, counted from the source's making;
    /// returns whether they have. Only with the `faults` feature, for a
    /// test that checks a producer stays blocked once it waits.
    #[cfg(feature = "faults")]
    #[must_use]
    pub fn wait_room_waits(&self, count: u64, timeout: Duration) -> bool {
        self.source.room_waits.wait_began(count, timeout)
    }
}
