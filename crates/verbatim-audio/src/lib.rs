//! Audio output (decisions D5 and D17).
//!
//! Everything Verbatim makes audible goes through one [`Mixer`]: each
//! stream of audio is a source, built with the mixer before it starts
//! ([`MixerBuilder`]), and each thread that plays on a source has a lane of
//! its own ([`Lane`], [`SpeechLane`]) through which the audio thread takes
//! its records. The audio thread converts nothing and takes no lock: it
//! sums the sources and writes them to an [`AudioDevice`]. It keeps a
//! source's audio until the device reports it played, so it knows when each
//! utterance and index mark is heard and reports that as a
//! [`PlaybackEvent`], whichever synthesizer produced the audio, through a
//! delivery thread of its own.
//!
//! The WASAPI device lives in `verbatim-audio-wasapi`, so nothing here
//! depends on Windows. While no device can play, what is spoken and played
//! fails, until [`DeviceNotices`] report that an open could now succeed.
//! [`SilentDevice`] plays at real-time speed without a sound card, for test
//! audio, which chooses it; it never stands for a real device.
//!
//! Tier: vocabulary. The audio thread is the mixer's, and its delivery thread reports playback events; each thread that plays on a source has a lane of its own. Start reading at `mixer`, then `device.rs`.
//!
//! - A pass of the audio thread makes no allocation, takes no lock and converts nothing; a test counts its allocations over 200 passes. Only where the device opens or fails, on the recovery path, does that thread convert the sounds that waited for the device, and allocate.
//! - Everything audible, speech and sounds alike, goes through the one mixer, so each utterance and index mark is reported as heard whichever synthesizer made it.
//! - Nothing is ever told as heard that was not: while a device opens speech and sounds wait, and once none can play they end as failed, with no mark reached, until a notice or a retry opens one (`mixer`, "The device").
//! - Only the audio thread waits for the device, and nothing waits for the audio thread without a bound but the drop of the [`Mixer`], which Core never drops before its process ends. A producer that waits to write is released by an open, by there being no device, by a cancel and by the mixer's stop.
//! - A failed wait of the audio thread's or the delivery thread's panics, which has Core started again. A call into the device that takes over 50 ms is logged.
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
        clippy::unwrap_used
    )
)]

mod convert;
mod mixer;
mod notices;
mod numbers;
mod silent;
mod sound;
mod wav;

use std::fmt;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

pub use mixer::{
    AudioTap, Lane, Mixer, MixerBuilder, PassRecorder, PlaybackEvent, PlaybackListener, Published,
    SourceControl, SourceKey, SpeechLane,
};
pub use notices::{DeviceNotice, DeviceNotices, OPEN_RETRY};
pub use silent::{SilentDevice, SilentWake};
pub use sound::{Sound, SoundId};
pub use wav::{SoundClosed, SoundRecorder};

/// The PCM format a synthesizer produces: signed 16-bit, interleaved, with
/// a sample rate and at least one channel.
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

/// The format a device renders: 32-bit float, interleaved, plus how many
/// frames its buffer holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceFormat {
    /// Frames per second.
    pub sample_rate: NonZeroU32,
    /// Interleaved channel count.
    pub channels: NonZeroU16,
    /// Frames the device can hold queued at once.
    pub buffer_frames: NonZeroU32,
}

impl DeviceFormat {
    /// Its sample rate and channels as a PCM format.
    #[must_use]
    pub const fn pcm(self) -> PcmFormat {
        PcmFormat {
            sample_rate: self.sample_rate,
            channels: self.channels,
        }
    }
}

/// Why an open gave no stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The system has no output device, which an open tried again soon would
    /// find too.
    NoDevice(String),
    /// Anything else, which may clear by itself.
    Failed(String),
}

impl From<AudioError> for OpenError {
    fn from(error: AudioError) -> Self {
        Self::Failed(error.to_string())
    }
}

/// What an open of the device is tried on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOn {
    /// Something that says it could succeed: the mixer's start, a loss of the
    /// stream, or a notification from the system.
    Evidence,
    /// The deadline of an open that failed, with nothing to say it could.
    Retry,
}

