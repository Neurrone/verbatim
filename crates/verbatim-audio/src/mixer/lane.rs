//! A lane of sounds, played at once.

use std::ops::ControlFlow;
use std::sync::Arc;

use rtrb::Producer;
use verbatim_model::{TraceId, UtteranceId};

use super::records::{NO_DEVICE, NewVoice, Record, VoiceSound};
use super::{Published, Shared, SourceShared, record_generation};
use crate::{AudioError, Sound};

/// Why a lane refused a record.
#[expect(
    clippy::large_enum_variant,
    reason = "a record carries its block of frames by value, so nothing is boxed for the audio thread to free"
)]
pub(super) enum Refused {
    /// The mixer has stopped.
    Stopped,
    /// The lane is full; the record is given back.
    Full(Record),
}

/// One thread's lane of sounds to one source. Its pushes never wait: a
/// sound that finds the lane full is refused.
pub struct Lane {
    pub(super) shared: Arc<Shared>,
    pub(super) source: Arc<SourceShared>,
    pub(super) records: Producer<Record>,
}

impl Lane {
    /// Pushes `record` and wakes the audio thread.
    #[expect(
        clippy::result_large_err,
        reason = "a full lane gives the record back, block and all, for the producer to push again"
    )]
    pub(super) fn push(&mut self, record: Record) -> Result<(), Refused> {
        if self.shared.stopped() {
            return Err(Refused::Stopped);
        }
        self.records.push(record).map_err(|error| match error {
            rtrb::PushError::Full(record) => Refused::Full(record),
        })?;
        (self.shared.waker)();
        Ok(())
    }

    /// `sound` in the device format now, with the format generation to name
    /// it by, or as recorded while the device first opens.
    pub(super) fn voice(&self, sound: &Sound, gain: f32) -> Result<NewVoice, AudioError> {
        let sound = match self.shared.format() {
            Published::Open { generation, format } => VoiceSound::Converted {
                frames: sound.frames_for(format)?,
                format: record_generation(generation),
            },
            Published::Opening => VoiceSound::Recorded(sound.recorded()),
            Published::Absent => return Err(AudioError::Device(NO_DEVICE.to_owned())),
        };
        Ok(NewVoice { sound, gain })
    }

    /// Plays `sound` at once, mixed over whatever else is playing, at `gain`
    /// (1.0 for as recorded): for a source that carries only sounds, such as
    /// the earcons of events. A cancel of the source stops it. While the device
    /// opens it waits, and is dropped if none can.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when no device can play, and
    /// [`AudioError::Stream`] when the sound cannot be converted to the
    /// device's format, or when the lane is full or the mixer stopped: the
    /// sound is not played.
    pub fn play(&mut self, sound: &Sound, gain: f32) -> Result<(), AudioError> {
        let voice = self.voice(sound, gain)?;
        self.push(Record::Play { voice })
            .map_err(|refused| refusal(&refused))
    }

    /// Plays `sound` at once, as [`play`](Self::play) does, as the utterance
    /// `utterance`, which ends when the sound has played to its end, or at
    /// once when it cannot play: for a sound whose end is waited for, or that
    /// is to be told not to have played.
    ///
    /// # Errors
    ///
    /// As [`play`](Self::play); the utterance then never ends, so the
    /// caller ends it.
    pub fn play_to_end(
        &mut self,
        utterance: UtteranceId,
        trace_id: TraceId,
        sound: &Sound,
        gain: f32,
    ) -> Result<(), AudioError> {
        let voice = self.voice(sound, gain)?;
        self.push(Record::PlayToEnd {
            utterance,
            trace_id,
            voice,
        })
        .map_err(|refused| refusal(&refused))
    }

    /// Pushes `record`, waiting on the source's room event while the lane
    /// is full. `Break` when the mixer has stopped.
    pub(super) fn push_waiting(&mut self, mut record: Record) -> ControlFlow<()> {
        loop {
            match self.push(record) {
                Ok(()) => return ControlFlow::Continue(()),
                Err(Refused::Stopped) => return ControlFlow::Break(()),
                Err(Refused::Full(back)) => {
                    record = back;
                    self.source.wait_for_room()?;
                }
            }
        }
    }
}

/// The error for a refused sound.
fn refusal(refused: &Refused) -> AudioError {
    AudioError::Stream(
        match refused {
            Refused::Stopped => "the mixer has stopped",
            Refused::Full(_) => "the mixer's lane is full",
        }
        .to_owned(),
    )
}
