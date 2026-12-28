//! The pure decision state machine.
//!
//! Every rule about what a keystroke means to Verbatim lives here, and
//! nothing here touches the operating system: the machine turns a stream of
//! [`KeyEvent`]s into swallow-or-pass [`Decision`]s and emitted gestures,
//! driven only by the rules ([`HookRules`]) and the time the caller gives
//! with each key. The hook thread (in `verbatim-input-windows`) is the thin
//! imperative shell that feeds it real events, which is what lets the whole
//! of Verbatim's keyboard behaviour be exercised by ordinary unit tests with
//! scripted key streams and scripted time.
//!
//! [`DecisionMachine`] lists which of these rules exist for parity with
//! other screen readers, and which behaviours Verbatim has decided not to
//! have.

mod decision;
mod key_down;

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use verbatim_model::{CoreResponsiveness, GestureId, KeyPart};

use crate::deciding::AltsDown;
use crate::keys;
#[cfg(any(test, feature = "fixtures"))]
use crate::map::GestureMap;
use crate::map::{HookRules, KeyUse};
use crate::{KeyEvent, ToggleKey};

use key_down::{KeyDown, Part, Press};

pub use decision::{
    Act, ActName, Decision, DecisionConfig, HoldPermit, KeyInput, KeySource, KeySpeechEffect,
    PressReport, RaisedGesture, Verdict,
};

/// Virtual-key code of caps lock.
const VK_CAPITAL: u16 = 0x14;
/// Virtual-key code shared by the extended insert and the numpad insert; the
/// extended flag distinguishes them.
const VK_INSERT: u16 = 0x2D;

/// What a press means before its place is decided, one shape for each
/// meaning it can have.
enum Pressed {
    /// It passes, raising nothing.
    Pass,
    /// It passes, completing a gesture that is told to Core or held.
    Watched(GestureId, Watched),
    /// The Verbatim modifier's own press, passed in share mode.
    Shared,
    /// It is swallowed, raising nothing.
    Swallow,
    /// It is swallowed, raising a bound gesture.
    Emit(RaisedGesture),
}

/// What a gesture whose key is not swallowed has its key do: every
/// [`KeyUse`] but [`KeyUse::Swallowed`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Watched {
    /// [`KeyUse::Held`]'s.
    Held,
    /// [`KeyUse::HeldOnly`]'s.
    HeldOnly,
    /// [`KeyUse::Observed`]'s.
    Observed,
}

/// Where a transition goes, as [`DecisionMachine::place`] decides it.
enum Placed {
    /// Swallowed.
    Swallow,
    /// A press held back with its place and the gesture it completed.
    Hold(u32, GestureId),
    /// Reaching the application, now or deferred to its place.
    Reach(Option<u32>),
}

/// Virtual-key codes the speech effect treats specially.
const VK_RETURN: u16 = 0x0D;
const VK_SPACE: u16 = 0x20;
const VK_NUMLOCK: u16 = 0x90;
const VK_SCROLL: u16 = 0x91;
const VK_SHIFT: u16 = 0x10;
const VK_LSHIFT: u16 = 0xA0;
const VK_RSHIFT: u16 = 0xA1;
/// The left Alt, and the right one, an extended key.
const VK_LMENU: u16 = 0xA4;
const VK_RMENU: u16 = 0xA5;
const VK_VOLUME_MUTE: u16 = 0xAD;
const VK_VOLUME_UP: u16 = 0xAF;
/// A key Windows does not know, which some devices report for events such
/// as a gyroscope moving.
const VK_UNKNOWN: u16 = 0xFF;
/// The key a mask presses and releases ([`Decision::mask`]): one Windows
/// does not know, so the application does nothing with it but see that
/// the modifier held did not act alone.
pub const VK_MASK: u16 = VK_UNKNOWN;

/// Identity of a physical key: the virtual-key code paired with the extended
/// flag, so an extended key and its numpad twin are distinct keys.
type KeyCode = (u16, bool);

/// A key transition held back or deferred, not yet passed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Waiting {
    /// Its place among the unsent keys.
    place: u32,
    /// What waits there.
    transition: Unsent,
}

/// A key transition held back or deferred, each with its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unsent {
    /// A held caret key's press, whose release Core sends with it.
    Held(KeyCode),
    /// A deferred transition: its key and whether it is a press.
    Deferred(KeyCode, bool),
}

