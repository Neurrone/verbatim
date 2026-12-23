//! The lane of speech: utterances, their audio, their marks and their ends.

use std::ops::ControlFlow;
use std::sync::atomic::Ordering;

use verbatim_model::{SpeechMark, TraceId, UtteranceId};

use super::lane::Lane;
use super::records::{Block, Framing, NO_DEVICE, Record};
use super::{Published, record_generation, source_capacity};
use crate::convert::Converter;
use crate::numbers::count_u64;
use crate::{AudioError, DeviceFormat, PcmFormat, Sound};

/// The synth thread's lane to the speech source: utterances registered,
/// their audio converted to the device format on this thread, marks,
/// sounds, endings and failures. It keeps the source no more than a device
/// queue and [`AHEAD_MS`](super::AHEAD_MS) ahead of what has played, waiting on the
/// source's room event when it is.
pub struct SpeechLane {
    pub(super) lane: Lane,
    pub(super) converter: Option<ActiveConverter>,
    /// Frames pushed, in all.
    pub(super) pushed: u64,
    /// The utterance registered last, with the cancel generation it was
    /// registered under.
    pub(super) utterance: Option<(UtteranceId, u64)>,
    /// The frames of the write under way, converted.
    pub(super) converted: Vec<f32>,
}

/// A converter, tied to the format generation and utterance it was built
/// for, with how that generation's frames are cut into blocks.
pub(super) struct ActiveConverter {
    generation: u64,
    utterance: UtteranceId,
    converter: Converter,
    framing: Framing,
}

impl SpeechLane {
    /// Registers `utterance`, which will be written next, under the
    /// source's cancel generation `generation`, the one current when it
    /// was handed on. From here until its [`PlaybackEvent::Ended`](super::PlaybackEvent::Ended), the
    /// mixer owns its ending; one registered after a cancel raised the
    /// generation ends cancelled at once.
    pub fn register(&mut self, utterance: UtteranceId, trace_id: TraceId, generation: u64) {
        self.utterance = Some((utterance, generation));
        let _ = self.lane.push_waiting(Record::Register {
            utterance,
            trace_id,
            generation,
        });
    }

    /// Whether `utterance` still accepts audio: it is the one registered
    /// last, the source has not been cancelled since, and the device format
    /// is the one its audio was converted for.
    fn accepts(&self, utterance: UtteranceId, generation: Option<u64>) -> bool {
        let registered = self.utterance.is_some_and(|(registered, cancel)| {
            registered == utterance
                && self.lane.source.cancel_generation.load(Ordering::Acquire) <= cancel
        });
        let format = generation.is_none_or(|generation| match self.lane.shared.format() {
            Published::Open {
                generation: published,
                ..
            } => record_generation(published) == generation,
            Published::Opening | Published::Absent => false,
        });
        registered && format && !self.lane.shared.stopped()
    }

    /// The device's format and its generation, waited for while the device
    /// first opens. `Break` when `utterance` is not to be written: it no longer
    /// accepts audio, or no device can play, which fails it.
    fn opened(&mut self, utterance: UtteranceId) -> ControlFlow<(), (u64, DeviceFormat)> {
        loop {
            match self.lane.shared.format() {
                Published::Open { generation, format } => {
                    return ControlFlow::Continue((record_generation(generation), format));
                }
                Published::Absent => {
                    self.fail(utterance, NO_DEVICE.to_owned());
                    return ControlFlow::Break(());
                }
                Published::Opening => {
                    if !self.accepts(utterance, None) {
                        return ControlFlow::Break(());
                    }
                    self.lane.source.wait_for_room()?;
                }
            }
        }
    }

    /// Writes PCM for `utterance`, waiting while the device first opens and
    /// while the source is too far ahead of playback.
    ///
    /// Returns `Break` when the utterance no longer accepts audio: it was
    /// cancelled or failed, it was never registered, no device can play, or the
    /// mixer stopped.
    pub fn write(
        &mut self,
        utterance: UtteranceId,
        format: PcmFormat,
        samples: &[i16],
    ) -> ControlFlow<()> {
        let (generation, device) = self.opened(utterance)?;
        let reusable = self.converter.take().filter(|active| {
            active.generation == generation && active.converter.source() == format
        });
        let mut active = if let Some(mut active) = reusable {
            if active.utterance != utterance {
                // A new utterance: whatever the last one left in the
                // converter (it was cut off before finishing) is dropped.
                active.converter.finish(&mut Vec::new());
                active.utterance = utterance;
            }
            active
        } else {
            // The published format is parsed here, where a lane first meets
            // it.
            let Some(framing) = Framing::of(device.channels.get()) else {
                let reason = format!("no device format to write to: {} channels", device.channels);
                self.fail(utterance, reason);
                return ControlFlow::Break(());
            };
            match Converter::new(format, device) {
                Ok(converter) => ActiveConverter {
                    generation,
                    utterance,
                    converter,
                    framing,
                },
                Err(error) => {
                    self.fail(utterance, error.to_string());
                    return ControlFlow::Break(());
                }
            }
        };
        let mut converted = std::mem::take(&mut self.converted);
        converted.clear();
        active.converter.push(samples, &mut converted);
        let framing = active.framing;
        self.converter = Some(active);
        let flow = self.append(utterance, generation, device, framing, &converted);
        self.converted = converted;
        flow
    }

