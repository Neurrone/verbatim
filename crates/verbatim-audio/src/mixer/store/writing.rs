//! What a producer's records do to a source: a part registered, written,
//! marked and finished, and a sound played.

use rtrb::Producer;
use verbatim_model::{SpeechMark, UtteranceId};

use super::{Kind, Owner, Pending, SourceState, Tracked, Voice, VoiceState};
use crate::mixer::part_lane::OutputGeneration;
use crate::mixer::records::{Block, NewVoice, Outbound, SoundEnd};

impl SourceState {
    /// What is tracked of `part`, if it still accepts frames.
    fn writing(&mut self, part: OutputGeneration) -> Option<&mut Tracked> {
        self.tracked
            .iter_mut()
            .find(|tracked| tracked.part == part && tracked.writing)
    }

    /// Takes `block`'s frames of `part`, or lets them go when it no longer
    /// accepts frames.
    pub(crate) fn frames(&mut self, part: OutputGeneration, block: &Block) {
        let write_end = self.write_end;
        let Some(tracked) = self.writing(part) else {
            return;
        };
        if !tracked.started {
            tracked.started = true;
            self.events.push_back(Pending {
                position: write_end,
                part,
                kind: Kind::Start,
            });
        }
        self.data.extend(block.samples().iter().copied());
        self.write_end = self.write_end.saturating_add(block.frames());
    }

    /// Records index mark `mark` at the current end of `part`'s audio.
    pub(crate) fn mark(&mut self, part: OutputGeneration, mark: SpeechMark) {
        let position = self.write_end;
        if self.writing(part).is_some() {
            self.events.push_back(Pending {
                position,
                part,
                kind: Kind::Mark(mark),
            });
        }
    }

    /// Adds `voice` at the current end of `part`'s audio while it still accepts
    /// frames; otherwise its frames leave at once.
    pub(crate) fn sound(
        &mut self,
        part: OutputGeneration,
        voice: NewVoice,
        out: &mut Producer<Outbound>,
    ) {
        if self.writing(part).is_some() {
            self.add(Owner::Part(part), voice);
        } else {
            let _ = out.push(Outbound::Sound(voice.frames));
        }
    }

    /// Plays `voice` at once as `sound`, whose end is told.
    pub(crate) fn play(&mut self, sound: UtteranceId, voice: NewVoice) {
        self.add(Owner::Sound(sound), voice);
    }

    fn add(&mut self, owner: Owner, voice: NewVoice) {
        self.voices.push(Voice {
            owner,
            trigger: self.write_end,
            frames: voice.frames,
            gain: voice.gain,
            state: VoiceState::Waiting,
        });
    }

    /// Ends `part`'s audio: it completes once the device has played
    /// its last frame.
    pub(crate) fn finish(&mut self, part: OutputGeneration) {
        let position = self.write_end;
        if let Some(tracked) = self.writing(part) {
            tracked.writing = false;
            self.events.push_back(Pending {
                position,
                part,
                kind: Kind::End,
            });
        }
    }

    /// Lets go of all that is held, each sound ending as `how` says: once its
    /// parts are lost for want of a device that can play, and at shutdown.
    /// Endings already pending stay, and each room asked back is given back.
    pub(crate) fn end_all(&mut self, how: SoundEnd) {
        self.tracked.clear();
        for pending in self.events.drain(..) {
            if let Kind::Room(room) = pending.kind {
                self.returned.push_back(room);
            }
        }
        for voice in &mut self.voices {
            voice.retire(how, &mut self.ended);
        }
    }
}