impl Unsent {
    /// The key it is a transition of.
    const fn key(self) -> KeyCode {
        match self {
            Self::Held(key) | Self::Deferred(key, _) => key,
        }
    }
}

/// The part a key plays in the press currently being decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyRole {
    /// The key is acting as the Verbatim modifier right now. It names itself
    /// `verbatim` in a chord, and Verbatim owns its transitions.
    Modifier,
    /// An ordinary key Verbatim can name, and so can place in a chord.
    Named(KeyPart),
    /// A key Verbatim has no name for. It can take no part in a gesture, so
    /// it is the application's business alone.
    Unnamed,
}

impl KeyRole {
    /// What `key` acts as, given whether it is `acting` as the Verbatim
    /// modifier.
    fn of((vk, extended): KeyCode, acting: bool) -> Self {
        if acting {
            Self::Modifier
        } else {
            keys::name_from_vk(vk, extended).map_or(Self::Unnamed, Self::Named)
        }
    }
}

/// Where a lone press of a Verbatim-modifier key stands in its lifecycle.
///
/// Tapping a modifier key on its own is how the user asks for that key's
/// ordinary meaning back: tap it once, then again before
/// [`DecisionConfig::multi_press_timeout`] elapses, and the second press goes
/// to the operating system, so caps lock toggles and insert inserts. The
/// facts that lifecycle needs — which key is the candidate, when it was let
/// go, and whether a press is being handed over — tell one story, so they are
/// one value. The combinations this enum cannot express are exactly the ones
/// that would be nonsense: a release time belonging to no key, or a hand-over
/// with no tap behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoneModifier {
    /// No tap is in flight. Either no modifier key is down, or another key
    /// has gone down since one was, which disqualifies the hold: a modifier
    /// used in a chord is not a lone tap.
    Idle,
    /// A Verbatim-modifier key is down and nothing else has gone down since,
    /// so releasing it will still count as a lone tap.
    HeldAlone(KeyCode),
    /// The lone tap completed: `key` was pressed by itself and let go at
    /// `released`. Pressing that same key again before the multi-press
    /// timeout elapses hands the press to the operating system.
    TapPending {
        /// The key that was tapped alone; only that key re-taps it.
        key: KeyCode,
        /// When the tap ended, in microseconds on the run's shared clock,
        /// which starts the multi-press window.
        released: u64,
    },
    /// A press is being handed to the operating system, and so is every
    /// transition after it until a key-up ends the hand-over. It has to
    /// outlast a single key-down because a held key auto-repeats, and it
    /// never re-arms itself, so the third tap of a triple tap is the
    /// modifier again.
    PassingThrough,
}

impl LoneModifier {
    /// Whether a press of `key` belongs to the operating system rather than
    /// to Verbatim: the second tap of a double tap, or any press while a
    /// hand-over is still running. A key that is no Verbatim key any more, by
    /// `is_verbatim`, passes as itself, its earlier tap or not.
    fn hands_press_to_os(
        self,
        (key, is_verbatim): (KeyCode, bool),
        now: u64,
        timeout: Duration,
    ) -> bool {
        match self {
            Self::PassingThrough => true,
            Self::TapPending {
                key: tapped,
                released,
            } => is_verbatim && tapped == key && since(released, now) < timeout,
            Self::Idle | Self::HeldAlone(_) => false,
        }
    }

    /// The lifecycle a key-down leaves behind: a hand-over outlives the press
    /// that began it, a lone modifier press becomes the candidate for the
    /// next double tap, and any other key going down spends whatever
    /// candidate there was.
    fn after_press(key: KeyCode, hands_to_os: bool, role: KeyRole) -> Self {
        if hands_to_os {
            Self::PassingThrough
        } else if role == KeyRole::Modifier {
            Self::HeldAlone(key)
        } else {
            Self::Idle
        }
    }

    /// The lifecycle a key-up leaves behind: letting the candidate go starts
    /// (or restarts) the multi-press window, any release ends a hand-over
    /// since there will be no further auto-repeats, and a release of some
    /// other key changes nothing.
    fn after_release(self, key: KeyCode, now: u64) -> Self {
        match self {
            Self::PassingThrough => Self::Idle,
            Self::HeldAlone(candidate) | Self::TapPending { key: candidate, .. }
                if candidate == key =>
            {
                Self::TapPending { key, released: now }
            }
            unchanged @ (Self::Idle | Self::HeldAlone(_) | Self::TapPending { .. }) => unchanged,
        }
    }
}

