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
//! but where a stream opens or fails.
//!
//! The device. Everything is mixed in one format for the whole run
//! ([`MIX`](crate::MIX)), which the device converts, and only the audio thread
//! knows that there is a device. Its stream is one value that thread owns,
//! `state::Stream`: closed, fresh, used or reopening. One is opened when a source
//! wants to play, that is, when it is not paused and holds an utterance or a
//! sound, and none is open, or the default device has changed since it was
//! (`run.rs`, `should_open`); never while idle, nor at the start. An open is tried
//! once: when it fails, or its stream does before it has played a frame, all that
//! wanted to play ends as failed, with no mark reached, and what stands in the
//! lanes with it, so that nothing seems heard that was not and nothing is heard
//! late; the next thing said tries again. A stream that fails while it plays is
//! followed by one more, opened when the default device changes or 200 ms after,
//! and what had not been heard goes on there (`recover.rs`). That is the one
//! timer. What is paused wants nothing, so it is kept through all of this. Silence
//! never stands for the device. The rules are NVDA's, as
//! `docs/design/speech-reducer.md`, "The audio device", tells.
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
//! Parts. The speech reducer's source ([`MixerBuilder::parts`]) is given its
//! parts by a lane that never waits ([`PartLane`]) and by three controls
//! ([`PartControl`]), read before its records. What is not live is dropped, from
//! the middle of what is held where a range says so, and the device's queue is
//! discarded only if it holds some of it. All that is done with a part comes back
//! as [`Played`]. Nothing in the product makes this source until speech runs on
//! its reducer; the utterances' lane, its cancel generation and its waits for
//! room then go.
//!
//! Endings. Every utterance a lane registers ends exactly once with a
//! [`PlaybackEvent::Ended`]: completed when the device has played its last
//! frame, cancelled by a raised generation or at shutdown, or failed by
//! [`SpeechLane::fail`] or for want of any device that can play.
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
mod part_lane;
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

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

use crate::{PcmFormat, Signal, Waker};

pub use builder::MixerBuilder;
pub use lane::Lane;
pub use part_lane::{
    NotPushed, OutputGeneration, PartControl, PartLane, Played, PlayedListener, RING, RoomNumber,
    records_of,
};
pub use speech_lane::SpeechLane;

#[cfg(test)]
mod measure;

/// How much a source may hold unplayed: a device queue of 40 ms and 40 ms
/// beyond it. This is the backpressure that keeps a fast synthesizer
/// from running ahead of what is heard.
const CAPACITY_MS: u32 = 80;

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

    /// Interleaved frames in the mixer's format that have just played,
    /// following the frames of the previous call.
    fn played(&mut self, samples: &[f32]);
}

/// Receives a source's [`PlaybackEvent`]s, each with the time the audio
/// thread read in the pass that reported it. Called on the mixer's delivery
/// thread, so it must be quick and must not call back into the mixer.
pub type PlaybackListener = Arc<dyn Fn(PlaybackEvent, Instant) + Send + Sync>;

/// What every thread of the mixer's shares, and the flag that stops it.
pub(crate) struct Shared {
    /// Ends the audio thread's wait on the device.
    waker: Waker,
    shutdown: AtomicBool,
    /// What the mixer renders, for its whole run.
    format: PcmFormat,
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

/// How many frames a source may hold unplayed: [`CAPACITY_MS`] of `format`.
pub(crate) fn source_capacity(format: PcmFormat) -> u64 {
    u64::from(format.sample_rate.get().saturating_mul(CAPACITY_MS) / 1_000)
}

impl Shared {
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
