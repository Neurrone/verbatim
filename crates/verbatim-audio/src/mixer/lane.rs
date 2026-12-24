//! A lane of sounds, played at once.

use std::sync::Arc;

use rtrb::Producer;
use verbatim_model::UtteranceId;

use super::Shared;
use super::part_lane::NotPushed;
use super::records::{NewVoice, Record};
use crate::{AudioError, Sound};

/// One thread's lane of sounds to one source. Its pushes never wait: a
/// sound that finds the lane full is refused.
pub struct Lane {
    pub(super) shared: Arc<Shared>,
    pub(super) records: Producer<Record>,
}

impl Lane {
    /// Pushes `record` and wakes the audio thread.
    pub(super) fn push(&mut self, record: Record) -> Result<(), NotPushed> {
        if self.shared.stopped() {
            return Err(NotPushed::Stopped);
        }
        self.records.push(record).map_err(|_full| NotPushed::Full)?;
        (self.shared.waker)();
        Ok(())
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
}
