//! Audio output (decisions D5 and D17).
//!
//! Everything Verbatim makes audible goes through one [`Mixer`]: each
//! stream of speech is a source, built with the mixer before it starts
//! ([`MixerBuilder`]), and the thread that plays on one has a lane of
//! its own ([`PartLane`]) through which the audio thread takes
//! its records. The sounds tied to no utterance have a lane that plays them on a
//! thread and a stream of its own ([`Lane`], [`SoundDevice`]). The audio thread converts nothing and takes no lock: it
//! sums the sources and writes them to an [`AudioDevice`]. It keeps a
//! source's audio until the device reports it played, so it knows when each
//! part of an utterance and index mark is heard and reports that as
//! [`Played`], whichever synthesizer produced the audio, through a
//! delivery thread of its own.
//!
//! The WASAPI device lives in `verbatim-audio-wasapi`, so nothing here
//! depends on Windows. Every sound is converted once, to the mixer's one format,
//! [`MIX`], and the device converts that for itself, so nothing but the threads
//! that play knows that a device exists. Where none can be opened, what was to play
//! is lost, and the next thing said tries again.
//! [`SilentDevice`] plays at real-time speed without a sound card, for test
//! audio, which chooses it; it never stands for a real device.
//!
//! Tier: vocabulary. The audio thread is the mixer's, its delivery thread reports playback events, and the lane of sounds tied to no utterance has a thread that plays them. Start reading at `mixer`, then [`AudioDevice`].
//!
//! - A pass of the audio thread makes no allocation, takes no lock and converts nothing; a test counts its allocations over 200 passes. That thread allocates only as it makes its device, before its first pass, and where a stream opens or fails or another device is chosen, on the recovery path.
//! - Speech and the sounds in it go through the one mixer. Beside it Windows mixes the sounds tied to no utterance, so that one starts at once whatever is queued of speech, and the white noise that may keep a device awake ([`AudioDevice::noise`]). So each part and index mark is reported as heard whichever synthesizer made it.
//! - Nothing is ever told as heard that was not: a stream is opened for what wants to play only once, and what one that does not open leaves unheard ends as failed, with no mark reached (`mixer`, "The device").
//! - Only the thread that made a device waits for it, and nothing waits for one of those threads without a bound but the drop of the [`Mixer`], which Core never drops before its process ends. No push into a lane waits: one that finds it full is refused.
//! - A failed wait of any of these threads panics, which has Core started again. A call of the audio thread's into its device that takes over 50 ms is logged, and so is a sound tied to no utterance that begins over 50 ms after it was given.
//! - What is played is recorded to a file by a tap that a [`SoundRecorder`] turns on and off while the audio thread runs, for a recording's video. Off, it costs the audio thread an atomic load or two a pass; the file is opened, written and closed on a thread of its own.
//! - `PcmFormat` refuses a zero sample rate or channel count where it is parsed, so no later code checks either.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod convert;
mod mixer;
mod noise;
mod numbers;
mod output;
mod silent;
mod sound;
mod wav;

use std::fmt;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub use mixer::{
    AudioTap, DeviceAnswer, DeviceOpened, Lane, Mixer, MixerBuilder, NotPushed, OutputGeneration,
    PartControl, PartLane, PassRecorder, Played, PlayedListener, RING, RoomNumber, SoundDevice,
    SoundEnded, SoundListener, records_of,
};
pub use noise::white_noise;
pub use output::{LastOpen, LastTry, ListedOutput, ListedOutputs, OpenedOn, OutputNotices};
pub use silent::{SilentDevice, SilentWake};
pub use sound::{Sound, SoundId};
use verbatim_model::OutputChoice;
pub use wav::{SoundClosed, SoundRecorder};

/// The sample rate and channels of interleaved audio, neither of them zero: of
/// what a synthesizer produces, in signed 16-bit samples, and of what the mixer
/// renders, in 32-bit float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcmFormat {
    /// Samples per second per channel, e.g. 22050 or 48000.
    pub sample_rate: NonZeroU32,
    /// Interleaved channel count.
    pub channels: NonZeroU16,
}

impl PcmFormat {
    /// The format a synthesizer or a file names, parsed where it is read.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] for a format with no sample rate or
    /// no channels.
    pub fn parse(sample_rate: u32, channels: u16) -> Result<Self, AudioError> {
        match (NonZeroU32::new(sample_rate), NonZeroU16::new(channels)) {
            (Some(sample_rate), Some(channels)) => Ok(Self {
                sample_rate,
                channels,
            }),
            (None, _) | (_, None) => Err(AudioError::Stream(format!(
                "unusable PCM format: {sample_rate} Hz, {channels} channels"
            ))),
        }
    }