/// The pure keyboard decision state machine.
///
/// Construct one with [`DecisionMachine::fresh`], then call
/// `on_key` for every raw key transition, which
/// [`KeyDecider`](crate::KeyDecider) does. The
/// machine keeps no [`HookRules`] and reads no clock, trace id or shared
/// state: the rules in force, by which it decides the whole key, and the time,
/// Num Lock, the key's source and Core's permit ([`KeyInput`]) come with
/// each key. Of an earlier key's rules it keeps whether a key still down is a
/// Verbatim key.
///
/// # The rules
///
/// - A Verbatim-modifier key-down is swallowed, so caps lock never toggles
///   while it is serving as the modifier. The exception is the double-tap
///   passthrough below.
/// - Whether a key is a Verbatim key is judged as it goes down, and holds until
///   it comes up, whatever rules come in between: a key held as the modifier
///   stays it, and one held as an ordinary key stays that. NVDA asks its settings
///   again at each key (`keyboardHandler.py` 136 to 152, called at 551 and 588).
///   All else is judged by the rules in force at each press, repeats included
///   (`books/dev/src/explanation/design/key-holding.md`, "Keys held as the rules
///   change").
/// - While the modifier is held, a key-down completing a bound gesture is
///   swallowed and the gesture emitted. A companion key that completes
///   nothing reaches the application as a bare keypress instead of vanishing,
///   while the modifier's own transitions stay swallowed.
/// - Tapping the modifier alone and tapping it again within
///   `multi_press_timeout` hands the second press, and everything up to its
///   release, to the operating system, so the key does what it says on the
///   keycap. That hand-over does not re-arm itself: a third tap is the
///   modifier again.
/// - A key swallowed on the way down is swallowed on the way up too, so no
///   application ever sees the release of a press it never saw; once a
///   press of it has reached the application, its release does, so no key
///   is left down.
/// - While Core's view lets keys be held ([`HoldPermit`]), a caret key's
///   press is held back for its caret to be read and sent again by Core,
///   and every later transition that would pass waits behind it.
/// - A bound gesture swallowed while Alt, a Windows key, or Control and
///   Shift together are down in the application puts a mask behind it,
///   the unknown key pressed and released ([`Decision::mask`]), so
///   the modifier's release does not open a menu, Start, or switch the
///   keyboard layout, as in NVDA; while it waits, the modifier's release
///   is deferred behind it like any other transition.
/// - While Core's thread has run past the Core activity limit
///   ([`CoreResponsiveness::Unresponsive`],
///   `books/dev/src/explanation/design/containment.md`, "Keys around a stuck
///   Core"), a key of the user's with nothing among the unsent keys
///   reaches the application now, the table of keys unread, and its release
///   reaches it unless its press was seen and did not; one with a
///   transition among them is deferred behind them, its release swallowed
///   if its press was held.
///   Modifier tracking, the double tap, key numbering and the press's
///   effect on speech go on; nothing else is reported, since a gesture or
///   a caret report handled late would act on a key that already reached
///   the application.
/// - Injected keys are decided exactly like physical ones, which is what lets
///   the control plane drive real gestures with synthetic input.
/// - In share mode ([`DecisionConfig::share_modifier`]) the modifier's own
///   transitions pass down the hook chain rather than being swallowed, so a
///   screen reader hooked behind Verbatim can use the same modifier for the
///   chords Verbatim leaves unbound.
/// - A press of a bound gesture is raised at each auto-repeat too, and how
///   often a command was run again is Core's to count.
///
/// # Behaviours Verbatim deliberately does not have
///
/// - No latching or locking of the Verbatim modifier for Sticky Keys users;
///   that belongs with the wider accessibility-integration work.
/// - No user-invoked one-shot passthrough command, the kind that arms the
///   next keystroke to reach the application untouched. It is a feature in
///   its own right, not part of these rules.
/// - No name-guessing for virtual keys outside [`keys::name_from_vk`]'s
///   vocabulary. A key Verbatim cannot name simply passes through, rather
///   than being described by whatever the keyboard layout would call it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionMachine {
    /// Every key seen go down and not yet come up, with what its presses
    /// did; the modifiers held are those among them acting as one.
    keys_down: BTreeMap<KeyCode, KeyDown>,
    /// How far a lone Verbatim-modifier tap has got towards handing its key
    /// back to the operating system.
    lone_modifier: LoneModifier,
    /// The key transitions held back or deferred and not yet passed on, in
    /// the order pressed; while any is, every later transition that would
    /// pass is deferred behind them.
    unsent: VecDeque<Waiting>,
    /// The last place given out.
    last_place: u32,
    /// Core's count of desktop switches the machine last took
    /// ([`DecisionMachine::desktop`]).
    desktop_switches: u32,
}