    /// Pushes `frames`, converted for format generation `generation` of
    /// `format`, in pieces as room allows.
    fn append(
        &mut self,
        utterance: UtteranceId,
        generation: u64,
        format: DeviceFormat,
        framing: Framing,
        frames: &[f32],
    ) -> ControlFlow<()> {
        let channels = framing.channels();
        let per_block = count_u64(framing.block_frames().get());
        let capacity = source_capacity(format);
        let mut offset = 0;
        loop {
            if !self.accepts(utterance, Some(generation)) {
                return ControlFlow::Break(());
            }
            if offset >= frames.len() {
                return ControlFlow::Continue(());
            }
            let held = self
                .pushed
                .saturating_sub(self.lane.source.released.load(Ordering::Acquire));
            let room = capacity.saturating_sub(held);
            let left = count_u64(frames.len().saturating_sub(offset) / channels);
            let wanted = left.min(capacity / 2).max(1);
            // The lane's free records, in frames, a block to each.
            let ring = count_u64(self.lane.records.slots()).saturating_mul(per_block);
            if room.min(ring) < wanted || self.lane.records.is_full() {
                self.lane.source.wait_for_room()?;
                continue;
            }
            let take = room.min(ring).min(left);
            let count = usize::try_from(take)
                .unwrap_or(usize::MAX)
                .saturating_mul(channels.get());
            let Some(piece) = offset
                .checked_add(count)
                .and_then(|end| frames.get(offset..end))
            else {
                // `take` is at most the frames left, so this never happens.
                return ControlFlow::Break(());
            };
            // `take` frames fit the lane's free records, one block each.
            let mut rest = piece;
            while !rest.is_empty() {
                let (block, left) = Block::fill(rest, framing);
                rest = left;
                let frames = block.frames();
                let samples = block.samples().len();
                let record = Record::Frames {
                    utterance,
                    format: generation,
                    block,
                };
                if self.lane.push(record).is_err() {
                    return ControlFlow::Break(());
                }
                self.pushed = self.pushed.saturating_add(frames);
                offset = offset.saturating_add(samples);
            }
        }
    }

    /// Records index mark `mark` at the current end of `utterance`'s audio.
    pub fn mark(&mut self, utterance: UtteranceId, mark: SpeechMark) {
        // The mark goes after the frames converted so far. A few frames can
        // still be inside the resampler; they belong before the mark, so the
        // mark is heard up to a few milliseconds early.
        let _ = self.lane.push_waiting(Record::Mark { utterance, mark });
    }

    /// Places `sound` at the current end of `utterance`'s audio, as
    /// [`mark`](Self::mark) places a mark: it starts when playback reaches
    /// that place and plays on over the audio that follows, at `gain` (1.0
    /// for as recorded). Until the utterance is finished it is mixed only
    /// alongside the utterance's own audio, so what follows its place is
    /// heard under it at its place however late it was synthesized: playback
    /// that reaches the place first waits there for that audio, or for
    /// [`finish`](Self::finish). It belongs to the utterance: failing the
    /// utterance drops it, and a cancel stops it. It does not delay the
    /// utterance's ending, which comes when its own audio has played.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when no device can play, and
    /// [`AudioError::Stream`] when the sound cannot be converted to the device's
    /// format.
    pub fn sound(
        &mut self,
        utterance: UtteranceId,
        sound: &Sound,
        gain: f32,
    ) -> Result<(), AudioError> {
        let voice = self.lane.voice(sound, gain)?;
        let _ = self.lane.push_waiting(Record::Sound { utterance, voice });
        Ok(())
    }

    /// Ends `utterance`'s audio: it completes once the device has played
    /// its last frame. The finish is pushed whatever became of the
    /// converter's tail, so an utterance the audio thread still tracks is
    /// always ended.
    pub fn finish(&mut self, utterance: UtteranceId) {
        let mut tail = Vec::new();
        let mut format = None;
        if let Some(active) = self.converter.as_mut()
            && active.utterance == utterance
        {
            active.converter.finish(&mut tail);
            format = Some((active.generation, active.framing));
        }
        if let Some((generation, framing)) = format
            && !tail.is_empty()
            && let Published::Open {
                generation: published,
                format: device,
            } = self.lane.shared.format()
            && record_generation(published) == generation
        {
            let _ = self.append(utterance, generation, device, framing, &tail);
        }
        let _ = self.lane.push_waiting(Record::Finish { utterance });
    }

    /// Ends `utterance` as failed, discarding whatever of it has not
    /// played.
    pub fn fail(&mut self, utterance: UtteranceId, reason: String) {
        let _ = self.lane.push_waiting(Record::Fail { utterance, reason });
    }
}
