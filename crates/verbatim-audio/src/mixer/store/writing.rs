//! What a producer's records do to a source: an utterance registered, written,
//! marked, finished, failed or cancelled.

use rtrb::Producer;
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

use super::{Kind, Owner, Pending, SourceState, Tracked, Voice, VoiceState};
use crate::mixer::records::{Block, Key, NewVoice, Outbound};

impl SourceState {
    /// What is tracked as `key`, if it still accepts frames.
    fn writing(&mut self, key: Key) -> Option<&mut Tracked> {
        self.tracked
            .iter_mut()
            .find(|tracked| tracked.owner.key() == key && tracked.writing)
    }

    /// Ends `utterance` at once with `ending`, of a kind that fires at once,
    /// before every event pending.
    pub(super) fn end_now(&mut self, utterance: UtteranceId, trace_id: TraceId, ending: Kind) {
        self.events.push_front(Pending {
            position: 0,
            owner: Owner::Utterance(utterance, trace_id),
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
            owner: Owner::Utterance(utterance, trace_id),
            generation,
            start: self.write_end,
            writing: true,
            started: false,
        });
    }

    /// Takes `block`'s frames of `key`, or discards them when it no longer
    /// accepts frames.
    pub(crate) fn frames(&mut self, key: Key, block: &Block) {
        let frames = block.frames();
        let write_end = self.write_end;
        let Some(tracked) = self.writing(key) else {
            self.release_count(frames);
            return;
        };
        if !tracked.started {
            tracked.started = true;
            let owner = tracked.owner;
            self.events.push_back(Pending {
                position: write_end,
                owner,
                kind: Kind::Start,
            });
        }
        self.data.extend(block.samples().iter().copied());
        self.write_end = self.write_end.saturating_add(frames);
    }

    /// Records index mark `mark` at the current end of `key`'s audio.
    pub(crate) fn mark(&mut self, key: Key, mark: SpeechMark) {
        let position = self.write_end;
        if let Some(tracked) = self.writing(key) {
            let owner = tracked.owner;
            self.events.push_back(Pending {
                position,
                owner,
                kind: Kind::Mark(mark),
            });
        }
    }

    /// Adds `voice` at the current end of the source's audio, for
    /// `key` (`None` for a sound played at once), when what it names
    /// still accepts frames; otherwise its frames leave at once.
    pub(crate) fn voice(
        &mut self,
        key: Option<Key>,
        voice: NewVoice,
        out: &mut Producer<Outbound>,
    ) {
        let accepted = key.is_none_or(|key| self.writing(key).is_some());
        if !accepted {
            let _ = out.push(Outbound::Sound(voice.frames));
            return;
        }
        self.voices.push(Voice {
            key,
            ends: false,
            trigger: self.write_end,
            frames: voice.frames,
            gain: voice.gain,
            state: VoiceState::Waiting,
        });
    }

    /// Plays `voice` at once as `utterance`, which ends when it has played
    /// to its end.
    pub(crate) fn play_to_end(
        &mut self,
        utterance: UtteranceId,
        trace_id: TraceId,
        voice: NewVoice,
    ) {
        self.tracked.push(Tracked {
            owner: Owner::Utterance(utterance, trace_id),
            generation: self.generation,
            start: self.write_end,
            writing: false,
            started: true,
        });
        self.voices.push(Voice {
            key: Some(Key::Utterance(utterance)),
            ends: true,
            trigger: self.write_end,
            frames: voice.frames,
            gain: voice.gain,
            state: VoiceState::Waiting,
        });
    }

    /// Ends `key`'s audio: it completes once the device has played
    /// its last frame.
    pub(crate) fn finish(&mut self, key: Key) {
        let position = self.write_end;
        if let Some(tracked) = self.writing(key) {
            tracked.writing = false;
            let owner = tracked.owner;
            self.events.push_back(Pending {
                position,
                owner,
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
            .position(|tracked| tracked.owner.key() == Key::Utterance(utterance))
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
        let owner = tracked.owner;
        // The failing utterance is the one being written, so it is the last
        // in the source: everything of it not yet played goes.
        self.truncate(tracked.start.max(self.mixed_end));
        self.events.retain(|pending| pending.owner != owner);
        self.retire_voices(|voice| voice.key == Some(owner.key()));
        self.events.push_front(Pending {
            position: 0,
            owner,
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
            let cancelled = tracked
                .iter()
                .any(|tracked| tracked.owner == pending.owner && tracked.generation < generation);
            if cancelled && !matches!(pending.kind, Kind::Ended(_) | Kind::Unplayable) {
                return false;
            }
            if pending.position >= spared
                && !matches!(pending.kind, Kind::Ended(_) | Kind::Unplayable)
            {
                pending.position = pending.position.saturating_sub(removed);
            }
            true
        });
        // Voices: the cancelled utterances' and those played at once go.
        let tracked = &self.tracked;
        let cancelled = |voice: &Voice| {
            voice.key.is_none_or(|key| {
                tracked
                    .iter()
                    .any(|tracked| tracked.owner.key() == key && tracked.generation < generation)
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
                if let Owner::Utterance(utterance, trace_id) = tracked.owner {
                    let ending = Kind::Ended(UtteranceEnding::Cancelled);
                    self.end_now(utterance, trace_id, ending);
                }
            } else if tracked.start >= spared {
                tracked.start = tracked.start.saturating_sub(removed);
            }
        }
        self.write_end = self.write_end.saturating_sub(removed);
        self.mixed_end = self.mixed_end.min(self.write_end);
    }

    /// Ends every utterance not yet ended as `ending` says, discarding all
    /// audio not yet played and every sound: for want of a device that can
    /// play, and at shutdown. Endings already pending stay.
    /// A part has no ending to tell.
    pub(crate) fn end_all(&mut self, ending: impl Fn() -> Kind) {
        let cut = self.mixed_end;
        self.truncate(cut);
        let returned = &mut self.returned;
        self.events.retain(|pending| {
            // A room is given back whatever became of what is before it.
            if let Kind::Room(room) = pending.kind {
                returned.push_back(room);
            }
            matches!(pending.kind, Kind::Ended(_) | Kind::Unplayable)
        });
        self.retire_voices(|_| true);
        while let Some(tracked) = self.tracked.pop() {
            if let Owner::Utterance(utterance, trace_id) = tracked.owner {
                self.end_now(utterance, trace_id, ending());
            }
        }
    }
}
