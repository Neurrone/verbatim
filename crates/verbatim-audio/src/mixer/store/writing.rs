//! What a producer's records do to a source: a part registered, written,
//! marked and finished.

use rtrb::Producer;
use verbatim_model::SpeechMark;

use super::{Behind, Holds, Kind, Pending, SourceState, Tracked, Voice, VoiceState};
use crate::mixer::part_lane::OutputGeneration;
use crate::mixer::records::{Block, NewVoice, Outbound};

impl SourceState {
    /// What is tracked of `part`, if it still accepts frames.
    fn writing(&mut self, part: OutputGeneration) -> Option<&mut Tracked> {
        self.tracked
            .iter_mut()
            .find(|tracked| tracked.part == part && tracked.writing)
    }

    /// `part`, if it still accepts frames, is given audio or a sound, as `more`
    /// says: whether it is. Its start is queued with the first of either, which
    /// plays at one place, since a sound before any audio is mixed only with the
    /// audio that follows.
    fn holds(&mut self, part: OutputGeneration, more: Holds) -> bool {
        let position = self.write_end;
        let Some(tracked) = self.writing(part) else {
            return false;
        };
        let held = tracked.holds;
        if held != Holds::Audio {
            tracked.holds = more;
        }
        if held == Holds::Nothing {
            self.events.push_back(Pending {
                position,
                part,
                kind: Kind::Start,
            });
        }
        true
    }

    /// What of `part` stands before what comes next, if it still accepts frames.
    fn behind(&mut self, part: OutputGeneration) -> Option<Behind> {
        Some(match self.writing(part)?.holds {
            Holds::Nothing | Holds::Audio => Behind::Frames,
            Holds::Sounds => Behind::Sounds,
        })
    }

    /// Takes `block`'s frames of `part`, or lets them go when it no longer
    /// accepts frames.
    pub(crate) fn frames(&mut self, part: OutputGeneration, block: &Block) {
        if !self.holds(part, Holds::Audio) {
            return;
        }
        self.data.extend(block.samples().iter().copied());
        self.write_end = self.write_end.saturating_add(block.frames());
    }

    /// Records index mark `mark` at the current end of `part`'s audio.
    pub(crate) fn mark(&mut self, part: OutputGeneration, mark: SpeechMark) {
        let position = self.write_end;
        if let Some(behind) = self.behind(part) {
            self.events.push_back(Pending {
                position,
                part,
                kind: Kind::Mark(mark, behind),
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
        if self.holds(part, Holds::Sounds) {
            // One with nothing to play is over at once.
            let state = if voice.frames.len() < self.channels.get() {
                VoiceState::Retired
            } else {
                VoiceState::Waiting
            };
            self.voices.push(Voice {
                part,
                trigger: self.write_end,
                frames: voice.frames,
                gain: voice.gain,
                state,
            });
        } else {
            let _ = out.push(Outbound::Sound(voice.frames));
        }
    }

    /// Ends what `part` holds: it completes once the device has played the last
    /// frame of its audio, or of its sounds where it has none.
    pub(crate) fn finish(&mut self, part: OutputGeneration) {
        let position = self.write_end;
        let Some(behind) = self.behind(part) else {
            return;
        };
        if let Some(tracked) = self.writing(part) {
            tracked.writing = false;
        }
        self.events.push_back(Pending {
            position,
            part,
            kind: Kind::End(behind),
        });
    }

    /// Lets go of all that is held: once its
    /// parts are lost for want of a device that can play, and at shutdown.
    /// Each room asked back is given back.
    pub(crate) fn end_all(&mut self) {
        self.tracked.clear();
        for pending in self.events.drain(..) {
            if let Kind::Room(room) = pending.kind {
                self.returned.push_back(room);
            }
        }
        for voice in &mut self.voices {
            voice.state = VoiceState::Retired;
        }
    }
}