    /// Mono at `sample_rate`.
    #[must_use]
    pub const fn mono(sample_rate: NonZeroU32) -> Self {
        Self {
            sample_rate,
            channels: NonZeroU16::MIN,
        }
    }
}

/// The mixer's one format for the whole run, in 32-bit float: 48 kHz stereo. A
/// device in another format converts it
/// (`books/dev/src/explanation/design/audio-device.md`, "The model").
pub const MIX: PcmFormat = PcmFormat {
    sample_rate: NonZeroU32::new(48_000).unwrap(),
    channels: NonZeroU16::new(2).unwrap(),
};

/// How much audio the device is asked to hold, whichever device plays, in
/// milliseconds. On a machine with every processor busy Windows may not run
/// even a Pro Audio thread for 40 to 60 ms: a queue of 40 ran dry in 11 of 80
/// runs, and one of 80 in none of 40. NVDA asks for 400
/// (`nvda/nvdaHelper/local/wasapi.cpp`, `BUFFER_MS`). What is queued of a sound tied
/// to no utterance delays no other, since each stops the last (`mixer/sounds.rs`).
pub const DEVICE_QUEUE_MS: u32 = 80;

/// What ends a device's [`wait`](AudioDevice::wait) before its timeout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Until {
    /// The device has played some frames, or its waker is called.
    Played,
    /// Its waker is called: a started stream with nothing queued goes on
    /// telling of each period, for which there is nothing to do.
    Woken,
}

/// Error from audio output.
#[derive(Debug)]
pub enum AudioError {
    /// The audio device is missing, failed, or must be reopened.
    Device(String),
    /// Converting or writing a stream failed.
    Stream(String),
    /// A replay's recording does not answer the read of this file; never
    /// live, since it holds a [`verbatim_windows_calls::api::Missed`].
    Missed(std::path::PathBuf, verbatim_windows_calls::api::Missed),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Device(detail) => write!(f, "audio device error: {detail}"),
            Self::Stream(detail) => write!(f, "audio stream error: {detail}"),
            Self::Missed(path, _) => write!(
                f,
                "the recording does not answer the read of {}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for AudioError {}

/// Where a device's own clock had got to, and when. One that has run dry stands at
/// what was written, whenever it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockReading {
    /// Frames played by the device's clock since it last started.
    pub frames: u64,
    /// When the device's clock was at `frames`.
    pub at: Instant,
}

/// What a call of [`AudioDevice::noise`] did for a noise that goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoisePlayed {
    /// The frames of it given to the device, those before a failure among them.
    pub written: u32,
    /// How soon more is to be given.
    pub again: Duration,
}

/// Wakes a device's [`AudioDevice::wait`] early, from any thread.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// An auto-reset event: set from any thread, waited on by one. A set made
/// while nobody waits stays set until the next wait takes it, so a wake is
/// never lost. The
/// WASAPI device makes Windows events; [`CondvarSignal`] is the portable
/// one, for test devices.
pub trait Signal: Send + Sync {
    /// Sets the event, waking its waiter.
    fn set(&self);

    /// Waits until the event is set, and resets it.
    ///
    /// # Errors
    ///
    /// [`AudioError::Device`] when the wait fails, which only a handle
    /// that is not a live event's does: a defect, which the waiting thread
    /// answers by a panic or by ending its work, never by waiting again.
    fn wait(&self) -> Result<(), AudioError>;
}

/// A [`Signal`] over a mutex and a condition variable, for devices without
/// kernel events of their own: the silent device and test devices.
#[derive(Default)]
pub struct CondvarSignal {
    set: Mutex<bool>,
    changed: Condvar,
}

impl Signal for CondvarSignal {
    fn set(&self) {
        *self.set.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_one();
    }

    /// Never fails.
    fn wait(&self) -> Result<(), AudioError> {
        let set = self.set.lock().unwrap_or_else(PoisonError::into_inner);
        let mut set = self
            .changed
            .wait_while(set, |set| !*set)
            .unwrap_or_else(PoisonError::into_inner);
        *set = false;
        Ok(())
    }
}

/// What the mixer's other threads need of a device before the device
/// exists: the device is made on the audio thread
/// ([`MixerBuilder::new`]), and these are made before it, on the thread
/// that builds the mixer, and shared with the device by whoever makes both.
pub trait DeviceEvents: Send + Sync {
    /// A handle that ends the device's [`wait`](AudioDevice::wait) early.
    fn waker(&self) -> Waker;

