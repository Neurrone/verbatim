//! The unsent keys: the keys the keyboard hook held or deferred that Core has
//! yet to send, in the hook's order (ADR 0007, "The rewrite", "How Core asks the readers"). It is the reducer's own, written as keys arrive, as a job
//! passes its key or ends, and as a held key's time runs out.

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::Duration;

use verbatim_input::state::VK_MASK;
use verbatim_input::{Act, HookedKey, KeySpeechEffect, RaisedGesture, Verdict};
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_model::{GestureId, KeySeq};
use verbatim_protocol::peer::Time;

use super::commands::{self, Refused, Resolved, SayAllAtPress, SayAllMode};
use crate::core::{Core, NotSend};
use crate::machinery::jobs::tickets::{Due, Notice};
use crate::machinery::reducer::Input;

/// How long after its press a held key is sent if no job has passed it, so
/// the keyboard stays alive.
pub(crate) const RELEASE_AFTER: Duration = Duration::from_millis(150);

/// A key press, as the keyboard hook reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    /// Its number.
    pub(super) key: KeySeq,
    /// Whether it has gone to the application.
    pub(super) goes: Goes,
    /// When the hook saw it.
    pub(super) at: Time,
    /// What the hook decided it does to speech, which the shell has done.
    pub(super) speech: KeySpeech,
    /// Whether the hook counts the key a modifier (NVDA's `isModifier`,
    /// `keyboardHandler.py` 553 to 554): the Verbatim modifier, or Shift,
    /// Control, Alt or a Windows key.
    pub(super) modifier: bool,
    /// The gesture the hook named, if it named one, which the log tells.
    pub(super) gesture: Option<RaisedGesture>,
}

impl Press {
    /// The press numbered `key`, which the hook saw at `at` and which `goes`
    /// so, with its effect on speech `speech`, and whether the hook counts it
    /// a `modifier`.
    #[must_use]
    pub const fn new(key: KeySeq, goes: Goes, at: Time, speech: KeySpeech, modifier: bool) -> Self {
        Self {
            key,
            goes,
            at,
            speech,
            modifier,
            gesture: None,
        }
    }

    /// The same press, which the hook named `gesture`.
    #[must_use]
    pub fn named(self, gesture: RaisedGesture) -> Self {
        Self {
            gesture: Some(gesture),
            ..self
        }
    }
}

/// Whether a press has gone to the application as Core is told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goes(pub(super) Went);

/// What [`Goes`] says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Went {
    Now,
    Held(HeldStroke),
    NotNow,
}

impl Goes {
    /// The hook passed it on.
    pub const NOW: Self = Self(Went::Now);
    /// It has not gone: it is swallowed for good, or deferred behind a held
    /// key, whose [`Input::Deferred`] comes next.
    pub const NOT_NOW: Self = Self(Went::NotNow);

