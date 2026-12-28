//! A lane of sounds, played at once.

use std::sync::Arc;

use rtrb::Producer;
use verbatim_model::{OutputDevice, UtteranceId};
use verbatim_settings::AwakeSeconds;

use super::Shared;
use super::builder::awake_time;
use super::choice::DeviceAnswer;
use super::part_lane::NotPushed;
use super::records::{DeviceChoice, NewVoice, Record};
use crate::{AudioError, Sound};

/// One thread's lane of sounds to one source. Its pushes never wait: a
/// sound that finds the lane full is refused.
pub struct Lane {
    pub(super) shared: Arc<Shared>,
    pub(super) records: Producer<Record>,
}

impl Lane {
    /// Pushes `record` and wakes the audio thread, whatever it waits for: how far it
    /// has got, and so whether it would look by itself, is known on it alone.
    pub(super) fn push(&mut self, record: Record) -> Result<(), NotPushed> {
        self.push_all([record])
    }

    /// Pushes `records`, up to the first that is refused, and wakes the audio thread
    /// once if any went.
    pub(super) fn push_all(
        &mut self,
        records: impl IntoIterator<Item = Record>,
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
            (self.shared.waker)();
        }
        pushed
    }

    /// `sound` in the mixer's format, at `gain`.
    pub(super) fn voice(&self, sound: &Sound, gain: f32) -> Result<NewVoice, AudioError> {
        let frames = sound.frames_for(self.shared.format)?;
        Ok(NewVoice { frames, gain })
    }

    /// Plays `sound` at once, mixed over whatever else is playing, at `gain`
    /// (1.0 for as recorded), as the sound `id`. Its end is told once: when it
    /// has played, or at once where no device can play it.
    ///
    /// # Errors
    ///
    /// [`NotPushed`]: the sound is not played, and its end is not told, so the
    /// caller ends it.
    pub fn play(&mut self, id: UtteranceId, sound: &Sound, gain: f32) -> Result<(), NotPushed> {
        let voice = self.voice(sound, gain)?;
        self.push(Record::Play { sound: id, voice })
    }

    /// Plays on `output` from here on, and tells `answer` whether it opened. All that
    /// the mixer holds and is not paused is lost. Where it does not open, the device
    /// before is played on again.
    ///
    /// # Errors
    ///
    /// [`NotPushed`]: nothing changes, which `answer` has been told.
    pub fn change_device(
        &mut self,
        output: OutputDevice,
        answer: DeviceAnswer,
    ) -> Result<(), NotPushed> {
        self.push(Record::Device(DeviceChoice { output, answer }))
    }

    /// Keeps the device awake for `seconds` once what plays now, or is played from here
    /// on, has ended. A time that runs already keeps its end.
    ///
    /// # Errors
    ///
    /// [`NotPushed`]: nothing changes.
    pub fn keep_awake(&mut self, seconds: AwakeSeconds) -> Result<(), NotPushed> {
        self.push(Record::Awake(awake_time(seconds)))
    }
}