/// Why the mixer lets go of a stream that opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Its format is larger than the mixer reserves for.
    Format,
    /// It failed before it had played a frame, less than [`OPEN_RETRY`] after
    /// it opened.
    Stream,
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

/// Where a device's own clock had got to: how many frames it had played
/// since it last started, and how long before the reading was returned
/// that was so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockReading {
    /// Frames played by the device's clock since it last started.
    pub frames: u64,
    /// How long ago the device's clock was at `frames`.
    pub age: Duration,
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
    /// wait on: a producer waiting for room, the delivery thread, a tap's
    /// writer. A [`CondvarSignal`] by default.
    ///
    /// # Errors
    ///
    /// [`AudioError::Device`] when the system cannot make one.
    fn signal(&self) -> Result<Arc<dyn Signal>, AudioError> {
        Ok(Arc::new(CondvarSignal::default()))
    }
}

/// An output device, driven only by the mixer's audio thread, which makes
/// it, uses it and drops it ([`MixerBuilder::new`]). It need not be
/// `Send`: a device holding objects bound to the audio thread, such as
/// COM's, cannot be made on another thread and moved there.
///
/// The device holds a queue of frames it is playing out. The mixer keeps it
/// topped up from [`queued_frames`](Self::queued_frames) and
/// [`write`](Self::write), and learns how far playback has got from how
/// many of the frames it wrote are no longer queued.
pub trait AudioDevice {
    /// Opens the device, or reopens it after an error or a request to, and
    /// returns the format the mixer must render. Nothing is queued after
    /// opening, and playback is stopped. `on` is what it is tried on, which
    /// says whether the deadline of a failed open has had its try
    /// ([`DeviceNotices::opening`]).
    ///
    /// # Errors
    ///
    /// Why no device opened. The mixer calls `open` again only once
    /// [`needs_reopen`](Self::needs_reopen) asks, so a device that fails to
    /// open must ask when there is evidence an open could succeed, and at a
    /// deadline for a failure whose end the system does not tell
    /// ([`DeviceNotices`]).
    fn open(&mut self, on: OpenOn) -> Result<DeviceFormat, OpenError>;

    /// The mixer lets go of the stream the device last opened, for `refusal`:
    /// the device stops, closes it, and counts this as an open that failed,
    /// asking to be reopened as it does then.
    fn refuse(&mut self, refusal: Refusal);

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

    /// Starts playing what is queued, if stopped.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when the device has failed.
    fn start(&mut self) -> Result<(), AudioError>;

    /// Stops playback and discards everything queued.
    fn stop(&mut self);

    /// Blocks until the device has played some frames, its
    /// [`DeviceEvents::waker`] is called, or `timeout` passes.
    ///
    /// # Errors
    ///
    /// [`AudioError::Device`] when the wait itself fails, which only a
    /// handle that is not a live event's does: a defect, on which the audio
    /// thread panics, so that Core is started again.
    fn wait(&mut self, timeout: Duration) -> Result<(), AudioError>;

    /// Whether the device asks to be reopened, and on what, for example because the
    /// system's default output device changed, or because a device became
    /// available after an open failed. A device ends any
    /// [`wait`](Self::wait) once it asks, by its waker or by a deadline of
    /// its own, since the mixer waits idle with no time limit; the mixer
    /// waits on the device's `wait` even while no stream is open.
    fn needs_reopen(&self) -> Option<OpenOn> {
        None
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
    /// ([`PlaybackEvent::Started`](crate::PlaybackEvent::Started)).
    fn has_clock(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::PcmFormat;

    /// A format with no rate or no channels is refused where it is read,
    /// and one with both is kept as named.
    #[test]
    fn a_pcm_format_is_parsed_only_with_a_rate_and_channels() {
        assert!(PcmFormat::parse(0, 1).is_err());
        assert!(PcmFormat::parse(22_050, 0).is_err());
        let format = PcmFormat::parse(22_050, 2).expect("a usable format");
        assert_eq!(
            (format.sample_rate.get(), format.channels.get()),
            (22_050, 2)
        );
    }
}
