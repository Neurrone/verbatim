//! The key line: the keys the keyboard hook held or deferred that Core has
//! yet to send, in the hook's order (`docs/design/rewrite/design.md`, "What
//! Core may ask"). It is the reducer's own, written as keys arrive, as a job
//! passes its key or ends, and as a held key's time runs out.

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::Duration;

use verbatim_input::state::VK_MASK;
use verbatim_input::{Act, HookedKey, KeySpeechEffect, Verdict};
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_model::{GestureId, KeySeq};
use verbatim_protocol::peer::Time;

use super::commands::{self, Refused, Resolved, SayAllAtPress, SayAllMode};
use super::reducer::Input;
use super::tickets::{Due, Notice};
use crate::core::{Core, NotSend};

/// How long after its press a held key is sent if no job has passed it, so
/// the keyboard stays alive.
pub(crate) const RELEASE_AFTER: Duration = Duration::from_millis(150);

/// A key press, as the keyboard hook reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    /// Its number.
    pub(super) key: KeySeq,
    /// The stroke the hook held back, if it did.
    pub(super) held: Option<HeldStroke>,
    /// When the hook saw it.
    pub(super) at: Time,
    /// What the hook decided it does to speech, which the shell has done.
    pub(super) speech: KeySpeech,
    /// Whether the hook counts the key a modifier (NVDA's `isModifier`,
    /// `keyboardHandler.py` 553 to 554): the Verbatim modifier, or Shift,
    /// Control, Alt or a Windows key.
    pub(super) modifier: bool,
}

impl Press {
    /// The press numbered `key`, which the hook saw at `at`, with the stroke
    /// it held back, if it did, its effect on speech `speech`, and whether
    /// the hook counts it a `modifier`.
    #[must_use]
    pub const fn new(
        key: KeySeq,
        held: Option<HeldStroke>,
        at: Time,
        speech: KeySpeech,
        modifier: bool,
    ) -> Self {
        Self {
            key,
            held,
            at,
            speech,
            modifier,
        }
    }
}

/// What a key press does to speech, as the keyboard hook decides it and
/// the shell carries it out at once (NVDA's `speechEffectWhenExecuted`,
/// `keyboardHandler.py` 719 to 738).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySpeech {
    /// It cuts speech, and stops say-all in turn, as NVDA queues
    /// `speech.cancelSpeech` ahead of the key's script (`inputCore.py` 584
    /// to 603).
    Cancels,
    /// It pauses or resumes speech: Shift on its own.
    TogglesPause,
    /// It leaves speech alone: a volume key, a key Windows does not know,
    /// or a typed character, Shift or Enter with their interrupt off.
    Untouched,
}

/// Say-all's state carried from a modifier's press to the next key's
/// (`inputCore.py` 571 to 581): a modifier pressed while say-all read lets
/// the key it is held with be stamped as pressed in say-all, though the
/// modifier's own cut has stopped it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Carry {
    /// Nothing is carried.
    #[default]
    None,
    /// A modifier was pressed while say-all read in this mode.
    // TODO(port): NVDA carries only whether say-all read
    // (`lastModifierWasInSayAll`), and `willSayAllResume` compares the
    // command's mode with `lastSayAllMode` as the script runs
    // (`scriptHandler.py` 256 to 261), which outlives the run; this carries
    // the mode at the modifier until say-all's record keeps its `LastRun`.
    InSayAll(SayAllMode),
}

/// A key the hook held back, kept in the queue with its press's job. Dropping
/// it, as every ending of the job does, sends the key, unless it was dropped
/// or sent already.
#[derive(Debug)]
pub(crate) struct HeldKey {
    key: KeySeq,
    drops: Sender<Notice>,
}

impl HeldKey {
    pub(super) const fn new(key: KeySeq, drops: Sender<Notice>) -> Self {
        Self { key, drops }
    }

    /// Its number.
    pub(super) const fn number(&self) -> KeySeq {
        self.key
    }
}

impl Drop for HeldKey {
    fn drop(&mut self) {
        // With the reducer gone there is nothing left to send it.
        let _ = self.drops.send(Notice::Key(self.key));
    }
}

/// What became of a held key while its job waited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyState {
    /// It is still to be sent.
    Held,
    /// It was sent.
    Sent,
    /// It will never be sent.
    Dropped,
}

/// One place in the line.
#[derive(Debug)]
enum InLine {
    /// A held key, which holds the line until it is sent.
    Held {
        key: KeySeq,
        stroke: HeldStroke,
        _release: Due,
    },
    /// A key that goes once no held key is ahead of it.
    Follows(SentTransition),
    /// A held key that will never be sent. It holds nothing, and stays for
    /// its job to find until the job ends.
    Dropped(KeySeq),
}

/// The line of keys, and say-all's state carried from a modifier.
#[derive(Debug, Default)]
pub struct KeyLine {
    line: VecDeque<InLine>,
    carry: Carry,
    _not_send: NotSend,
}

