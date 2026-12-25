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
    /// The gesture the hook named, if it named one, which the log tells.
    pub(super) gesture: Option<RaisedGesture>,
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
    #[serde(with = "super::saved::notices")]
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

/// One place among the unsent keys.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Place {
    /// A held key, which holds back those behind it until it is sent.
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
            Place::Held { .. } | Place::Follows(_) | Place::Dropped(_) => None,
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

    /// The hook deferred a key behind a held one; what may go now.
    pub(super) fn defer(&mut self, stroke: Stroke, pressed: bool) -> Vec<SentTransition> {
        self.change(|places| {
            places.push_back(Place::Follows(SentTransition::Deferred { stroke, pressed }));
            ready(places)
        })
    }

    /// The running job passes `key`, and with it every held key ahead, each
    /// a paused job's; what may go now, up to the next held key.
    pub(super) fn pass(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.change(|places| {
            release(places, |held| held <= key);
            ready(places)
        })
    }

    /// Every held key ahead of the running job's `key`, each a paused job's,
    /// goes, so that what the job sends in its key's place follows them; what
    /// may go now, up to `key`.
    pub(super) fn ahead_of(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.change(|places| {
            release(places, |held| held < key);
            ready(places)
        })
    }

    /// The job of `key` ended, or its time ran out; what may go now.
    pub(super) fn let_go(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.change(|places| {
            places.retain(|place| !matches!(place, Place::Dropped(dropped) if *dropped == key));
            release(places, |held| held == key);
            ready(places)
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
    pub(super) fn switched_away(&mut self) {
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
    pub(super) fn exit(&mut self) -> Vec<Stroke> {
        self.change(|places| {
            let mut last: Vec<(Stroke, bool)> = Vec::new();
            for place in std::mem::take(places) {
                let (stroke, pressed) = match place {
                    Place::Held { stroke, .. } | Place::Follows(SentTransition::Held(stroke)) => {
                        (stroke.stroke, false)
                    }
                    Place::Follows(SentTransition::Deferred { stroke, pressed }) => {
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
        self.change(ready)
    }

    /// Core's end: every held stroke and deferred transition still unsent,
    /// in order, when the keys are whole, and nothing when a panic tore
    /// them; a dropped key gives nothing. They are taken, so a second call
    /// gives nothing. They leave no key down ([`released_at_end`]).
    pub(super) fn take_at_end(&mut self) -> Vec<SentTransition> {
        match std::mem::replace(&mut self.unsent, Unsent::Taken) {
            Unsent::Whole(places) => released_at_end(
                places
                    .into_iter()
                    .filter_map(|place| match place {
                        Place::Held { stroke, .. } => Some(SentTransition::Held(stroke)),
                        Place::Follows(sent) => Some(sent),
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

/// Core's end leaves no key down (containment's design, section 3.3):
/// `sent`, followed by the release of each key a deferred press in it
/// leaves down, the last pressed first. Core's end ends the process and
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
            *place = Place::Follows(SentTransition::Held(stroke.clone()));
        }
    }
}

/// Takes from `places` what no held key is ahead of: what may go now.
fn ready(places: &mut VecDeque<Place>) -> Vec<SentTransition> {
    let mut sent = Vec::new();
    let mut held = false;
    for place in std::mem::take(places) {
        held |= matches!(place, Place::Held { .. });
        match place {
            Place::Follows(key) if !held => sent.push(key),
            place @ (Place::Held { .. } | Place::Follows(_) | Place::Dropped(_)) => {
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

    /// Down held, then Control pressed and released behind it, then a held
    /// key its job consumed: the unsent keys as Core's end finds them.
    fn held_with_control_behind(timers: &mut Timers) -> UnsentKeys {
        let mut unsent = UnsentKeys::default();
        for (key, vk) in [(KeySeq::new(1), 0x28), (KeySeq::new(2), 0x26)] {
            let held = HeldStroke {
                stroke: stroke(vk),
                modifiers: Vec::new(),
            };
            unsent.hold(key, held, timers.at(Time(0), Timed::Key(key)));
        }
        for pressed in [true, false] {
            assert_eq!(unsent.defer(stroke(0x11), pressed), []);
        }
        assert_eq!(unsent.consume(KeySeq::new(2)), KeyState::Held);
        unsent
    }

    /// The exit releases each key whose last unsent transition is a
    /// release, a held key counting as one, in the order of those
    /// releases; not a key still down, nor a character typed as Unicode.
    #[test]
    fn the_exit_releases_the_keys_held_down() {
        let (drops, _dropped) = channel();
        let mut timers = Timers::new(drops);
        let mut unsent = UnsentKeys::default();
        let key = KeySeq::new(1);
        let held = HeldStroke {
            stroke: stroke(65),
            modifiers: Vec::new(),
        };
        unsent.hold(key, held, timers.at(Time(0), Timed::Key(key)));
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
            assert_eq!(unsent.defer(stroke, pressed), []);
        }
        assert_eq!(unsent.exit(), [stroke(65), stroke(67), stroke(66)]);
        assert_eq!(unsent.ready(), [], "every unsent key is dropped");
    }

    /// Core's end takes the held strokes and deferred transitions in
    /// order, not a dropped key, and only once.
    #[test]
    fn the_end_takes_the_unsent_keys_in_order() {
        let (drops, _dropped) = channel();
        let mut timers = Timers::new(drops);
        let mut unsent = held_with_control_behind(&mut timers);
        let down = HeldStroke {
            stroke: stroke(0x28),
            modifiers: Vec::new(),
        };
        let control = |pressed| SentTransition::Deferred {
            stroke: stroke(0x11),
            pressed,
        };
        assert_eq!(
            unsent.take_at_end(),
            [SentTransition::Held(down), control(true), control(false)]
        );
        assert_eq!(unsent.take_at_end(), [], "they are taken once");
    }

    /// Core's end leaves no key down, over every mix of up to four unsent
    /// keys behind a held one: held keys, deferred presses and releases,
    /// a release whose press was sent before, and a character typed as
    /// Unicode. The end sends the unsent keys in order, then only releases,
    /// each of a key down at the time, and leaves none down.
    #[test]
    fn the_end_leaves_no_key_down() {
        let unicode = Stroke {
            vk: verbatim_model::stroke::VK_PACKET,
            ..stroke(0x41)
        };
        let held = |vk| HeldStroke {
            stroke: stroke(vk),
            modifiers: Vec::new(),
        };
        let deferred = |stroke, pressed| SentTransition::Deferred { stroke, pressed };
        let alphabet = [
            SentTransition::Held(held(0x41)),
            deferred(stroke(0x41), true),
            deferred(stroke(0x41), false),
            deferred(stroke(0x10), true),
            deferred(stroke(0x10), false),
            deferred(unicode, true),
        ];
        let mut mixes = vec![vec![SentTransition::Held(held(0x28))]];
        let mut checked = 0;
        for _ in 0..4 {
            mixes = mixes
                .iter()
                .flat_map(|mix| {
                    alphabet.iter().map(move |item| {
                        let mut longer = mix.clone();
                        longer.push(item.clone());
                        longer
                    })
                })
                .collect();
            for mix in &mixes {
                let (drops, _dropped) = channel();
                let mut timers = Timers::new(drops);
                let mut unsent = UnsentKeys::default();
                for (number, item) in (1..).zip(mix) {
                    match item {
                        SentTransition::Held(stroke) => {
                            let key = KeySeq::new(number);
                            let release = timers.at(Time(0), Timed::Key(key));
                            unsent.hold(key, stroke.clone(), release);
                        }
                        SentTransition::Deferred { stroke, pressed } => {
                            assert_eq!(unsent.defer(*stroke, *pressed), []);
                        }
                    }
                }
                let sent = unsent.take_at_end();
                assert_eq!(sent[..mix.len()], mix[..], "the unsent keys, in order");
                let mut down: Vec<u16> = Vec::new();
                for (place, transition) in sent.iter().enumerate() {
                    let added = place >= mix.len();
                    match transition {
                        SentTransition::Deferred { stroke, .. } if stroke.is_unicode() => {
                            assert!(!added, "{mix:?}: {sent:?}");
                        }
                        // Its press and its release.
                        SentTransition::Held(held) => {
                            assert!(!added, "{mix:?}: {sent:?}");
                            down.retain(|vk| *vk != held.stroke.vk);
                        }
                        SentTransition::Deferred {
                            stroke,
                            pressed: true,
                        } => {
                            assert!(!added, "{mix:?}: {sent:?}");
                            down.retain(|vk| *vk != stroke.vk);
                            down.push(stroke.vk);
                        }
                        SentTransition::Deferred {
                            stroke,
                            pressed: false,
                        } => {
                            assert!(
                                !added || down.contains(&stroke.vk),
                                "{mix:?} releases a key it never pressed: {sent:?}"
                            );
                            down.retain(|vk| *vk != stroke.vk);
                        }
                    }
                }
                assert_eq!(
                    down,
                    Vec::<u16>::new(),
                    "{mix:?} leaves keys down: {sent:?}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 6 + 36 + 216 + 1296);
    }

    /// A panic inside a change leaves the unsent keys torn, and Core's end
    /// then takes none of them.
    #[test]
    fn a_panic_inside_a_change_leaves_nothing_to_send() {
        let (drops, _dropped) = channel();
        let mut timers = Timers::new(drops);
        let mut unsent = held_with_control_behind(&mut timers);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            unsent.panic_in_change();
        }));
        assert!(panicked.is_err());
        assert_eq!(unsent.take_at_end(), []);
    }

    use std::cell::RefCell;
    use std::num::NonZeroU32;

    use verbatim_input::{
        DecisionConfig, DecisionMachine, GestureMap, HoldPermit, KeyEvent, KeyInput, KeySource,
        KeyboardLayout, Tables,
    };
    use verbatim_model::ReaderSettings;
    use verbatim_protocol::peer::ProcessRun;

    use crate::Reducer;

    thread_local! {
        /// The gestures [`command`] was asked to resolve, in order.
        static RESOLVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// Resolves every gesture as described, keeping its name.
    fn command(_: &Core, gesture: &GestureId) -> Resolved {
        RESOLVED.with_borrow_mut(|asked| asked.push(gesture.as_str().to_owned()));
        Resolved::Refused(Refused::Described)
    }

    /// The gesture `id` as the hook raises it at its first press.
    fn raised(id: &str) -> RaisedGesture {
        RaisedGesture {
            gesture: GestureId::parse(id).expect("a gesture"),
            repeat: 0,
        }
    }

    /// The time the tests' keys are decided at.
    const AT: u64 = 5_000;

    /// The hook's decision machine and a new reducer, whose records `hooked`
    /// reads.
    struct Hook {
        machine: DecisionMachine,
        reducer: Reducer,
        last: KeySeq,
    }

    impl Hook {
        fn new(map: GestureMap) -> Self {
            let own = ProcessRun {
                pid: verbatim_model::Pid::of::<4>(),
                created: 1,
            };
            Self {
                machine: DecisionMachine::new(DecisionConfig::default(), map),
                reducer: Reducer::new(
                    Time(1_000),
                    (
                        &ReaderSettings::default(),
                        verbatim_model::synth::SpeechSettings::default(),
                    ),
                    own,
                    NonZeroU32::MIN,
                    crate::Integrity::Level(0x2000),
                    None,
                ),
                last: KeySeq::NONE_YET,
            }
        }

        /// What Core is given of `input`, and the place the hook gave
        /// it, if any, or its mask's.
        fn key(&mut self, input: KeyInput) -> (String, Option<u32>) {
            let decision = self.machine.on_test_key(input);
            let place = match decision.verdict() {
                Verdict::Hold(place) | Verdict::Defer(place) => Some(place),
                Verdict::Pass | Verdict::Swallow => decision.mask().map(|(press, _)| press),
            };
            if input.event.pressed {
                self.last = KeySeq::after(self.last);
            }
            let told = HookedKey::for_core(self.last, AT, input.event, KeySource::User, decision);
            let inputs = told.map_or_else(Vec::new, |told| {
                hooked(&self.reducer.core(), &told, command)
            });
            (format!("{inputs:?}"), place)
        }
    }

    /// The user's transition of `vk`, extended or not, pressed or not.
    const fn event(vk: u16, extended: bool, pressed: bool) -> KeyEvent {
        KeyEvent {
            vk,
            scan_code: 0,
            extended,
            injected: false,
            pressed,
        }
    }

    /// The user's `event` with `permit`, Num Lock off, where Core's view
    /// lets keys be held or not (`may_mask`).
    const fn input(event: KeyEvent, permit: HoldPermit, may_mask: bool) -> KeyInput {
        KeyInput {
            event,
            now: AT,
            num_lock: false,
            source: KeySource::User,
            permit,
            may_mask,
            core: verbatim_model::CoreResponsiveness::Responsive,
        }
    }

    /// The stroke of `event` at the hook's `place`.
    const fn stroke_at(event: KeyEvent, place: u32) -> Stroke {
        Stroke {
            vk: event.vk,
            scan_code: event.scan_code,
            extended: event.extended,
            sequence: place,
        }
    }

    /// A caret key held in a text field reaches Core as a press carrying
    /// its held stroke, resolved by the gesture the hook observed; a
    /// character typed behind it is a press the hook names nothing for,
    /// unbound, and its transitions are deferred behind the held
    /// key, the release told without a press.
    #[test]
    fn a_held_key_and_one_deferred_behind_it_reach_core_in_the_hooks_order() {
        let tables = Tables::for_layout(
            KeyboardLayout::Desktop,
            GestureId::parse("kb:verbatim+v").expect("a gesture"),
        );
        let mut hook = Hook::new(tables.gesture_map());
        let hold = HoldPermit::HoldAndDefer;
        let down = event(0x28, true, true);
        let (inputs, place) = hook.key(input(down, hold, false));
        let place = place.expect("the caret key is held");
        let back = HeldStroke {
            stroke: stroke_at(down, place),
            modifiers: Vec::new(),
        };
        let press = Press::new(
            KeySeq::new(1),
            Some(back),
            Time(AT),
            KeySpeech::Cancels,
            false,
        )
        .named(raised("kb:downarrow"));
        let expected = vec![Input::Pressed(press, Resolved::Refused(Refused::Described))];
        assert_eq!(inputs, format!("{expected:?}"));
        assert_eq!(
            RESOLVED.with_borrow(Clone::clone),
            ["kb:downarrow"],
            "the observed gesture is resolved"
        );
        let typed = event(0x41, false, true);
        let (inputs, place) = hook.key(input(typed, hold, false));
        let place = place.expect("the character is deferred behind the held key");
        let press = Press::new(KeySeq::new(2), None, Time(AT), KeySpeech::Cancels, false);
        let expected = vec![
            Input::Pressed(press, Resolved::Refused(Refused::Unbound)),
            Input::Deferred {
                stroke: stroke_at(typed, place),
                pressed: true,
            },
        ];
        assert_eq!(inputs, format!("{expected:?}"));
        let release = event(0x41, false, false);
        let (inputs, place) = hook.key(input(release, hold, false));
        let place = place.expect("the release is deferred too");
        let expected = vec![Input::Deferred {
            stroke: stroke_at(release, place),
            pressed: false,
        }];
        assert_eq!(inputs, format!("{expected:?}"));
        assert_eq!(RESOLVED.with_borrow(Vec::len), 1, "nothing else resolved");
    }

    /// The Verbatim modifier swallowed alone passes and cuts speech; a
    /// gesture raised while Alt is down, where keys may be held, is
    /// resolved and followed by its mask, the unknown key pressed and
    /// released at the places the hook gave them.
    #[test]
    fn a_masked_gesture_reaches_core_with_its_mask_behind_it() {
        let gesture = GestureId::parse("kb:verbatim+alt+home").expect("a gesture");
        let mut hook = Hook::new(GestureMap::new([gesture]));
        let masking = |event| input(event, HoldPermit::None, true);
        let insert = event(0x2D, true, true);
        let (inputs, _) = hook.key(masking(insert));
        let press = Press::new(KeySeq::new(1), None, Time(AT), KeySpeech::Cancels, true);
        let expected = vec![Input::Pressed(press, Resolved::Refused(Refused::Passes))];
        assert_eq!(inputs, format!("{expected:?}"));
        hook.key(masking(event(0xA4, false, true)));
        let home = event(0x24, true, true);
        let (inputs, mask_at) = hook.key(masking(home));
        let mask_at = mask_at.expect("the gesture is masked");
        assert_eq!(RESOLVED.with_borrow(Clone::clone), ["kb:alt+home+verbatim"]);
        let press = Press::new(KeySeq::new(3), None, Time(AT), KeySpeech::Cancels, false)
            .named(raised("kb:verbatim+alt+home"));
        let mask = |place, pressed| Input::Deferred {
            stroke: Stroke {
                vk: VK_MASK,
                scan_code: 0,
                extended: false,
                sequence: place,
            },
            pressed,
        };
        let expected = vec![
            Input::Pressed(press, Resolved::Refused(Refused::Described)),
            mask(mask_at, true),
            mask(mask_at + 1, false),
        ];
        assert_eq!(inputs, format!("{expected:?}"));
    }
}
