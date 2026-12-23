//! What a producer's records do to a source: an utterance registered, written,
//! marked, finished, failed or cancelled.

use rtrb::Producer;
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

use super::{Kind, Pending, SourceState, Tracked, Voice, VoiceState};
use crate::mixer::records::{Block, NewVoice, Outbound, Unplayable};

impl SourceState {
    /// The tracked utterance `utterance`, if it still accepts frames.
    fn writing(&mut self, utterance: UtteranceId) -> Option<&mut Tracked> {
        self.tracked
            .iter_mut()
            .find(|tracked| tracked.utterance == utterance && tracked.writing)
    }

    /// Ends `utterance` at once with `ending`, of a kind that fires at once,
    /// before every event pending.
    pub(super) fn end_now(&mut self, utterance: UtteranceId, trace_id: TraceId, ending: Kind) {
        self.events.push_front(Pending {
            position: 0,
            utterance,
            trace_id,
            kind: ending,
        });
    }

    /// Registers `utterance` under cancel generation `generation`: ended
    /// cancelled at once when the source has been cancelled since.
    pub(crate) fn register(&mut self, utterance: UtteranceId, trace_id: TraceId, generation: u64) {
        if generation < self.generation {
            let ending = Kind::Ended(UtteranceEnding::Cancelled);
            self.end_now(utterance, trace_id, ending);
            return;
        }
        self.tracked.push(Tracked {
            utterance,
            trace_id,
            generation,
            start: self.write_end,
            writing: true,
            started: false,
        });
    }

    /// Takes `block`'s frames of `utterance`, or discards them when the utterance no longer accepts frames or `current` is
    /// false (they are in a device format no longer in use). Frames in an
    /// old format for an utterance still being written fail it: it was
    /// registered after the device changed format, its audio converted
    /// before, and none of it can play.
    pub(crate) fn frames(&mut self, utterance: UtteranceId, block: &Block, current: bool) {
        let frames = block.frames();
        if !current {
            self.release_count(frames);
            self.outdated(utterance);
            return;
        }
        let write_end = self.write_end;
        let Some(tracked) = self.writing(utterance) else {
            self.release_count(frames);
            return;
        };
        if !tracked.started {
            tracked.started = true;
            let trace_id = tracked.trace_id;
            self.events.push_back(Pending {
                position: write_end,
                utterance,
                trace_id,
                kind: Kind::Start,
            });
        }
        self.data.extend(block.samples().iter().copied());
        self.write_end = self.write_end.saturating_add(frames);
    }

    /// Ends `utterance` as failed, if it still accepts frames: some of it is in
    /// a device format no longer in use, and cannot play.
    fn outdated(&mut self, utterance: UtteranceId) {
        if let Some(index) = self
            .tracked
            .iter()
            .position(|tracked| tracked.utterance == utterance && tracked.writing)
        {
            self.end_failed(index, Kind::Unplayable(Unplayable::FormatChanged));
        }
    }

    /// Records index mark `mark` at the current end of `utterance`'s audio.
    pub(crate) fn mark(&mut self, utterance: UtteranceId, mark: SpeechMark) {
        let position = self.write_end;
        if let Some(tracked) = self.writing(utterance) {
            let trace_id = tracked.trace_id;
            self.events.push_back(Pending {
                position,
                utterance,
                trace_id,
                kind: Kind::Mark(mark),
            });
        }
    }

    /// Adds `voice` at the current end of the source's audio, for
    /// `utterance` (`None` for a sound played at once), when its utterance
    /// still accepts frames; otherwise its frames leave at once. So do they
    /// when `current` is false (they are in a device format no longer in use),
    /// which fails an utterance that still accepts frames, as its own frames
    /// in that format do ([`frames`](Self::frames)).
    pub(crate) fn voice(
        &mut self,
        utterance: Option<UtteranceId>,
        voice: NewVoice,
        current: bool,
        out: &mut Producer<Outbound>,
    ) {
        let accepted = utterance.is_none_or(|utterance| self.writing(utterance).is_some());
        if !accepted || !current {
            let _ = out.push(Outbound::Sound(voice.sound));
            if let Some(utterance) = utterance {
                self.outdated(utterance);
            }
            return;
        }
        self.voices.push(Voice {
            utterance,
            ends: false,
            trigger: self.write_end,
            sound: voice.sound,
            gain: voice.gain,
            state: VoiceState::Waiting,
        });
    }

    /// Plays `voice` at once as `utterance`, which ends when it has played
    /// to its end; when `current` is false, its frames leave and the
    /// utterance fails at once, as nothing of it can play.
    pub(crate) fn play_to_end(
        &mut self,
        utterance: UtteranceId,
        trace_id: TraceId,
        voice: NewVoice,
        current: bool,
        out: &mut Producer<Outbound>,
    ) {
        if !current {
            let _ = out.push(Outbound::Sound(voice.sound));
            let kind = Kind::Unplayable(Unplayable::FormatChanged);
            self.end_now(utterance, trace_id, kind);
            return;
        }
        self.tracked.push(Tracked {
            utterance,
            trace_id,
            generation: self.generation,
            start: self.write_end,
            writing: false,
            started: true,
        });
        self.voices.push(Voice {
            utterance: Some(utterance),
            ends: true,
            trigger: self.write_end,
            sound: voice.sound,
            gain: voice.gain,
            state: VoiceState::Waiting,
        });
    }