impl DecisionMachine {
    /// A machine with no key down.
    #[must_use]
    pub const fn fresh() -> Self {
        Self {
            keys_down: BTreeMap::new(),
            lone_modifier: LoneModifier::Idle,
            unsent: VecDeque::new(),
            last_place: 0,
            desktop_switches: 0,
        }
    }

    /// Decides one key transition whole, and returns its verdict with what
    /// it reports.
    pub(crate) fn on_key(&mut self, input: KeyInput, rules: &HookRules) -> Decision {
        let KeyInput {
            event,
            now,
            num_lock,
            source,
            permit,
            may_mask,
            core,
        } = input;
        if core == CoreResponsiveness::Unresponsive {
            return self.around_core((event, now, source), &rules.config);
        }
        let key: KeyCode = (event.vk, event.extended);
        let (speech, pressed, press) = if event.pressed {
            let speech = self.speech_effect(event, &rules.config);
            let press = self.goes_down(key, now, &rules.config);
            let pressed = self.chord(key, press, num_lock, rules);
            (speech, pressed, Some(press))
        } else {
            self.lone_modifier = self.lone_modifier.after_release(key, now);
            (None, Pressed::Pass, None)
        };
        let down = press.map(|press| press.down);
        // Verbatim's own key reports nothing but a bound gesture or a lock
        // key, and does nothing to speech.
        let user = source == KeySource::User;
        let speech = speech.filter(|_| user);
        let held = match &pressed {
            Pressed::Watched(gesture, Watched::Held | Watched::HeldOnly)
                if user && permit == HoldPermit::HoldAndDefer =>
            {
                Some(gesture.clone())
            }
            Pressed::Pass
            | Pressed::Watched(..)
            | Pressed::Shared
            | Pressed::Swallow
            | Pressed::Emit(_) => None,
        };
        let swallowed = matches!(pressed, Pressed::Swallow | Pressed::Emit(_));
        let placed = self.place((event, down), source, permit, swallowed, held);
        let act = match (pressed, placed) {
            (Pressed::Emit(gesture), _) => {
                let mask = (user && may_mask && self.modifiers_may_act_alone()).then(|| {
                    (
                        self.queue(Unsent::Deferred((VK_MASK, false), true)),
                        self.queue(Unsent::Deferred((VK_MASK, false), false)),
                    )
                });
                Act::Gesture { gesture, mask }
            }
            (_, Placed::Swallow) => Act::Swallowed,
            (_, Placed::Hold(place, gesture)) => Act::Held {
                gesture: RaisedGesture { gesture },
                place,
            },
            (Pressed::Shared, Placed::Reach(place)) => Act::Shared { place },
            (pressed, Placed::Reach(place)) => {
                // A gesture observed only when held (Enter) and not held
                // passes as the text it types, reported as any unobserved
                // key.
                let observed = match pressed {
                    Pressed::Watched(gesture, Watched::Held | Watched::Observed) if user => {
                        Some(RaisedGesture { gesture })
                    }
                    Pressed::Pass
                    | Pressed::Watched(..)
                    | Pressed::Shared
                    | Pressed::Swallow
                    | Pressed::Emit(_) => None,
                };
                Act::Reaches {
                    typing: typing(event, user, observed.is_some()),
                    toggle: (event.pressed && place.is_none())
                        .then(|| ToggleKey::from_vk(event.vk))
                        .flatten(),
                    observed,
                    place,
                }
            }
        };
        Decision {
            speech,
            act,
            modifier: press.is_some_and(|press| press.is_modifier()),
        }
    }