    /// A new event of the device's kind, for the mixer's other threads to
    /// wait on: the delivery thread, a tap's
    /// writer. A [`CondvarSignal`] by default.
    ///
    /// # Errors
    ///
    /// [`AudioError::Device`] when the system cannot make one.
    fn signal(&self) -> Result<Arc<dyn Signal>, AudioError> {
        Ok(Arc::new(CondvarSignal::default()))
    }
}

/// An output device, driven only by the thread that makes it, uses it and drops it: the
/// mixer's audio thread ([`MixerBuilder::new`]), or that of the lane of sounds
/// ([`SoundDevice`]), whose use of it `mixer/sounds.rs` tells. It need not be
/// `Send`: a device holding objects bound to that thread, such as
/// COM's, cannot be made on another thread and moved there.
///
/// The device holds a queue of frames it is playing out. The mixer keeps it
/// topped up from [`queued_frames`](Self::queued_frames) and
/// [`write`](Self::write), and learns how far playback has got from how
/// many of the frames it wrote are no longer queued.
pub trait AudioDevice {
    /// Opens a stream in the mixer's format on the device it was made for, or on the
    /// default one while that is not there, letting go of the one before, and
    /// returns how many frames its buffer holds. Nothing is queued after opening,
    /// and playback is stopped. The audio thread opens one only when something wants
    /// to play, and never again for the same, or to keep the device awake.
    ///
    /// # Errors
    ///
    /// [`AudioError::Device`] when no stream opened, for whatever reason.
    fn open(&mut self) -> Result<NonZeroU32, AudioError>;

    /// Makes `output` what this is made for, and returns the one before. Asked
    /// with no stream open, and opens none: the next [`open`](Self::open) is on it.
    fn choose(&mut self, output: OutputChoice) -> OutputChoice;

    /// Frames written but not yet played.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when the device has failed.
    fn queued_frames(&mut self) -> Result<u32, AudioError>;

    /// Queues interleaved frames, never more than the buffer has room for.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when the device has failed.
    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError>;

    /// Starts playing what is queued, if stopped. With nothing queued the device
    /// is awake and plays silence, which its clock does not count.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when the device has failed.
    fn start(&mut self) -> Result<(), AudioError>;

    /// Stops playback and discards everything queued.
    fn stop(&mut self);

    /// Plays white noise beside what is written, or none from now on, and returns what
    /// it wrote and how soon to call this again for the noise to go on, if at all. It is on from the
    /// first frame written to the awake time's end, through every
    /// [`stop`](Self::stop) between, and what is written neither waits for it nor
    /// counts it. A noise that fails ends by itself. Nothing by default, for a
    /// device whose settings have none.
    fn noise(&mut self, on: bool) -> Option<NoisePlayed> {
        let _ = on;
        None
    }

    /// Blocks until what `until` names, of which its [`DeviceEvents::waker`] is
    /// always one, or until `timeout` passes.
    ///
    /// # Errors
    ///
    /// [`AudioError::Device`] when the wait itself fails, which only a
    /// handle that is not a live event's does: a defect, on which the audio
    /// thread panics, so that Core is started again.
    fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError>;

    /// Whether another stream should be opened for what plays, since the device
    /// to play on may be another than at the last [`open`](Self::open): the default device has changed
    /// and that was opened, or the chosen one has returned, or, where the last try
    /// `went` wrong on it, has gone
    /// ([`OutputNotices::asks_for_another`]). Such a notice ends any
    /// [`wait`](Self::wait) by the waker, since the mixer may be waiting for it
    /// with no stream open. `false` by default.
    fn needs_reopen(&self, went: LastTry) -> bool {
        let _ = went;
        false
    }

    /// Which device the last [`open`](Self::open) was for, whether or not it
    /// succeeded: read after one that did, for the log and the recording alone. By
    /// default the default one, for a device that is the only one.
    fn opened_on(&self) -> OpenedOn {
        OpenedOn::Default
    }

    /// Where the device's own clock has got to, while it plays, for a
    /// device that has one; `None` by default, and when it cannot be read.
    /// It is what the latency ledger's device clock stage measures, and
    /// nothing else depends on it.
    fn clock_position(&mut self) -> Option<ClockReading> {
        None
    }

    /// Whether the device has a clock to read
    /// ([`clock_position`](Self::clock_position)); `false` by default. The
    /// mixer asks as each start plays, and tells the start whether the
    /// clock is to report it
    /// ([`Played::Started`]).
    fn has_clock(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::PcmFormat;

    /// A format with no rate or no channels is refused where it is read.
    #[test]
    fn a_pcm_format_is_parsed_only_with_a_rate_and_channels() {
        assert!(PcmFormat::parse(0, 1).is_err());
        assert!(PcmFormat::parse(22_050, 0).is_err());
    }
}
