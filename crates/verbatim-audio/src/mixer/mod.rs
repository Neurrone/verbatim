//! The mixer (decision D17): one audio thread that sums every source into
//! the device and reports what of it is heard.
//!
//! The audio thread owns the mixer's state, and nothing outside it reads or
//! writes that state. Everything it takes in comes through queues built
//! before it starts: each producing thread has a lane of its own, a
//! single-producer, single-consumer ring of [records](records::Record),
//! which carry a part's frames inside them ([`Lane`], [`PartLane`]), whose push
//! never waits; what is cut and a pause are values speech's thread sets
//! ([`PartControl`]). Everything it gives out leaves through one
//! outbound ring to a delivery thread, which runs the listeners,
//! logs, and frees what the audio thread is done with. The audio thread
//! takes no lock, waits only on the device, and allocates and frees nothing
//! but where a stream opens or fails or another device is chosen.
//!
//! The device. Everything is mixed in one format for the whole run
//! ([`MIX`](crate::MIX)), which the device converts, and only the audio thread
//! knows that there is a device. Its stream is one value that thread owns,
//! `state::Stream`: closed, fresh, rested, used, reopening, retrying or missing. One is
//! opened when a source wants to play, that is, when it is not paused and holds a
//! part or a sound, and none is open, or the device asks for another: the default
//! one has changed and is played on, or the chosen one has returned (`run.rs`,
//! `should_open`); never at the start, nor while idle but to go on keeping the
//! device awake or for another device chosen. What wants to play has one try: when
//! the open fails, or its stream does before it has played a frame, all that wanted to play is lost,
//! with no mark reached, and what stands in the lanes with it, so that nothing
//! seems heard that was not and nothing is heard late; the next thing said tries
//! again. One more try follows by itself, for the device alone, where it is to be
//! kept awake (`state::Try`), and a stream opened for that and lost before it was
//! given anything was one of the two. A stream that fails while it plays is followed by
//! one more, opened when the device asks for another or 200 ms after, and what
//! had not been heard goes on there (`recover.rs`). Another output device chosen
//! ([`Lane::change_device`]) is opened at once, as at a start, what was held lost first
//! as where none opened (`recover.rs`, `change_over`). What is paused wants nothing,
//! so it is kept through all of this. Silence never stands for the device. With
//! nothing left to play the stream stays started for
//! [`PlayerConfig::awake_seconds`](verbatim_settings::PlayerConfig::awake_seconds),
//! given nothing, so that
//! a device that sleeps does not (`run.rs`, `Device`), and so is another opened
//! in that time; its end is the other timer. White noise may be played for that
//! time beside what is mixed, by the device itself
//! ([`AudioDevice::noise`](crate::AudioDevice::noise)). The rules are NVDA's, as
//! `books/dev/src/explanation/design/audio-device.md` tells.
//!
//! Wakes are plain events. A producer sets the audio thread's wake event
//! after every push, and speech's thread after every change of a control. The
//! audio thread sets the delivery thread's event after
//! a pass that sent it anything, and the delivery thread wakes the audio
//! thread after draining a full ring.
//!
//! A failed wait, the audio thread's on the device or the delivery thread's,
//! which only an event handle that is not live causes, would leave Verbatim
//! silent, so it panics, which has Core started again
//! (`books/dev/src/explanation/design/containment.md`, "What a panic ends"). A
//! driver may hold a call into the device, and the audio thread with it; each
//! call is timed, and one that stalls is logged (`timed.rs`).
//!
//! Parts. The speech reducer's source ([`MixerBuilder::parts`]) is given its
//! parts by a lane that never waits and by three controls, read before its
//! records. What is not live is dropped, from
//! the middle of what is held where a range says so, and the device's queue is
//! discarded only if it holds some of it. All that is done with a part comes back
//! as [`Played`].
//!
//! Sounds. A source also mixes sounds over
//! its own audio, each a *voice*: one placed in a part
//! ([`PartLane::sound`]) starts when the source's audio reaches its place
//! and plays on over what follows, one in a part with no audio of its own being
//! that part's audio; and one played at once ([`Lane::play`]), on a
//! source of its own, starts with the next frames mixed and has its end told once
//! ([`SoundEnded`]). A voice is counted in mix positions
//! from the frame it started at, so it rewinds with everything else when
//! the device's queue is discarded, resuming where it had been heard, and it
//! goes with its part.

mod delivery;
mod passes;

mod builder;
mod choice;
mod lane;
mod part_lane;
mod records;
mod recover;
mod run;
mod state;
mod store;
mod timed;

pub use passes::PassRecorder;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;

use verbatim_model::{UtteranceEnding, UtteranceId};

use crate::{DEVICE_QUEUE_MS, PcmFormat, Signal, Waker};

pub use builder::MixerBuilder;
pub use choice::{DeviceAnswer, DeviceOpened};
pub use lane::Lane;
pub use part_lane::{
    NotPushed, OutputGeneration, PartControl, PartLane, Played, PlayedListener, RING, RoomNumber,
    records_of,
};

#[cfg(test)]
mod measure;

/// How much a source may hold unplayed: two device queues, since a pass takes
/// more before it lets go of what has played, and one that comes late has a
/// whole queue to fill again.
const CAPACITY_MS: u32 = 2 * DEVICE_QUEUE_MS;

/// Records a lane that only plays sounds holds: earcons come at most a few
/// a second, so these fill only when the audio thread has stalled.
const SOUND_RECORDS: usize = 256;

/// Records the outbound ring holds.
const OUTBOUND: usize = 1_024;

/// A sound played by a [`Lane`] has ended; nothing more is reported of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundEnded {
    /// The sound.
    pub sound: UtteranceId,
    /// How it ended: it played to its end, no device could play it, or the mixer
    /// stopped or another output device was chosen first.
    pub ending: UtteranceEnding,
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

/// Receives the end of each sound of a source. Called on the mixer's delivery
/// thread, which owns it, so it must be quick and must not call back into the
/// mixer.
pub type SoundListener = Box<dyn FnMut(SoundEnded) + Send>;

/// What every thread of the mixer's shares, and the flag that stops it.
pub(crate) struct Shared {
    /// Ends the audio thread's wait on the device.
    waker: Waker,
    shutdown: AtomicBool,
    /// What the mixer renders, for its whole run.
    format: PcmFormat,
    underruns: AtomicU64,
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

/// A source made with [`MixerBuilder::source`], to make lanes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceKey(usize);

/// The running mixer. Dropping it stops the audio thread, ending every
/// sound still playing as cancelled, then the delivery thread once
/// it has delivered every report.
pub struct Mixer {
    shared: Arc<Shared>,
    /// The delivery thread's event.
    delivery_wake: Arc<dyn Signal>,
    audio: Option<JoinHandle<()>>,
    delivery: Option<JoinHandle<()>>,
}

impl Mixer {
    /// How many times the device ran dry in the middle of a part: a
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