    /// Decides a key while Core's thread is unresponsive (the rule above):
    /// it reaches the application now unless the user's key has a
    /// transition among the unsent keys, when it is deferred behind them,
    /// or it is a release [`Self::release_is_swallowed`] swallows. It
    /// raises, observes, types and toggles nothing.
    fn around_core(
        &mut self,
        (event, now, source): (KeyEvent, u64, KeySource),
        config: &DecisionConfig,
    ) -> Decision {
        let key: KeyCode = (event.vk, event.extended);
        let user = source == KeySource::User;
        let waits = user
            && self
                .unsent
                .iter()
                .any(|waiting| waiting.transition.key() == key);
        let (speech, modifier) = if event.pressed {
            let speech = self.speech_effect(event, config).filter(|_| user);
            let press = self.goes_down(key, now, config);
            let down = KeyDown {
                reached: true,
                ..press.down
            };
            self.keys_down.insert(key, down);
            (speech, press.is_modifier())
        } else {
            self.lone_modifier = self.lone_modifier.after_release(key, now);
            if self.release_is_swallowed(key) {
                return Decision {
                    speech: None,
                    act: Act::Swallowed,
                    modifier: false,
                };
            }
            (None, false)
        };
        let place = waits.then(|| self.queue(Unsent::Deferred(key, event.pressed)));
        Decision {
            speech,
            act: Act::Reaches {
                place,
                observed: None,
                typing: PressReport::Nothing,
                toggle: None,
            },
            modifier,
        }
    }

    /// Whether the modifiers down in the application could act if
    /// released alone: Alt or a Windows key, or Control and Shift
    /// together. Only modifiers whose press reached the application, or
    /// is deferred to, count.
    fn modifiers_may_act_alone(&self) -> bool {
        let reached = |name: KeyPart| {
            self.held_modifiers()
                .any(|(key, down)| generic_modifier_name(key.0) == Some(name) && down.reached)
        };
        reached(ALT) || reached(WINDOWS) || (reached(CONTROL) && reached(SHIFT))
    }

    /// Whether either Alt key is down, as the transitions the machine
    /// decided left it: the hook reports its changes to Core.
    #[must_use]
    pub fn alt_down(&self) -> bool {
        self.held_modifiers()
            .any(|(key, _)| generic_modifier_name(key.0) == Some(ALT))
    }

