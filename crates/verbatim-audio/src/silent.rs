//! A device that plays at real-time speed and makes no sound.
//!
//! For test audio, which chooses it: it never stands for a real device that
//! cannot play, since what it plays nobody hears. Because frames leave its queue at the rate a
//! real device would play them, an utterance still takes its real duration
//! and its ending still means "would have been heard by now".

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::numbers::{count_u64, float_to_u32, u64_to_f64};
use std::num::{NonZeroU16, NonZeroU32};

use crate::{
    AudioDevice, AudioError, DeviceEvents, DeviceFormat, OpenError, OpenOn, Refusal, Waker,
};

/// The silent device's rate and layout: the usual shared-mode mix format.
const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;

/// Its queue: 40 ms, like the WASAPI device's.
const BUFFER_FRAMES: u32 = SAMPLE_RATE / 25;

/// How often a running silent device wakes its waiter: 10 ms, a typical
/// device period.
const PERIOD: Duration = Duration::from_millis(10);

/// Plays frames at real-time speed into silence.
pub struct SilentDevice {
    queued: f64,
    state: Silent,
    wake: SilentWake,
}

/// Whether a silent device plays.
#[derive(Clone, Copy)]
enum Silent {
    /// Opened, or stopped since.
    Stopped,
    /// Started, and playing out its queue in real time from `since`, the
    /// last time the queue was brought up to date.
    Playing { since: Instant },
}

/// What ends a silent device's wait: a flag and a condition variable, made
/// before the device so that the mixer can wake it ([`DeviceEvents`]).
#[derive(Clone, Default)]
pub struct SilentWake(Arc<(Mutex<bool>, Condvar)>);

impl DeviceEvents for SilentWake {
    fn waker(&self) -> Waker {
        let wake = Arc::clone(&self.0);
        Arc::new(move || {
            let (flag, condvar) = &*wake;
            *flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
            condvar.notify_all();
        })
    }
}

impl SilentDevice {
    /// A stopped silent device with nothing queued, woken by nothing but
    /// its own period.
    #[must_use]
    pub fn new() -> Self {
        Self::waking(SilentWake::default())
    }

    /// A stopped silent device with nothing queued, whose wait `wake` ends.
    #[must_use]
    pub fn waking(wake: SilentWake) -> Self {
        Self {
            queued: 0.0,
            state: Silent::Stopped,
            wake,
        }
    }

    /// Removes from the queue what real time has played since the last
    /// call.
    fn advance(&mut self) {
        if let Silent::Playing { since } = self.state {
            let now = Instant::now();
            let played = now.duration_since(since).as_secs_f64() * f64::from(SAMPLE_RATE);
            self.queued = (self.queued - played).max(0.0);
            self.state = Silent::Playing { since: now };
        }
    }
}

impl SilentDevice {
    /// Whether the device is playing (started, not stopped).
    #[must_use]
    pub fn is_playing(&self) -> bool {
        matches!(self.state, Silent::Playing { .. })
    }
}

impl Default for SilentDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioDevice for SilentDevice {
    /// Opens the device, which cannot fail: stopped, with nothing queued.
    fn open(&mut self, _: OpenOn) -> Result<DeviceFormat, OpenError> {
        self.stop();
        Ok(DeviceFormat {
            sample_rate: NonZeroU32::MIN.saturating_add(SAMPLE_RATE - 1),
            channels: NonZeroU16::MIN.saturating_add(CHANNELS - 1),
            buffer_frames: NonZeroU32::MIN.saturating_add(BUFFER_FRAMES - 1),
        })
    }

    /// Never asked: its one format fits the mixer, and it never fails. It
    /// stops, and asks for no other open.
    fn refuse(&mut self, _: Refusal) {
        self.stop();
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        self.advance();
        Ok(float_to_u32(self.queued.ceil()))
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.advance();
        let frames = u64_to_f64(count_u64(samples.chunks_exact(usize::from(CHANNELS)).len()));
        self.queued += frames;
        Ok(())
    }

    fn start(&mut self) -> Result<(), AudioError> {
        if let Silent::Stopped = self.state {
            self.state = Silent::Playing {
                since: Instant::now(),
            };
        }
        Ok(())
    }

    fn stop(&mut self) {
        if let Silent::Playing { .. } = self.state {
            self.state = Silent::Stopped;
        }
        self.queued = 0.0;
    }

    /// Never fails.
    fn wait(&mut self, timeout: Duration) -> Result<(), AudioError> {
        let timeout = if self.is_playing() {
            timeout.min(PERIOD)
        } else {
            timeout
        };
        let (flag, condvar) = &*self.wake.0;
        let guard = flag.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = condvar
            .wait_timeout_while(guard, timeout, |woken| !*woken)
            .unwrap_or_else(PoisonError::into_inner);
        *woken = false;
        Ok(())
    }
}
