//! A lane of sounds tied to no utterance, played at once.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rtrb::Producer;
use verbatim_model::{OutputChoice, UtteranceId};
use verbatim_settings::AwakeSeconds;

use super::Shared;
use super::builder::awake_time;
use super::choice::DeviceAnswer;
use super::part_lane::NotPushed;
use super::records::{Asked, DeviceChoice};
use super::sounds::NewSound;
use crate::numbers::count_u64;
use crate::{Sound, Waker};

/// One thread's end of a ring to a thread of the mixer's, which it wakes. Its pushes
/// never wait: what finds the ring full is refused.
pub(super) struct Ring<T> {
    pub(super) shared: Arc<Shared>,
    /// Of the thread that takes from it.
    pub(super) waker: Waker,
    pub(super) records: Producer<T>,
}

impl<T> Ring<T> {
    /// Pushes `record` and wakes the thread that takes it, whatever it waits for: how
    /// far it has got, and so whether it would look by itself, is known on it alone.
    pub(super) fn push(&mut self, record: T) -> Result<(), NotPushed> {
        self.push_all([record])
    }

    /// Pushes `records`, up to the first that is refused, and wakes the thread that
    /// takes them once if any went.
    pub(super) fn push_all(
        &mut self,
        records: impl IntoIterator<Item = T>,
    ) -> Result<(), NotPushed> {
        if self.shared.stopped() {
            return Err(NotPushed::Stopped);
        }
        let mut any = false;
        let pushed = records.into_iter().try_for_each(|record| {
            self.records.push(record).map_err(|_full| NotPushed::Full)?;
            any = true;
            Ok(())
        });
        if any {
            (self.waker)();
        }
        pushed
    }
}

/// One thread's lane of sounds, which a thread of its own plays on a stream of its own
/// (`sounds.rs`), and of what is asked of the mixer's device.
pub struct Lane {
    pub(super) sounds: Ring<NewSound>,
    pub(super) audio: Ring<Asked>,
}

impl Lane {
    /// Plays `sound` at once, beside whatever speech plays, at `gain` (1.0 for as
    /// recorded), as the sound `id`, in place of the lane's sound that plays or waits.
    /// Its end is told once: when it has played, when another cuts it, or where no
    /// device can play it. The mixer's device is kept awake after it, as after speech.
    ///
    /// # Errors
    ///
    /// [`NotPushed`]: the sound is not played, and its end is not told, so the
    /// caller ends it.
    pub fn play(&mut self, id: UtteranceId, sound: &Sound, gain: f32) -> Result<(), NotPushed> {
        let format = self.sounds.shared.format;
        let mut frames = sound.frames_for(format)?;
        #[expect(clippy::float_cmp, reason = "exactly 1.0 changes nothing")]
        if gain != 1.0 {
            let loud = frames.iter().map(|&frame| (frame * gain).clamp(-1.0, 1.0));
            frames = loud.collect();
        }
        let length = count_u64(frames.len()).saturating_mul(1_000_000)
            / NonZeroU64::from(format.channels)
            / NonZeroU64::from(format.sample_rate);
        let given = Instant::now();
        self.sounds.push(NewSound {
            sound: id,
            frames,
            given,
        })?;
        // Refused, the audio thread having stalled, only the awake time lacks it.
        let end = given.checked_add(Duration::from_micros(length));
        let _ = self.audio.push(Asked::Sounding(end.unwrap_or(given)));
        Ok(())
    }

    /// Plays on `output` from here on, and tells `answer` whether it opened. All that
    /// the mixer holds of speech and is not paused is lost; a sound goes on, on the new
    /// device. Where it does not open, the output before is played on again.
    ///
    /// # Errors
    ///
    /// [`NotPushed`]: nothing changes, which `answer` has been told.
    pub fn change_device(
        &mut self,
        output: OutputChoice,
        answer: DeviceAnswer,
    ) -> Result<(), NotPushed> {
        self.audio
            .push(Asked::Device(DeviceChoice { output, answer }))
    }

    /// Keeps the device awake for `seconds` once what plays now, or is played from here
    /// on, has ended. A time that runs already keeps its end.
    ///
    /// # Errors
    ///
    /// [`NotPushed`]: nothing changes.
    pub fn keep_awake(&mut self, seconds: AwakeSeconds) -> Result<(), NotPushed> {
        self.audio.push(Asked::Awake(awake_time(seconds)))
    }
}