    /// The keys down acting as modifiers, in key order.
    fn held_modifiers(&self) -> impl Iterator<Item = (KeyCode, KeyDown)> + '_ {
        self.keys_down
            .iter()
            .filter(|(_, down)| down.part.in_chords())
            .map(|(&key, &down)| (key, down))
    }

    /// Notes that the key Core passed on with place `place` reached the
    /// hook on its way to the application, and with it every key ahead of
    /// it, since keys are passed on in order: one Windows dropped is not
    /// waited for once a later one arrives. A place that is no unsent
    /// key's changes nothing; nothing else changes either.
    pub(crate) fn passed_on(&mut self, place: u32) {
        if !self.unsent.iter().any(|waiting| waiting.place == place) {
            return;
        }
        while let Some(front) = self.unsent.pop_front() {
            if front.place == place {
                break;
            }
        }
    }

    /// Takes Core's count of the switches away from the user's input
    /// desktop it has handled, `switches`, read before a key. At a count
    /// other than the last one taken, the input desktop switched away and
    /// Core dropped the keys it held: no release will come for a key down
    /// before the switch, so the machine forgets every key down, its
    /// modifiers among them, and its unsent keys, as NVDA clears its recorded
    /// modifiers (`nvda/source/winAPI/secureDesktop.py` 43 to 45,
    /// `_handleSecureDesktopChange`). The Alt keys `alts_down` gives,
    /// read only then, are the ones the keyboard's own state has physically down now; they stay
    /// down, their presses having reached the application, since NVDA
    /// judges a held Alt, the task switcher's, from the keyboard's
    /// physical state (`nvda/source/appModules/explorer.py` 39 to 45,
    /// `MultitaskingViewFrameListItem._get_container`). The count and the
    /// forgetting are one step, so that
    /// neither is held without the other.
    ///
    /// # Errors
    ///
    /// The error of `alts_down`, nothing taken or forgotten.
    pub(crate) fn desktop<E>(
        &mut self,
        switches: u32,
        alts_down: impl FnOnce() -> Result<AltsDown, E>,
    ) -> Result<(), E> {
        if switches == self.desktop_switches {
            return Ok(());
        }
        let AltsDown { left, right } = alts_down()?;
        self.desktop_switches = switches;
        self.keys_down.clear();
        self.lone_modifier = LoneModifier::Idle;
        self.unsent.clear();
        for (key, down) in [((VK_LMENU, false), left), ((VK_RMENU, true), right)] {
            if down {
                self.keys_down.insert(
                    key,
                    KeyDown {
                        reached: true,
                        part: Part::Modifier,
                    },
                );
            }
        }
        Ok(())
    }

    /// Whether a key transition waits to be sent.
    #[must_use]
    pub fn has_outstanding(&self) -> bool {
        !self.unsent.is_empty()
    }

    /// The deferred transitions not yet passed on, in order: each key's
    /// virtual-key code and whether it is a press.
    pub fn deferred_transitions(&self) -> impl Iterator<Item = (u16, bool)> + '_ {
        self.unsent
            .iter()
            .filter_map(|waiting| match waiting.transition {
                Unsent::Deferred((vk, _), pressed) => Some((vk, pressed)),
                Unsent::Held(_) => None,
            })
    }

    /// Forgets `key`, which comes up, and returns whether its release is
    /// swallowed: only when a press of it was seen and none has reached the
    /// application since it went down or was last held. The release of a
    /// press never seen passes, since the application may have the key down.
    fn release_is_swallowed(&mut self, key: KeyCode) -> bool {
        self.keys_down
            .remove(&key)
            .is_some_and(|down| !down.reached)
    }

    /// Where a transition the rules above passed or swallowed goes,
    /// recording what it did to its key, whose record with the press is `down`,
    /// none for a release: a caret key's press is held while the
    /// permit lets it be (`held`, its gesture); any other
    /// transition that would pass is deferred while a transition waits
    /// to be sent and the permit lets it be, unless it is a lock key or
    /// Verbatim's own; a release is swallowed as
    /// [`Self::release_is_swallowed`] says.
    fn place(
        &mut self,
        (event, down): (KeyEvent, Option<KeyDown>),
        source: KeySource,
        permit: HoldPermit,
        swallowed: bool,
        held: Option<GestureId>,
    ) -> Placed {
        let key: KeyCode = (event.vk, event.extended);
        if let Some(mut down) = down {
            // A held press is sent again with its own release, so it
            // leaves nothing of this key down in the application.
            if !swallowed {
                down.reached = held.is_none();
            }
            self.keys_down.insert(key, down);
            if swallowed {
                return Placed::Swallow;
            }
            if let Some(gesture) = held {
                return Placed::Hold(self.queue(Unsent::Held(key)), gesture);
            }
        } else if self.release_is_swallowed(key) {
            return Placed::Swallow;
        }
        let deferred = source == KeySource::User
            && ToggleKey::from_vk(event.vk).is_none()
            && permit != HoldPermit::None
            && !self.unsent.is_empty();
        Placed::Reach(deferred.then(|| self.queue(Unsent::Deferred(key, event.pressed))))
    }

    /// Puts a transition held back or deferred among the unsent keys, giving
    /// it the next place.
    fn queue(&mut self, transition: Unsent) -> u32 {
        self.last_place = self.last_place.checked_add(1).unwrap_or(1);
        self.unsent.push_back(Waiting {
            place: self.last_place,
            transition,
        });
        self.last_place
    }

    /// What a key-down does to speech, as NVDA decides it
    /// (`keyboardHandler.py` 719 to 738): the
    /// volume keys and a key Windows does not know leave speech alone; with
    /// speech interrupt for typed characters off, so do a typed character
    /// and Shift; with speech interrupt for Enter off, so does Enter; Shift
    /// on its own pauses or resumes speech, but not while held, where
    /// Windows repeats it; every other key cancels it, modifiers included.
    /// Read before the press is recorded as held.
    fn speech_effect(&self, event: KeyEvent, config: &DecisionConfig) -> Option<KeySpeechEffect> {
        let key: KeyCode = (event.vk, event.extended);
        if (event.extended && (VK_VOLUME_MUTE..=VK_VOLUME_UP).contains(&event.vk))
            || event.vk == VK_UNKNOWN
        {
            return None;
        }
        let is_shift = matches!(event.vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT);
        if !config.interrupt_for_characters && (is_shift || self.is_typed_character(event, config))
        {
            return None;
        }
        if !config.interrupt_for_enter && event.vk == VK_RETURN {
            return None;
        }
        if is_shift {
            if self.keys_down.contains_key(&key) {
                return None;
            }
            return Some(KeySpeechEffect::TogglePause);
        }
        Some(KeySpeechEffect::Cancel)
    }

    /// Whether a key-down types a character, as NVDA's typed-character
    /// interrupt setting counts one: a key whose name is one character (a
    /// letter, a digit, a punctuation key) or Space, pressed with no
    /// modifier held or with Shift alone; a lock key counts too, unless it
    /// is serving as the Verbatim modifier.
    fn is_typed_character(&self, event: KeyEvent, config: &DecisionConfig) -> bool {
        let vk = event.vk;
        if self.is_verbatim_key((vk, event.extended), config) {
            return false;
        }
        let modifiers_allow = self
            .held_modifiers()
            .all(|((held, _), _)| matches!(held, VK_SHIFT | VK_LSHIFT | VK_RSHIFT));
        let character_key = vk == VK_SPACE
            || (0x30..=0x39).contains(&vk)
            || (0x41..=0x5A).contains(&vk)
            || (0xBA..=0xC0).contains(&vk)
            || (0xDB..=0xDF).contains(&vk)
            || vk == 0xE2;
        let lock_key = matches!(vk, VK_CAPITAL | VK_NUMLOCK | VK_SCROLL);
        lock_key || (character_key && modifiers_allow)
    }

    /// Decides a key-down: names the key, builds the chord it completes, and
    /// looks up what that does.
    fn chord(&self, key: KeyCode, press: Press, num_lock: bool, rules: &HookRules) -> Pressed {
        let Press {
            role, hands_to_os, ..
        } = press;
        let main_name = match role {
            KeyRole::Modifier => keys::VERBATIM_MODIFIER_NAME,
            KeyRole::Named(_) if num_lock && is_numpad_operator(key.0) => {
                return Pressed::Pass;
            }
            KeyRole::Named(name) => name,
            KeyRole::Unnamed => {
                return Pressed::Pass;
            }
        };
        let gesture = self.build_gesture(key, main_name);
        let watched = match rules.gestures.use_of(&gesture) {
            Some(KeyUse::Swallowed) => return Pressed::Emit(RaisedGesture { gesture }),
            Some(KeyUse::Held) => Some(Watched::Held),
            Some(KeyUse::HeldOnly) => Some(Watched::HeldOnly),
            Some(KeyUse::Observed) => Some(Watched::Observed),
            None => None,
        };

        // Nothing bound.
        // A companion key that completes no gesture reaches
        // the application as a bare keypress, so pressing the modifier and
        // page-up still pages the application instead of doing nothing at
        // all. The modifier key itself is still swallowed, since caps lock
        // must not toggle while it is the modifier; in share mode its real
        // transitions go down the hook chain instead, for the screen reader
        // hooked behind Verbatim to see and swallow in its turn.
        if role == KeyRole::Modifier {
            if rules.config.share_modifier {
                return Pressed::Shared;
            }
            return Pressed::Swallow;
        }
        // A double tap passes the modifier key to the operating system; in
        // share mode the screen reader behind Verbatim decides that press's
        // fate as much as any other.
        if hands_to_os && rules.config.share_modifier {
            return Pressed::Shared;
        }
        watched.map_or(Pressed::Pass, |watched| Pressed::Watched(gesture, watched))
    }

    /// The gesture `event`'s key completes with the modifiers down by `rules`,
    /// whatever is done with it; none for a key with no name. A release is asked of
    /// before it is decided, since its key's part goes with it.
    #[must_use]
    pub fn gesture_of(&self, event: KeyEvent, rules: &HookRules) -> Option<GestureId> {
        let key = (event.vk, event.extended);
        match KeyRole::of(key, self.is_verbatim_key(key, &rules.config)) {
            KeyRole::Modifier => Some(self.build_gesture(key, keys::VERBATIM_MODIFIER_NAME)),
            KeyRole::Named(name) => Some(self.build_gesture(key, name)),
            KeyRole::Unnamed => None,
        }
    }

    /// Builds the normalized gesture identifier for the key going down, from
    /// the held modifiers (generalized to their generic names) plus the main
    /// key name.
    fn build_gesture(&self, current_key: KeyCode, main: KeyPart) -> GestureId {
        let mut parts: Vec<KeyPart> = Vec::new();
        for (key, down) in self.held_modifiers() {
            // The key going down is the main key, not one of its own
            // modifiers, even when it is a modifier held across an auto-repeat.
            if key == current_key {
                continue;
            }
            parts.extend(match down.part {
                Part::Verbatim { .. } => Some(keys::VERBATIM_MODIFIER_NAME),
                Part::Modifier | Part::Other => generic_modifier_name(key.0),
            });
        }
        parts.push(main);
        // `GestureId::keyboard` sorts the parts, so order here is irrelevant
        // and chords normalize regardless of press order.
        GestureId::keyboard(parts)
    }
}