    /// The hook held it back, for Core to send or drop.
    #[must_use]
    pub const fn held(stroke: HeldStroke) -> Self {
        Self(Went::Held(stroke))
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct HeldKey {
    key: KeySeq,
    #[serde(with = "crate::machinery::saved::notices")]
    drops: Sender<Notice>,
}

impl HeldKey {
    pub(super) const fn new(key: KeySeq, drops: Sender<Notice>) -> Self {
        Self { key, drops }
    }

    /// Its number.
    pub(in crate::machinery) const fn number(&self) -> KeySeq {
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

/// One place among the unsent keys.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Place {
    /// A held key, which holds back those behind it until it is sent.
    Held {
        key: KeySeq,
        stroke: HeldStroke,
        _release: Due,
    },
    /// A key that goes once no held key is ahead of it, with its press's
    /// number if it is a press that is no modifier's.
    Follows(SentTransition, Option<KeySeq>),
    /// A held key that will never be sent. It holds nothing, and stays for
    /// its job to find until the job ends.
    Dropped(KeySeq),
}

/// The places of the unsent keys: whole, or taken out by a change that a
/// panic unwound through, so torn and never sent (ADR 0010, "The guardian").
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Unsent {
    /// The places, in order.
    Whole(VecDeque<Place>),
    /// Out in a change, or a change panicked with them out.
    Taken,
}

impl Default for Unsent {
    fn default() -> Self {
        Self::Whole(VecDeque::new())
    }
}

/// The keys yet to be sent, in order, say-all's state carried from a
/// modifier, and how many switches away from the user's input desktop
/// dropped them.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct UnsentKeys {
    unsent: Unsent,
    /// The newest press, no modifier's, that went to the application.
    newest_sent: KeySeq,
    carry: Carry,
    /// How many times Core handled a switch away, wrapping: the hook's
    /// view carries it, and the hook forgets its keys down when it changes
    /// (`HookForeground::desktop_switches`). Written only with the dropping
    /// of the keys ([`UnsentKeys::switched_away`]).
    switches_away: u32,
    _not_send: NotSend,
}

impl UnsentKeys {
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

    /// Press `key`, no modifier's, went to the application.
    pub(super) fn went(&mut self, key: KeySeq) {
        self.newest_sent = self.newest_sent.max(key);
    }

    /// The newest press, no modifier's, that went to the application: none
    /// that is still held or behind a held one, or that a command took. A
    /// chord a command sends in its key's place is not counted.
    pub(in crate::machinery) const fn newest_sent(&self) -> KeySeq {
        self.newest_sent
    }

    /// How many switches away from the user's input desktop Core handled.
    pub(crate) const fn switches_away(&self) -> u32 {
        self.switches_away
    }

    /// The mode say-all read in as a modifier still carried was pressed.
    pub(super) const fn carried(&self) -> Option<SayAllMode> {
        match self.carry {
            Carry::InSayAll(mode) => Some(mode),
            Carry::None => None,
        }
    }

    /// The places, none once taken.
    fn places(&self) -> impl Iterator<Item = &Place> {
        let places = match &self.unsent {
            Unsent::Whole(places) => Some(places),
            Unsent::Taken => None,
        };
        places.into_iter().flatten()
    }

    /// Runs `change` on the places: the one way they are written. They are
    /// taken out for it, leaving [`Unsent::Taken`], and put back when it
    /// returns, so a panic inside it leaves them taken and a panic anywhere
    /// else leaves them whole (Claude, 2026-12-18).
    fn change<R>(&mut self, change: impl FnOnce(&mut VecDeque<Place>) -> R) -> R {
        match std::mem::replace(&mut self.unsent, Unsent::Taken) {
            Unsent::Whole(mut places) => {
                let changed = change(&mut places);
                self.unsent = Unsent::Whole(places);
                changed
            }
            // Only a panic inside a change leaves them taken, and Core's
            // thread steps nothing after it, so this is never reached; were
            // it, the change would find no key, and they would stay taken.
            Unsent::Taken => change(&mut VecDeque::new()),
        }
    }

    /// What became of the held key `key`, whose job has not ended.
    #[must_use]
    pub fn state(&self, key: KeySeq) -> KeyState {
        let found = self.places().find_map(|place| match place {
            Place::Held { key: held, .. } if *held == key => Some(KeyState::Held),
            Place::Dropped(dropped) if *dropped == key => Some(KeyState::Dropped),
            Place::Held { .. } | Place::Follows(..) | Place::Dropped(_) => None,
        });
        // A sent key has no place any more.
        found.unwrap_or(KeyState::Sent)
    }

    /// The hook held `key` back, to be sent at `release` at the latest.
    pub(super) fn hold(&mut self, key: KeySeq, stroke: HeldStroke, release: Due) {
        self.change(|places| {
            places.push_back(Place::Held {
                key,
                stroke,
                _release: release,
            });
        });
    }

    /// The hook deferred a key behind a held one, the press `key` if it is
    /// one that is no modifier's; what may go now.
    pub(in crate::machinery) fn defer(
        &mut self,
        (stroke, pressed): (Stroke, bool),
        key: Option<KeySeq>,
    ) -> Vec<SentTransition> {
        let sent = SentTransition::Deferred { stroke, pressed };
        self.send(|places| places.push_back(Place::Follows(sent, key)))
    }

    /// Runs `change` on the places; what may go now.
    fn send(&mut self, change: impl FnOnce(&mut VecDeque<Place>)) -> Vec<SentTransition> {
        let ready = self.change(|places| {
            change(places);
            ready(places)
        });
        let sent = ready.into_iter().map(|(sent, key)| {
            if let Some(key) = key {
                self.went(key);
            }
            sent
        });
        sent.collect()
    }

    /// The running job passes `key`, and with it every held key ahead, each
    /// a paused job's; what may go now, up to the next held key.
    pub(in crate::machinery) fn pass(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.send(|places| release(places, |held| held <= key))
    }

    /// Every held key ahead of the running job's `key`, each a paused job's,
    /// goes, so that what the job sends in its key's place follows them; what
    /// may go now, up to `key`.
    pub(super) fn ahead_of(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.send(|places| release(places, |held| held < key))
    }

    /// The job of `key` ended, or its time ran out; what may go now.
    pub(super) fn let_go(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.send(|places| {
            places.retain(|place| !matches!(place, Place::Dropped(dropped) if *dropped == key));
            release(places, |held| held == key);
        })
    }

    /// The running job consumes its held key `key`, which is never sent;
    /// what became of it before. The keys behind it go at the next
    /// [`UnsentKeys::ready`].
    pub(super) fn consume(&mut self, key: KeySeq) -> KeyState {
        let state = self.state(key);
        self.change(|places| {
            for place in places {
                if matches!(place, Place::Held { key: held, .. } if *held == key) {
                    *place = Place::Dropped(key);
                }
            }
        });
        state
    }

    /// A switch away from the user's input desktop: every key not yet sent
    /// is dropped, since none was for the desktop in front, and the switch
    /// is counted, in one call, so that the count and the dropping cannot
    /// be made apart (Claude, 2026-12-18).
    pub(in crate::machinery) fn switched_away(&mut self) {
        self.switches_away = self.switches_away.wrapping_add(1);
        self.change(|places| {
            places.retain_mut(|place| {
                if let Place::Held { key, .. } = place {
                    *place = Place::Dropped(*key);
                }
                matches!(place, Place::Dropped(_))
            });
        });
    }

    /// Exit: every unsent key is dropped, and the keys to release if
    /// Windows still has them down: each key whose last transition here is
    /// a release, in the order of those releases. A held key counts as a
    /// release, since sending it would send its press and its release, its
    /// own release having been swallowed; a key whose last transition is a
    /// deferred press is down under the user's finger; a character typed as
    /// Unicode leaves no key down.
    pub(in crate::machinery) fn exit(&mut self) -> Vec<Stroke> {
        self.change(|places| {
            let mut last: Vec<(Stroke, bool)> = Vec::new();
            for place in std::mem::take(places) {
                let (stroke, pressed) = match place {
                    Place::Held { stroke, .. }
                    | Place::Follows(SentTransition::Held(stroke), _) => (stroke.stroke, false),
                    Place::Follows(SentTransition::Deferred { stroke, pressed }, _) => {
                        (stroke, pressed)
                    }
                    Place::Dropped(_) => continue,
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
                .map(|(stroke, _)| stroke)
                .collect()
        })
    }

    /// Takes what no held key is ahead of: what may go now.
    pub(super) fn ready(&mut self) -> Vec<SentTransition> {
        self.send(|_| ())
    }

    /// Core's end: every held stroke and deferred transition still unsent,
    /// in order, when the keys are whole, and nothing when a panic tore
    /// them; a dropped key gives nothing. They are taken, so a second call
    /// gives nothing. They leave no key down ([`released_at_end`]).
    pub(in crate::machinery) fn take_at_end(&mut self) -> Vec<SentTransition> {
        match std::mem::replace(&mut self.unsent, Unsent::Taken) {
            Unsent::Whole(places) => released_at_end(
                places
                    .into_iter()
                    .filter_map(|place| match place {
                        Place::Held { stroke, .. } => Some(SentTransition::Held(stroke)),
                        Place::Follows(sent, _) => Some(sent),
                        Place::Dropped(_) => None,
                    })
                    .collect(),
            ),
            Unsent::Taken => Vec::new(),
        }
    }

    /// A change that panics, as a defect inside one would.
    #[cfg(test)]
    fn panic_in_change(&mut self) {
        self.change(|_| panic!("a change of the unsent keys panicked"));
    }
}

/// Core's end leaves no key down
/// (`books/dev/src/explanation/design/containment.md`, "A panic on the hook's
/// thread"): `sent`, followed by the release of each key a deferred press in
/// it leaves down, the last pressed first. Core's end ends the process and
/// its hook, so nothing would swallow the key's physical release and its
/// press would stay down system-wide, every key after it shifted when it
/// is Shift; a physical release arriving later is a harmless extra key-up
/// (Claude, 2026-12-20). A held key's sending releases it, and a character
/// typed as Unicode leaves no key down, as at the exit
/// ([`UnsentKeys::exit`]).
fn released_at_end(mut sent: Vec<SentTransition>) -> Vec<SentTransition> {
    let mut down: Vec<Stroke> = Vec::new();
    for transition in &sent {
        let (stroke, pressed) = match transition {
            SentTransition::Held(held) => (held.stroke, false),
            SentTransition::Deferred { stroke, pressed } => (*stroke, *pressed),
        };
        if stroke.is_unicode() {
            continue;
        }
        down.retain(|earlier| earlier.vk != stroke.vk);
        if pressed {
            down.push(stroke);
        }
    }
    sent.extend(
        down.into_iter()
            .rev()
            .map(|stroke| SentTransition::Deferred {
                stroke,
                pressed: false,
            }),
    );
    sent
}

/// Lets the held keys among `places` that `which` names be sent.
fn release(places: &mut VecDeque<Place>, which: impl Fn(KeySeq) -> bool) {
    for place in places {
        if let Place::Held { key, stroke, .. } = place
            && which(*key)
        {
            *place = Place::Follows(SentTransition::Held(stroke.clone()), Some(*key));
        }
    }
}

/// Takes from `places` what no held key is ahead of: what may go now, each
/// with its press's number, as [`Place::Follows`] has it.
fn ready(places: &mut VecDeque<Place>) -> Vec<(SentTransition, Option<KeySeq>)> {
    let mut sent = Vec::new();
    let mut held = false;
    for place in std::mem::take(places) {
        held |= matches!(place, Place::Held { .. });
        match place {
            Place::Follows(transition, key) if !held => sent.push((transition, key)),
            place @ (Place::Held { .. } | Place::Follows(..) | Place::Dropped(_)) => {
                places.push_back(place);
            }
        }
    }
    sent
}

/// What a key the keyboard hook decided comes to in Core's inputs, as Core
/// takes it, in Core's thread, against the records stepped so far: its
/// press, resolved by `command` (`commands::resolve` but in tests) when
/// the hook named a gesture, or as a key it names nothing for
/// (`commands::unmapped`), or as passing when it is the Verbatim modifier
/// swallowed alone; then the transition deferred behind a held key, or a
/// gesture's mask, the unknown key pressed and released, as the hook passes
/// it on behind the gesture, as NVDA sends the unknown key before a
/// gesture's script (`nvda/source/keyboardHandler.py` 755 to 769,
/// `executeScript`). The hook has carried out the press's effect on speech.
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
        let goes = match &decision.act {
            // A modifier's release can reach the application ahead of it, so
            // it names its own, for the shell to press those not down.
            Act::Held { gesture, place } => {
                Goes::held(HeldStroke::of(&gesture.gesture, stroke(*place)))
            }
            Act::Reaches { place: None, .. } | Act::Shared { place: None } => Goes::NOW,
            Act::Reaches { place: Some(_), .. }
            | Act::Shared { place: Some(_) }
            | Act::Swallowed
            | Act::Gesture { .. } => Goes::NOT_NOW,
        };
        let speech = match decision.speech {
            Some(KeySpeechEffect::Cancel) => KeySpeech::Cancels,
            Some(KeySpeechEffect::TogglePause) => KeySpeech::TogglesPause,
            None => KeySpeech::Untouched,
        };
        let at = Time(hooked.at_us());
        let press = Press::new(hooked.key(), goes, at, speech, decision.modifier);
        let named = decision.emitted().or(decision.observed());
        let resolved = match named {
            Some(raised) => command(core, &raised.gesture),
            None if decision.verdict() == Verdict::Swallow => Resolved::Refused(Refused::Passes),
            None => Resolved::Refused(commands::unmapped(decision.modifier)),
        };
        let press = match named {
            Some(raised) => press.named(raised.clone()),
            None => press,
        };
        inputs.push(Input::Pressed(press, resolved));
    }
    if let Verdict::Defer(place) = decision.verdict() {
        inputs.push(Input::Deferred {
            stroke: stroke(place),
            pressed: event.pressed,
            key: (event.pressed && !decision.modifier).then_some(hooked.key()),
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
                key: None,
            });
        }
    }
    inputs
}

#[cfg(test)]
mod tests;
