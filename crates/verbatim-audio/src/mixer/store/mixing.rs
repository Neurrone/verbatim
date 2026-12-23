//! A source's frames and sounds mixed into what the device is given.

use verbatim_model::UtteranceEnding;

use super::{Kind, SEGMENTS, Segment, SourceState, Voice, VoiceState, voice_len, voice_len_of};
use crate::mixer::records::VoiceSound;
use crate::{AudioError, DeviceFormat};

impl SourceState {
    /// The device changed to `channels` channels: nothing of the old format
    /// is held any more ([`end_all`](Self::end_all) came first).
    pub(crate) fn set_channels(&mut self, channels: usize) {
        self.channels = channels;
    }

    /// Whether a sound waits to be converted to the device's format.
    pub(crate) fn unconverted(&self) -> bool {
        self.voices.iter().any(|voice| {
            voice.state == VoiceState::Waiting && matches!(voice.sound, VoiceSound::Recorded(_))
        })
    }

    /// Converts every sound that waited for a device to `format`, of format
    /// generation `generation`, on the recovery path, since it allocates. One
    /// that cannot be converted is let go of, failing the utterance it is, and
    /// its error given.
    pub(crate) fn convert(&mut self, format: DeviceFormat, generation: u64) -> Vec<AudioError> {
        let mut errors = Vec::new();
        for index in 0..self.voices.len() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
            let VoiceSound::Recorded(recorded) = &voice.sound else {
                continue;
            };
            if voice.state == VoiceState::Retired {
                continue;
            }
            match recorded.frames_for(format) {
                Ok(frames) => {
                    voice.sound = VoiceSound::Converted {
                        frames,
                        format: generation,
                    };
                }
                Err(error) => {
                    voice.state = VoiceState::Retired;
                    let its = voice.utterance.filter(|_| voice.ends);
                    let at = self
                        .tracked
                        .iter()
                        .position(|tracked| Some(tracked.utterance) == its);
                    if let Some(at) = at {
                        let tracked = self.tracked.remove(at);
                        let ending = Kind::Ended(UtteranceEnding::Failed(error.to_string()));
                        self.end_now(tracked.utterance, tracked.trace_id, ending);
                    }
                    errors.push(error);
                }
            }
        }
        errors
    }

    /// Frames written and not yet mixed.
    fn unmixed(&self) -> u64 {
        self.write_end.saturating_sub(self.mixed_end)
    }

    /// Whether `voice`'s utterance is still being written. Until it is
    /// not, the voice is mixed only alongside the utterance's own audio, so
    /// every frame of that audio is heard at its place under the sound,
    /// whenever it was synthesized: a sound placed between words starts
    /// with the next word, and the word does not slip past the sound's end
    /// because playback reached the sound before the word was written. Once
    /// the utterance has written all its audio, the sound plays on past it.
    fn still_written(&self, voice: &Voice) -> bool {
        voice.utterance.is_some_and(|utterance| {
            self.tracked
                .iter()
                .any(|tracked| tracked.utterance == utterance && tracked.writing)
        })
    }

    /// Frames that may be mixed now, with the next mix written at mix
    /// position `written`: the audio written and not yet mixed, or further
    /// while a voice it has reached plays on and its utterance has written
    /// all its audio ([`Self::still_written`]); none while paused, or while
    /// it keeps track of as many runs as it can.
    pub(crate) fn mixable(&self, written: u64) -> u64 {
        if self.paused || self.segments.len() == SEGMENTS {
            return 0;
        }
        let channels = self.channels;
        self.voices
            .iter()
            .map(|voice| {
                let Some(len) = voice_len(voice, channels) else {
                    return 0;
                };
                match voice.state {
                    VoiceState::Retired => 0,
                    _ if self.still_written(voice) => 0,
                    VoiceState::Waiting
                        if voice.trigger >= self.mixed_end && voice.trigger <= self.write_end =>
                    {
                        voice
                            .trigger
                            .saturating_sub(self.mixed_end)
                            .saturating_add(len)
                    }
                    VoiceState::Waiting => 0,
                    VoiceState::Resume { heard } => len.saturating_sub(heard),
                    VoiceState::Playing { start } => {
                        start.saturating_add(len).saturating_sub(written)
                    }
                }
            })
            .fold(self.unmixed(), u64::max)
    }

    /// Whether the source has an utterance still being written.
    /// Whether the next frame to mix is of an utterance still being
    /// written: the one registered last at or before it, as an utterance's
    /// frames follow the one registered before it.
    pub(crate) fn next_still_written(&self) -> bool {
        self.tracked
            .iter()
            .rev()
            .find(|tracked| tracked.start <= self.mixed_end)
            .is_some_and(|tracked| tracked.writing)
    }

    /// Starts the voices the next mix reaches, which takes `data` frames of
    /// the source's own audio to mix position `written` onward: a voice
    /// resuming starts with the first of them, and a waiting voice where its
    /// place is among them, or at their end when that is all the audio
    /// written and its utterance has no more to write
    /// ([`Self::still_written`]).
    fn start_voices(&mut self, written: u64, data: u64) {
        let (mixed_end, write_end) = (self.mixed_end, self.write_end);
        let mixed_to = mixed_end.saturating_add(data);
        for index in 0..self.voices.len() {
            let writing = self
                .voices
                .get(index)
                .is_some_and(|voice| self.still_written(voice));
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
            match voice.state {
                VoiceState::Resume { heard } => {
                    voice.state = VoiceState::Playing {
                        start: written.saturating_sub(heard),
                    };
                }
                VoiceState::Waiting
                    if voice.trigger >= mixed_end
                        && (voice.trigger < mixed_to
                            || (voice.trigger == write_end
                                && mixed_to == write_end
                                && !writing)) =>
                {
                    voice.state = VoiceState::Playing {
                        start: written.saturating_add(voice.trigger.saturating_sub(mixed_end)),
                    };
                }
                VoiceState::Waiting | VoiceState::Playing { .. } | VoiceState::Retired => {}
            }
        }
    }

    /// Adds the playing voices' frames for mix positions `written` onward
    /// to `mix`.
    fn mix_voices(&self, written: u64, mix: &mut [f32]) {
        let channels = self.channels;
        let end = written.saturating_add(voice_len_of(mix.len(), channels));
        // A frame count as an index into interleaved samples.
        let samples = |frames: u64| {
            usize::try_from(frames)
                .unwrap_or(usize::MAX)
                .saturating_mul(channels)
        };
        for voice in &self.voices {
            let (VoiceState::Playing { start }, VoiceSound::Converted { frames, .. }) =
                (voice.state, &voice.sound)
            else {
                continue;
            };
            let from = start.max(written);
            let to = start
                .saturating_add(voice_len_of(frames.len(), channels))
                .min(end);
            if from >= to {
                continue;
            }
            let out = samples(from.saturating_sub(written));
            let input = samples(from.saturating_sub(start));
            let count = samples(to.saturating_sub(from));
            // Both runs are `count` long, since `to` is within the mix and
            // the voice, so the zip ends with them.
            let mixed = mix.iter_mut().skip(out);
            let sounding = frames.iter().skip(input);
            for (sample, frame) in mixed.zip(sounding).take(count) {
                *sample += frame * voice.gain;
            }
        }
    }

    /// Mixes the source's next frames, up to `frames`, into `mix`, which
    /// goes to mix positions from `written`, recording which of its frames
    /// went where.
    pub(crate) fn mix_into(&mut self, frames: u64, written: u64, mix: &mut [f32]) {
        if self.mixable(written) == 0 {
            return;
        }
        let channels = self.channels;
        self.resumed = false;
        let take = self.unmixed().min(frames);
        self.start_voices(written, take);
        self.mix_voices(written, mix);
        if take == 0 {
            return;
        }
        let offset = self.sample_index(self.mixed_end);
        let count = usize::try_from(take)
            .unwrap_or(usize::MAX)
            .saturating_mul(channels);
        // `take` is at most the frames unmixed, all of them in `data`.
        let end = offset.saturating_add(count).min(self.data.len());
        let data = self.data.range(offset.min(end)..end);
        for (out, sample) in mix.iter_mut().zip(data) {
            *out += sample;
        }
        let source_start = self.mixed_end;
        match self.segments.back_mut() {
            Some(last)
                if last.mix_start.saturating_add(last.len) == written
                    && last.source_start.saturating_add(last.len) == source_start =>
            {
                last.len = last.len.saturating_add(take);
            }
            _ => self.segments.push_back(Segment {
                source_start,
                mix_start: written,
                len: take,
            }),
        }
        self.mixed_end = self.mixed_end.saturating_add(take);
    }

    /// Holds the source where it is, or lets it go on.
    pub(crate) fn set_paused(&mut self, paused: bool) {
        self.resumed = self.paused && !paused;
        self.paused = paused;
    }

    /// Whether an utterance is in the middle of playing: some of its frames
    /// have already gone to the device, and more are still being written or
    /// waiting to be mixed. An utterance whose first frames have not been
    /// mixed yet is starting, not in the middle.
    pub(crate) fn mid_utterance(&self) -> bool {
        if self.paused || self.resumed {
            return false;
        }
        self.tracked.iter().any(|tracked| {
            self.mixed_end > tracked.start && (tracked.writing || self.unmixed() > 0)
        })
    }

    /// Whether any start waits for the device's clock.
    pub(crate) fn awaits_clock(&self) -> bool {
        !self.awaiting_clock.is_empty()
    }
}