/// What a transition that reaches the application reports of what it did:
/// for the user's press, the text it types and, when it completed no
/// observed gesture, whether it may have edited the text; nothing for a
/// release or Verbatim's own key.
fn typing(event: KeyEvent, user: bool, observed: bool) -> PressReport {
    if !(event.pressed && user) {
        PressReport::Nothing
    } else if !observed && may_edit(event.vk) {
        PressReport::TranslatedOrPassed
    } else {
        PressReport::Translated
    }
}

/// Whether `vk`, passed to the application without typing text, may edit
/// the text or move the caret, so the hook reports it and the reducer
/// watches for its evidence: any key but a modifier, which does nothing
/// alone, a lock key, whose new state is announced instead, and a key
/// Windows gives a meaning outside the text (Pause, Print Screen, Sleep,
/// and the browser, volume, media and launch keys). NVDA says nothing for
/// any of these; a watch for one would only wait out its bound.
fn may_edit(vk: u16) -> bool {
    !is_normal_modifier(vk)
        && ToggleKey::from_vk(vk).is_none()
        && !matches!(vk, 0x13 | 0x2C | 0x5F | 0xA6..=0xB7)
}

/// Maps a left/right modifier variant to its generic name, or `None` if the
/// key is not a normal modifier. Windows keys generalize to `leftwindows`,
/// matching the key-name table.
fn generic_modifier_name(vk: u16) -> Option<KeyPart> {
    match vk {
        0x11 | 0xA2 | 0xA3 => Some(CONTROL),
        0x10 | 0xA0 | 0xA1 => Some(SHIFT),
        0x12 | 0xA4 | 0xA5 => Some(ALT),
        0x5B | 0x5C => Some(WINDOWS),
        _ => None,
    }
}