impl KeyLine {
    /// A key arrived, a `modifier` or not, with say-all as `reads` then: a
    /// modifier carries say-all's state unless one is carried already, and
    /// any other key takes what is carried (`inputCore.py` 571 to 581).
    pub(super) fn arrived(&mut self, modifier: bool, reads: SayAllAtPress) {
        self.carry = match (modifier, self.carry, reads) {
            (true, Carry::None, SayAllAtPress::Running(mode)) => Carry::InSayAll(mode),
            (true, carry, _) => carry,
            (false, _, _) => Carry::None,
        };
    }

    /// The mode say-all read in as a modifier still carried was pressed.
    pub(super) const fn carried(&self) -> Option<SayAllMode> {
        match self.carry {
            Carry::InSayAll(mode) => Some(mode),
            Carry::None => None,
        }
    }

    /// What became of the held key `key`, whose job has not ended.
    #[must_use]
    pub fn state(&self, key: KeySeq) -> KeyState {
        let found = self.line.iter().find_map(|place| match place {
            InLine::Held { key: held, .. } if *held == key => Some(KeyState::Held),
            InLine::Dropped(dropped) if *dropped == key => Some(KeyState::Dropped),
            InLine::Held { .. } | InLine::Follows(_) | InLine::Dropped(_) => None,
        });
        // A sent key has left the line.
        found.unwrap_or(KeyState::Sent)
    }

    /// The hook held `key` back, to be sent at `release` at the latest.
    pub(super) fn hold(&mut self, key: KeySeq, stroke: HeldStroke, release: Due) {
        self.line.push_back(InLine::Held {
            key,
            stroke,
            _release: release,
        });
    }

    /// The hook deferred a key behind a held one; what may go now.
    pub(super) fn defer(&mut self, stroke: Stroke, pressed: bool) -> Vec<SentTransition> {
        let key = SentTransition::Deferred { stroke, pressed };
        self.line.push_back(InLine::Follows(key));
        self.ready()
    }

    /// The running job passes `key`, and with it every held key ahead, each
    /// a paused job's; what may go now, up to the next held key.
    pub(super) fn pass(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.release(|held| held <= key);
        self.ready()
    }

    /// Every held key ahead of the running job's `key`, each a paused job's,
    /// goes, so that what the job sends in its key's place follows them; what
    /// may go now, up to `key`.
    pub(super) fn ahead_of(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.release(|held| held < key);
        self.ready()
    }

    /// The job of `key` ended, or its time ran out; what may go now.
    pub(super) fn let_go(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.line
            .retain(|place| !matches!(place, InLine::Dropped(dropped) if *dropped == key));
        self.release(|held| held == key);
        self.ready()
    }

    /// The running job consumes its held key `key`, which is never sent;
    /// what became of it before. The keys behind it go at the next
    /// [`KeyLine::ready`].
    pub(super) fn consume(&mut self, key: KeySeq) -> KeyState {
        let state = self.state(key);
        for place in &mut self.line {
            if matches!(place, InLine::Held { key: held, .. } if *held == key) {
                *place = InLine::Dropped(key);
            }
        }
        state
    }

    /// Lets the held keys that `which` names be sent.
    fn release(&mut self, which: impl Fn(KeySeq) -> bool) {
        for place in &mut self.line {
            if let InLine::Held { key, stroke, .. } = place
                && which(*key)
            {
                *place = InLine::Follows(SentTransition::Held(stroke.clone()));
            }
        }
    }

    /// Drops every key not yet sent.
    pub(super) fn reset(&mut self) {
        self.line.retain_mut(|place| {
            if let InLine::Held { key, .. } = place {
                *place = InLine::Dropped(*key);
            }
            matches!(place, InLine::Dropped(_))
        });
    }

    /// Exit: the line is dropped, and what releases the keys Windows still
    /// has down: each key whose last transition in the line is a release,
    /// in the order of those releases. A held key counts as a release,
    /// since sending it would send its press and its release, its own
    /// release having been swallowed; a key whose last transition is a
    /// deferred press is down under the user's finger; a character typed as
    /// Unicode leaves no key down.
    pub(super) fn exit(&mut self) -> Vec<SentTransition> {
        let mut last: Vec<(Stroke, bool)> = Vec::new();
        for place in std::mem::take(&mut self.line) {
            let (stroke, pressed) = match place {
                InLine::Held { stroke, .. } | InLine::Follows(SentTransition::Held(stroke)) => {
                    (stroke.stroke, false)
                }
                InLine::Follows(SentTransition::Deferred { stroke, pressed }) => (stroke, pressed),
                InLine::Dropped(_) => continue,
            };
            if stroke.is_unicode() {
                continue;
            }
            // Moved to the end, so the releases go in the order of the last.
            last.retain(|(earlier, _)| earlier.vk != stroke.vk);
            last.push((stroke, pressed));
        }
        last.into_iter()
            .filter(|&(_, pressed)| !pressed)
            .map(|(stroke, _)| SentTransition::Deferred {
                stroke,
                pressed: false,
            })
            .collect()
    }