    /// Ends `utterance`'s audio: it completes once the device has played
    /// its last frame.
    pub(crate) fn finish(&mut self, utterance: UtteranceId) {
        let position = self.write_end;
        if let Some(tracked) = self.writing(utterance) {
            tracked.writing = false;
            let trace_id = tracked.trace_id;
            self.events.push_back(Pending {
                position,
                utterance,
                trace_id,
                kind: Kind::End,
            });
        }
    }

    /// Ends `utterance` as failed for `reason`, discarding whatever of it
    /// has not played, after the device's queue was discarded. Gives the
    /// reason back when the utterance had already ended.
    pub(crate) fn fail(&mut self, utterance: UtteranceId, reason: String) -> Option<String> {
        let Some(index) = self
            .tracked
            .iter()
            .position(|tracked| tracked.utterance == utterance)
        else {
            return Some(reason);
        };
        self.end_failed(index, Kind::Ended(UtteranceEnding::Failed(reason)));
        None
    }

    /// Ends the tracked utterance at `index` at once with `ending`, a
    /// failure, discarding whatever of it has not played.
    fn end_failed(&mut self, index: usize, ending: Kind) {
        let tracked = self.tracked.remove(index);
        let utterance = tracked.utterance;
        // The failing utterance is the one being written, so it is the last
        // in the source: everything of it not yet played goes.
        self.truncate(tracked.start.max(self.mixed_end));
        self.events.retain(|pending| pending.utterance != utterance);
        self.retire_voices(|voice| voice.utterance == Some(utterance));
        self.events.push_front(Pending {
            position: 0,
            utterance,
            trace_id: tracked.trace_id,
            kind: ending,
        });
    }

    /// Ends every utterance registered under a cancel generation older than
    /// `generation` as cancelled, after the device's queue was discarded:
    /// their frames not yet played, their events, their voices and every
    /// voice played at once go, and the utterances registered since keep
    /// their audio, moved up to where the cancelled audio began.
    pub(crate) fn cancel_older(&mut self, generation: u64) {
        let spared = self
            .tracked
            .iter()
            .find(|tracked| tracked.generation >= generation)
            .map_or(self.write_end, |tracked| tracked.start);
        let from = self.mixed_end.max(self.data_start);
        let removed = spared.saturating_sub(from);
        if removed > 0 {
            let start = self.sample_index(from);
            let end = self.sample_index(spared);
            self.data.drain(start..end);
            self.release_count(removed);
        }
        // Events: the cancelled utterances' go; the rest move up.
        let tracked = &self.tracked;
        self.events.retain_mut(|pending| {
            let cancelled = tracked.iter().any(|tracked| {
                tracked.utterance == pending.utterance && tracked.generation < generation
            });
            if cancelled && !matches!(pending.kind, Kind::Ended(_) | Kind::Unplayable(_)) {
                return false;
            }
            if pending.position >= spared
                && !matches!(pending.kind, Kind::Ended(_) | Kind::Unplayable(_))
            {
                pending.position = pending.position.saturating_sub(removed);
            }
            true
        });
        // Voices: the cancelled utterances' and those played at once go.
        let tracked = &self.tracked;
        let cancelled = |voice: &Voice| {
            voice.utterance.is_none_or(|utterance| {
                tracked.iter().any(|tracked| {
                    tracked.utterance == utterance && tracked.generation < generation
                })
            })
        };
        for voice in &mut self.voices {
            if voice.state != VoiceState::Retired && cancelled(voice) {
                voice.state = VoiceState::Retired;
            } else if voice.state == VoiceState::Waiting && voice.trigger >= spared {
                voice.trigger = voice.trigger.saturating_sub(removed);
            }
        }
        // The utterances: ended in the order registered, before every
        // event pending.
        for index in (0..self.tracked.len()).rev() {
            let Some(tracked) = self.tracked.get_mut(index) else {
                continue;
            };
            if tracked.generation < generation {
                let tracked = self.tracked.remove(index);
                self.end_now(
                    tracked.utterance,
                    tracked.trace_id,
                    Kind::Ended(UtteranceEnding::Cancelled),
                );
            } else if tracked.start >= spared {
                tracked.start = tracked.start.saturating_sub(removed);
            }
        }
        self.write_end = self.write_end.saturating_sub(removed);
        self.mixed_end = self.mixed_end.min(self.write_end);
    }

    /// Ends every utterance not yet ended as `ending` says, discarding all
    /// audio not yet played and every sound: for a device that changed format,
    /// for none that can play, and at shutdown. Endings already pending stay.
    pub(crate) fn end_all(&mut self, ending: impl Fn() -> Kind) {
        let cut = self.mixed_end;
        self.truncate(cut);
        self.events
            .retain(|pending| matches!(pending.kind, Kind::Ended(_) | Kind::Unplayable(_)));
        self.retire_voices(|_| true);
        while let Some(tracked) = self.tracked.pop() {
            self.events.push_front(Pending {
                position: 0,
                utterance: tracked.utterance,
                trace_id: tracked.trace_id,
                kind: ending(),
            });
        }
    }
}