/// The generic modifiers' names.
const CONTROL: KeyPart = KeyPart::new("control");
const SHIFT: KeyPart = KeyPart::new("shift");
const ALT: KeyPart = KeyPart::new("alt");
const WINDOWS: KeyPart = KeyPart::new("leftwindows");

/// How long before `now` the time `then` was, both in microseconds on the
/// run's shared clock: none when `then` is not earlier.
fn since(then: u64, now: u64) -> Duration {
    Duration::from_micros(now.saturating_sub(then))
}

/// Whether the virtual key is one of the numpad's operator keys: multiply,
/// plus, minus, or divide.
fn is_numpad_operator(vk: u16) -> bool {
    matches!(vk, 0x6A | 0x6B | 0x6D | 0x6F)
}

/// Whether the virtual key is one of the normal (non-Verbatim) modifiers.
fn is_normal_modifier(vk: u16) -> bool {
    generic_modifier_name(vk).is_some()
}

/// A machine with the one set of rules it decides every key by, for a test. A test
/// outside this crate steps a machine by it alone, which only a
/// dev-dependency's `fixtures` gives.
#[cfg(any(test, feature = "fixtures"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestMachine {
    machine: DecisionMachine,
    /// The rules.
    pub rules: HookRules,
}

#[cfg(any(test, feature = "fixtures"))]
impl TestMachine {
    /// A fresh machine that decides by `config` and `gestures`.
    #[must_use]
    pub const fn new(config: DecisionConfig, gestures: GestureMap) -> Self {
        Self {
            machine: DecisionMachine::fresh(),
            rules: HookRules { config, gestures },
        }
    }

    /// Decides one key transition.
    pub fn on_key(&mut self, input: KeyInput) -> Decision {
        self.machine.on_key(input, &self.rules)
    }

    /// A key Verbatim passed on itself, up to `place`, reached the hook.
    pub fn passed_on(&mut self, place: u32) {
        self.machine.passed_on(place);
    }
}

#[cfg(any(test, feature = "fixtures"))]
impl std::ops::Deref for TestMachine {
    type Target = DecisionMachine;

    fn deref(&self) -> &DecisionMachine {
        &self.machine
    }
}

#[cfg(any(test, feature = "fixtures"))]
impl std::ops::DerefMut for TestMachine {
    fn deref_mut(&mut self) -> &mut DecisionMachine {
        &mut self.machine
    }
}

#[cfg(test)]
mod tests;