    /// Takes what no held key is ahead of: what may go now.
    pub(super) fn ready(&mut self) -> Vec<SentTransition> {
        let mut sent = Vec::new();
        let mut held = false;
        for place in std::mem::take(&mut self.line) {
            held |= matches!(place, InLine::Held { .. });
            match place {
                InLine::Follows(key) if !held => sent.push(key),
                place @ (InLine::Held { .. } | InLine::Follows(_) | InLine::Dropped(_)) => {
                    self.line.push_back(place);
                }
            }
        }
        sent
    }
}

/// What a key the keyboard hook decided comes to in Core's inputs, as Core
/// takes it, in Core's thread, against the records stepped so far: its
/// press, resolved by `command` (`commands::resolve` but in tests) when
/// the hook named a gesture, or as a key it names nothing for
/// (`commands::unmapped`), or as passing when it is the Verbatim modifier
/// swallowed alone; then the transition deferred behind a held key, or a
/// gesture's mask, the unknown key pressed and released, as the hook passes
/// it on behind the gesture (`docs/nvda/input.md`, "What a key press does
/// to speech"). The hook has carried out the press's effect on speech.
pub fn hooked(
    core: &Core,
    hooked: &HookedKey,
    command: fn(&Core, &GestureId) -> Resolved,
) -> Vec<Input> {
    let (event, decision) = (hooked.event(), hooked.decision());
    let stroke = |sequence| Stroke {
        vk: event.vk,
        scan_code: event.scan_code,
        extended: event.extended,
        sequence,
    };
    let mut inputs = Vec::new();
    if hooked.reaches_core() {
        let held = match decision.verdict() {
            // Its modifiers are down already.
            Verdict::Hold(place) => Some(HeldStroke {
                stroke: stroke(place),
                modifiers: Vec::new(),
            }),
            Verdict::Pass | Verdict::Swallow | Verdict::Defer(_) => None,
        };
        let speech = match decision.speech {
            Some(KeySpeechEffect::Cancel) => KeySpeech::Cancels,
            Some(KeySpeechEffect::TogglePause) => KeySpeech::TogglesPause,
            None => KeySpeech::Untouched,
        };
        let at = Time(hooked.at_us());
        let press = Press::new(hooked.key(), held, at, speech, decision.modifier);
        let named = decision.emitted().or(decision.observed());
        let resolved = match named {
            Some(raised) => command(core, &raised.gesture),
            None if decision.verdict() == Verdict::Swallow => Resolved::Refused(Refused::Passes),
            None => Resolved::Refused(commands::unmapped(event.vk)),
        };
        inputs.push(Input::Pressed(press, resolved));
    }
    if let Verdict::Defer(place) = decision.verdict() {
        inputs.push(Input::Deferred {
            stroke: stroke(place),
            pressed: event.pressed,
        });
    }
    if let Act::Gesture {
        mask: Some((press, release)),
        ..
    } = decision.act
    {
        for (place, pressed) in [(press, true), (release, false)] {
            inputs.push(Input::Deferred {
                stroke: Stroke {
                    vk: VK_MASK,
                    scan_code: 0,
                    extended: false,
                    sequence: place,
                },
                pressed,
            });
        }
    }
    inputs
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
    use verbatim_protocol::peer::Time;

    use super::*;
    use crate::machinery::tickets::{Timed, Timers};

    fn stroke(vk: u16) -> Stroke {
        Stroke {
            vk,
            scan_code: 0,
            extended: false,
            sequence: 0,
        }
    }

    fn released(vk: u16) -> SentTransition {
        SentTransition::Deferred {
            stroke: stroke(vk),
            pressed: false,
        }
    }

    /// The exit releases each key whose last transition in the line is a
    /// release, a held key counting as one, in the order of those
    /// releases; not a key still down, nor a character typed as Unicode.
    #[test]
    fn the_exit_releases_the_keys_held_down() {
        let (drops, _dropped) = channel();
        let mut timers = Timers::new(drops);
        let mut line = KeyLine::default();
        let key = KeySeq::new(1);
        let held = HeldStroke {
            stroke: stroke(65),
            modifiers: Vec::new(),
        };
        line.hold(key, held, timers.at(Time(0), Timed::Key(key)));
        let unicode = Stroke {
            vk: verbatim_model::stroke::VK_PACKET,
            ..stroke(0x41)
        };
        for (stroke, pressed) in [
            (stroke(66), true),
            (stroke(67), false),
            (stroke(66), false),
            (stroke(68), true),
            (unicode, false),
        ] {
            assert_eq!(line.defer(stroke, pressed), []);
        }
        assert_eq!(line.exit(), [released(65), released(67), released(66)]);
        assert_eq!(line.ready(), [], "the line is dropped");
    }
}
