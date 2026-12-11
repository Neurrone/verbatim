//! The pure decision state machine.
//!
//! Every rule about what a keystroke means to Verbatim lives here, and
//! nothing here touches the operating system: the machine turns a stream of
//! [`KeyEvent`]s into swallow-or-pass [`Decision`]s and emitted gestures,
//! driven only by its configuration, the gesture map it owns, and the time
//! the caller gives with each key. The hook thread (in `verbatim-input-windows`) is the thin
//! imperative shell that feeds it real events, which is what lets the whole
//! of Verbatim's keyboard behaviour be exercised by ordinary unit tests with
//! scripted key streams and scripted time.
//!
//! `docs/parity/input.md` is the behavioural record: which of
//! these rules exist for parity with other screen readers, and which
//! behaviours Verbatim has decided not to have. [`DecisionMachine`] carries
//! the summary of both.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use verbatim_model::{
    CaretKey, FocusTextKind, GestureId, HookForeground, KeyPart, TraceId, VerbatimKeys,
    WindowHandle,
};

use crate::keys;
use crate::map::GestureMap;
use crate::{KeyEvent, ToggleKey};

/// Virtual-key code of caps lock.
const VK_CAPITAL: u16 = 0x14;
/// Virtual-key code shared by the extended insert and the numpad insert; the
/// extended flag distinguishes them.
const VK_INSERT: u16 = 0x2D;

/// The default multi-press timeout, matching NVDA's default (500 ms).
pub const DEFAULT_MULTI_PRESS_TIMEOUT: Duration = Duration::from_millis(500);

/// Which physical keys act as the Verbatim modifier, plus the multi-press
/// timeout that governs the double-tap passthrough.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecisionConfig {
    /// The keys that act as the Verbatim modifier, and whether its own
    /// transitions pass down the hook chain.
    pub keys: VerbatimKeys,
    /// How quickly a lone Verbatim-modifier tap must be repeated to pass the
    /// key through to the operating system (double-tap passthrough).
    pub multi_press_timeout: Duration,
    /// NVDA's "Speech interrupt for typed characters": when false, a typed
    /// character and Shift leave speech alone.
    pub interrupt_for_characters: bool,
    /// NVDA's "Speech interrupt for Enter key": when false, Enter leaves
    /// speech alone.
    pub interrupt_for_enter: bool,
}

impl Default for DecisionConfig {
    fn default() -> Self {
        Self {
            keys: VerbatimKeys::default(),
            multi_press_timeout: DEFAULT_MULTI_PRESS_TIMEOUT,
            interrupt_for_characters: true,
            interrupt_for_enter: true,
        }
    }
}

/// A gesture the state machine decided to raise: the hook stamps it with a
/// trace id ([`RaisedGesture::stamped`]) as it reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RaisedGesture {
    /// The bound gesture that fired.
    pub gesture: GestureId,
    /// The multi-press repeat count: 0 for the first press, 1 for the
    /// second, 2 for the third, and so on, saturating rather than
    /// overflowing. Incremented when the same gesture fires again within
    /// `multi_press_timeout` of its previous press; a different gesture or
    /// the window elapsing resets it to 0. Consumers dispatch on it for
    /// report-current (report, spell, copy), speak time (time, then date),
    /// and show tray list (tray, then taskbar). An auto-repeat (holding the
    /// gesture's key down, which re-fires the gesture on every OS
    /// auto-repeat tick with no intervening key-up) counts as a further
    /// press, as NVDA counts it (`docs/nvda/input.md`, "Script resolution"). Any key other than a modifier that completes no bound
    /// gesture ends the streak, as in NVDA.
    pub repeat: u8,
}

impl RaisedGesture {
    /// This gesture, tagged with `trace_id` for tracing.
    #[must_use]
    pub fn stamped(self, trace_id: TraceId) -> EmittedGesture {
        EmittedGesture {
            trace_id,
            gesture: self.gesture,
            repeat: self.repeat,
        }
    }
}

/// A raised gesture tagged for tracing, as the hook reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmittedGesture {
    /// A freshly minted trace ID correlating this keypress with everything it
    /// causes downstream (`books/dev/src/reference/crates/verbatim-core.md`, "The flight recorder").
    pub trace_id: TraceId,
    /// The gesture that fired.
    pub gesture: GestureId,
    /// Its multi-press repeat count ([`RaisedGesture::repeat`]).
    pub repeat: u8,
}

/// What a key press does to speech (`docs/nvda/input.md`, "What a key
/// press does to speech").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySpeechEffect {
    /// Cancel current and queued speech.
    Cancel,
    /// Pause speech, or resume it when paused: Shift on its own.
    TogglePause,
}

/// Who made a key transition, as the hook decodes it from the key's
/// extra information.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySource {
    /// The user, or the end-to-end harness typing on the user's behalf.
    User,
    /// Verbatim itself, for its own purposes (the Control tap that lets it
    /// take the foreground): never held nor deferred, and reported only as
    /// a bound gesture or a lock key.
    Own,
}

/// What Core's view of the window in front lets the machine do with a key
/// that would reach the application (`books/dev/src/explanation/design/key-holding.md`). One
/// value, so that a focus with text in a window that may not hold keys
/// cannot be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldPermit {
    /// Neither hold nor defer: Core's view is not about the window in
    /// front, or does not let keys be held there.
    None,
    /// Defer a key behind a held one, but hold none: the focus has no text.
    Defer,
    /// Hold a caret key, and defer behind it: the focus has text.
    HoldAndDefer,
}

impl HoldPermit {
    /// The view the hook reads the window in front for: Core's `view`
    /// when it lets keys be held and either the focus has text or a key
    /// waits in the machine's line (`outstanding`); otherwise none, and
    /// the permit is [`HoldPermit::None`] with no read. The hook and the
    /// replay of recordings both decide by this and [`Self::for_window`],
    /// so the two cannot differ.
    #[must_use]
    pub fn gate(view: Option<HookForeground>, outstanding: bool) -> Option<HookForeground> {
        view.filter(|view| view.holds_keys && (view.focus_text.has_text() || outstanding))
    }

    /// What `view`, past [`Self::gate`], lets the machine do with a key of
    /// virtual-key code `vk` while the window `front` is in front: nothing
    /// unless it is the window the view names, since until Core catches
    /// up with a change no key is held or deferred; then
    /// [`Self::in_front`]'s rule.
    #[must_use]
    pub fn for_window(
        view: HookForeground,
        front: WindowHandle,
        vk: u16,
        composes: impl FnOnce() -> bool,
    ) -> Self {
        if front == view.window {
            Self::in_front(view.focus_text, vk, composes)
        } else {
            Self::None
        }
    }

    /// What a focus whose text is `text` lets the machine do with the key
    /// of virtual-key code `vk`, while the window Core's view names is in
    /// front and lets keys be held there: a caret key is held in a text
    /// field or a terminal, and Enter only in a text field, and there not
    /// while an input method or a keyboard text service composes in that
    /// window (`composes`, asked only then), where it may only be deferred
    /// (`books/dev/src/explanation/design/key-holding.md`, "The hook"). A
    /// focus with no text holds nothing. The hook applies this
    /// and the replay of recordings applies it too, so the two cannot
    /// differ.
    #[must_use]
    pub fn in_front(text: FocusTextKind, vk: u16, composes: impl FnOnce() -> bool) -> Self {
        match text {
            FocusTextKind::Field if vk != VK_RETURN || !composes() => Self::HoldAndDefer,
            FocusTextKind::Terminal if vk != VK_RETURN => Self::HoldAndDefer,
            FocusTextKind::Field | FocusTextKind::Terminal | FocusTextKind::None => Self::Defer,
        }
    }
}

/// One key transition with everything the machine decides it by, gathered
/// by the hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyInput {
    /// The transition.
    pub event: KeyEvent,
    /// When it was observed, in microseconds on the run's shared clock.
    pub now: u64,
    /// Whether Num Lock is on, the keyboard's own state, read by the hook
    /// before the key. With it on, the numpad's operator keys (plus, minus,
    /// multiply, divide) type their characters and complete no gesture, as
    /// NVDA treats Num Lock as a modifier of them, so a binding of numpad
    /// plus does not take the plus sign from a user typing numbers.
    pub num_lock: bool,
    /// Who made it.
    pub source: KeySource,
    /// What Core's view lets the machine do with it.
    pub permit: HoldPermit,
    /// Whether Core's view lets keys be held in the window it names
    /// (`holds_keys`), whether or not that window is still in front: a
    /// bound gesture swallowed while it is set gets a mask
    /// ([`Act::Gesture`]'s mask).
    pub may_mask: bool,
}

#[cfg(any(test, feature = "fixtures"))]
impl KeyInput {
    /// The user's `event` at `now`, with Num Lock off, where Core's view
    /// lets no key be held.
    #[must_use]
    pub const fn user(event: KeyEvent, now: u64) -> Self {
        Self {
            event,
            now,
            num_lock: false,
            source: KeySource::User,
            permit: HoldPermit::None,
            may_mask: false,
        }
    }

    /// The same, made by `source`.
    #[must_use]
    pub const fn by(self, source: KeySource) -> Self {
        Self { source, ..self }
    }

    /// The same, with `permit`.
    #[must_use]
    pub const fn permitted(self, permit: HoldPermit) -> Self {
        Self { permit, ..self }
    }

    /// The same, where Core's view lets keys be held, so that a gesture
    /// may be masked.
    #[must_use]
    pub const fn masking(self) -> Self {
        Self {
            may_mask: true,
            ..self
        }
    }
}

/// What the hook does with a key transition: pass it, or swallow it, for
/// good or to be sent again from its place in the line of keys held back
/// (`books/dev/src/explanation/design/key-holding.md`, "Keys behind a held key").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Pass it to the application now.
    Pass,
    /// Swallow it for good.
    Swallow,
    /// A caret key's press, held back for its caret to be read, with its
    /// place in line: Core has it sent again, press and release, once read.
    Hold(u32),
    /// A transition that would have passed, deferred behind a held key,
    /// with its place in line: Core has it sent again in its turn.
    Defer(u32),
}

/// What a press that reaches the application, now or once deferred,
/// reports of what it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressReport {
    /// Nothing: a release, a key swallowed or held, the Verbatim modifier
    /// shared, or Verbatim's own key.
    Nothing,
    /// The text it types, which the hook translates.
    Translated,
    /// The text it types, or, typing none, that it may have edited the
    /// text: it completed no observed gesture and is no modifier, lock key
    /// or key Windows gives a meaning outside the text.
    TranslatedOrPassed,
}

/// The outcome of feeding one [`KeyInput`] to the state machine: what the
/// transition does to speech, and what the hook does with it and reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    /// What this transition does to speech, carried out before the gesture
    /// is acted on. Set on nearly every key-down, whether it is bound,
    /// swallowed, or passed on; never for Verbatim's own key.
    pub speech: Option<KeySpeechEffect>,
    /// What the hook does with the transition, and what it reports.
    pub act: Act,
    /// Whether the key pressed is a modifier as NVDA counts one (its
    /// `isModifier`, `keyboardHandler.py` 553 to 554): the Verbatim
    /// modifier acting as one, or Shift, Control, Alt or a Windows key.
    /// Always false for a release.
    pub modifier: bool,
}

/// What the hook does with a key transition and what it reports, one
/// variant for each combination that can occur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Swallowed for good, raising nothing: the Verbatim modifier's own
    /// transition, or a release whose key's press did not reach the
    /// application.
    Swallowed,
    /// Swallowed, raising a bound gesture.
    Gesture {
        /// The gesture.
        gesture: RaisedGesture,
        /// The places in line of the mask's press and release, two deferred
        /// transitions of [`VK_MASK`] the application is sent after a bound
        /// gesture swallowed while Alt, a Windows key, or Control and Shift
        /// together are down in it, so that the modifier does not act alone
        /// when released: Alt opening the menu bar, the Windows key Start,
        /// or Control+Shift switching the keyboard layout
        /// (`docs/nvda/input.md`, "What a key press does to speech").
        /// Only the user's gestures get one, while [`KeyInput::may_mask`]
        /// is set, and only modifiers whose press reached the application
        /// count, since a swallowed press has its release swallowed.
        mask: Option<(u32, u32)>,
    },
    /// A caret key's press held back for its caret to be read: Core has it
    /// sent again, press and release, once read.
    Held {
        /// The observed gesture it completed, its `repeat` 0.
        gesture: RaisedGesture,
        /// The caret key the gesture map gives it.
        key: CaretKey,
        /// Its place in line.
        place: u32,
    },
    /// The transition reaches the application, now or once deferred.
    Reaches {
        /// Its place in line when deferred behind a held key; `None` when
        /// it passes now.
        place: Option<u32>,
        /// An observed gesture this key-down completed
        /// ([`GestureMap::observes`]), reported so the reducer can speak
        /// what the application did with it; never for Verbatim's own key,
        /// and its `repeat` always 0.
        observed: Option<RaisedGesture>,
        /// What the press reports of what it did.
        typing: PressReport,
        /// The lock key whose new state is announced: one pressed and
        /// passed to the operating system now.
        toggle: Option<ToggleKey>,
    },
    /// The Verbatim modifier key's own transition, held or double-tapped,
    /// passed in share mode for the screen reader hooked behind Verbatim
    /// (the `share_modifier` of [`VerbatimKeys`]),
    /// now or once deferred. That reader decides whether the key reaches
    /// the operating system, so whether a lock key used this way changes
    /// state is not known here, and nothing is reported.
    Shared {
        /// Its place in line when deferred; `None` when it passes now.
        place: Option<u32>,
    },
}

impl Decision {
    /// What the hook does with the transition.
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        match &self.act {
            Act::Swallowed | Act::Gesture { .. } => Verdict::Swallow,
            Act::Held { place, .. } => Verdict::Hold(*place),
            Act::Reaches { place, .. } | Act::Shared { place } => {
                place.map_or(Verdict::Pass, Verdict::Defer)
            }
        }
    }

    /// The bound gesture this transition raised, if any.
    #[must_use]
    pub fn emitted(&self) -> Option<&RaisedGesture> {
        match &self.act {
            Act::Gesture { gesture, .. } => Some(gesture),
            Act::Swallowed | Act::Held { .. } | Act::Reaches { .. } | Act::Shared { .. } => None,
        }
    }

    /// The observed gesture this transition completed and reports, held
    /// or reaching the application, if any.
    #[must_use]
    pub fn observed(&self) -> Option<&RaisedGesture> {
        match &self.act {
            Act::Held { gesture, .. } => Some(gesture),
            Act::Reaches { observed, .. } => observed.as_ref(),
            Act::Swallowed | Act::Gesture { .. } | Act::Shared { .. } => None,
        }
    }

    /// What a press that reaches the application reports.
    #[must_use]
    pub fn typing(&self) -> PressReport {
        match &self.act {
            Act::Reaches { typing, .. } => *typing,
            Act::Swallowed | Act::Gesture { .. } | Act::Held { .. } | Act::Shared { .. } => {
                PressReport::Nothing
            }
        }
    }

    /// The lock key whose new state is announced, if any.
    #[must_use]
    pub fn toggle(&self) -> Option<ToggleKey> {
        match &self.act {
            Act::Reaches { toggle, .. } => *toggle,
            Act::Swallowed | Act::Gesture { .. } | Act::Held { .. } | Act::Shared { .. } => None,
        }
    }

    /// The places of a raised gesture's mask, if it has one.
    #[must_use]
    pub fn mask(&self) -> Option<(u32, u32)> {
        match &self.act {
            Act::Gesture { mask, .. } => *mask,
            Act::Swallowed | Act::Held { .. } | Act::Reaches { .. } | Act::Shared { .. } => None,
        }
    }
}

/// What a press means before its place is decided, one shape for each
/// meaning it can have.
enum Pressed {
    /// It passes, raising nothing.
    Pass,
    /// It passes, completing an observed gesture.
    Observed(GestureId),
    /// The Verbatim modifier's own press, passed in share mode.
    Shared,
    /// It is swallowed, raising nothing.
    Swallow,
    /// It is swallowed, raising a bound gesture.
    Emit(RaisedGesture),
}

/// Where a transition goes, as [`DecisionMachine::place`] decides it.
enum Placed {
    /// Swallowed.
    Swallow,
    /// A caret key's press held back with its place, the observed gesture
    /// it completed and its caret key.
    Hold(u32, GestureId, CaretKey),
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

/// What the machine knows of a key it has seen go down and not come up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct KeyDown {
    /// A press of the key has reached the application, or is deferred to
    /// reach it, since it last went down or since its last held press,
    /// whose release Core sends with it. Its release is swallowed while
    /// this is false, so the application never sees a release without its
    /// press, and delivered once it is true, so a key one of whose presses
    /// reached the application is seen to come up.
    reached: bool,
}

/// A key transition held back or deferred, not yet passed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Waiting {
    /// Its place in line.
    place: u32,
    /// A deferred transition's virtual-key code and whether it is a press;
    /// `None` for a held caret key, whose release Core sends with it.
    transition: Option<(u16, bool)>,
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
    /// hand-over is still running.
    fn hands_press_to_os(self, key: KeyCode, now: u64, timeout: Duration) -> bool {
        match self {
            Self::PassingThrough => true,
            Self::TapPending {
                key: tapped,
                released,
            } => tapped == key && since(released, now) < timeout,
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
/// Construct one with [`DecisionMachine::new`], then call
/// [`on_key`](DecisionMachine::on_key) for every raw key transition. The
/// machine owns its [`GestureMap`], given at construction, and reads no
/// clock, trace id or shared state: the time, Num Lock, the key's source
/// and Core's permit come with each key ([`KeyInput`]).
///
/// # The rules
///
/// - A Verbatim-modifier key-down is swallowed, so caps lock never toggles
///   while it is serving as the modifier. The exception is the double-tap
///   passthrough below.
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
///   and every later transition that would pass waits behind it in line
///   (`books/dev/src/explanation/design/key-holding.md`).
/// - A bound gesture swallowed while Alt, a Windows key, or Control and
///   Shift together are down in the application puts a mask behind it in
///   line, the unknown key pressed and released ([`Decision::mask`]), so
///   the modifier's release does not open a menu, Start, or switch the
///   keyboard layout, as in NVDA; while it waits, the modifier's release
///   is deferred behind it like any other transition.
/// - Injected keys are decided exactly like physical ones, which is what lets
///   the control plane drive real gestures with synthetic input.
/// - In share mode ([`DecisionConfig::share_modifier`]) the modifier's own
///   transitions pass down the hook chain rather than being swallowed, so a
///   screen reader hooked behind Verbatim can use the same modifier for the
///   chords Verbatim leaves unbound.
/// - Multi-press counting: each [`EmittedGesture`] carries a `repeat` count.
///   Pressing the same bound gesture again within `multi_press_timeout` of
///   its previous genuine press increments the count (0, 1, 2, and on,
///   saturating); a different gesture or the window elapsing resets it to 0.
///   Holding a gesture's key down auto-repeats its key-down with no
///   intervening key-up, and every such emission carries the count of the
///   press that started the hold: auto-repeat is not a multi-press, a
///   deliberate difference from NVDA, which counts it. A key other than a
///   modifier that completes no bound gesture ends the streak, as in NVDA.
///
/// `docs/parity/input.md` records which of these match other
/// screen readers and how far that has been verified.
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
    config: DecisionConfig,
    map: GestureMap,
    /// Modifier keys currently held down, both normal modifiers and the
    /// Verbatim modifier, so a later key-down can form a chord with them.
    held_modifiers: BTreeSet<KeyCode>,
    /// Every key seen go down and not yet come up, with what its presses
    /// did.
    keys_down: BTreeMap<KeyCode, KeyDown>,
    /// How far a lone Verbatim-modifier tap has got towards handing its key
    /// back to the operating system.
    lone_modifier: LoneModifier,
    /// The gesture and observation time, in microseconds on the run's
    /// shared clock, of the most recent bound-gesture press, an
    /// auto-repeat among them, for multi-press counting.
    last_gesture: Option<(GestureId, u64)>,
    /// The multi-press repeat count of
    /// [`last_gesture`](Self::last_gesture).
    repeat_count: u8,
    /// The key transitions held back or deferred and not yet passed on, in
    /// the order pressed; while any is, every later transition that would
    /// pass is deferred behind them.
    line: VecDeque<Waiting>,
    /// The last place in line given out.
    last_place: u32,
    /// Core's count of desktop switches the machine last took
    /// ([`DecisionMachine::desktop`]).
    desktop_switches: u32,
}

impl DecisionMachine {
    /// Creates a machine with the given configuration, deciding against the
    /// gestures of `map`.
    #[must_use]
    pub fn new(config: DecisionConfig, map: GestureMap) -> Self {
        Self {
            config,
            map,
            held_modifiers: BTreeSet::new(),
            keys_down: BTreeMap::new(),
            lone_modifier: LoneModifier::Idle,
            last_gesture: None,
            repeat_count: 0,
            line: VecDeque::new(),
            last_place: 0,
            desktop_switches: 0,
        }
    }

    /// Decides one key transition whole, and returns its verdict with what
    /// it reports.
    pub fn on_key(&mut self, input: KeyInput) -> Decision {
        let KeyInput {
            event,
            now,
            num_lock,
            source,
            permit,
            may_mask,
        } = input;
        let (speech, pressed, modifier) = if event.pressed {
            let speech = self.speech_effect(event);
            let (pressed, modifier) = self.on_press(event, now, num_lock);
            (speech, pressed, modifier)
        } else {
            self.on_release(event, now);
            (None, Pressed::Pass, false)
        };
        // Verbatim's own key reports nothing but a bound gesture or a lock
        // key, and does nothing to speech.
        let user = source == KeySource::User;
        let speech = speech.filter(|_| user);
        let held = match &pressed {
            Pressed::Observed(gesture) if user && permit == HoldPermit::HoldAndDefer => {
                self.map.holds(gesture).map(|key| (gesture.clone(), key))
            }
            Pressed::Pass
            | Pressed::Observed(_)
            | Pressed::Shared
            | Pressed::Swallow
            | Pressed::Emit(_) => None,
        };
        let swallowed = matches!(pressed, Pressed::Swallow | Pressed::Emit(_));
        let act = match (pressed, self.place(event, source, permit, swallowed, held)) {
            (Pressed::Emit(gesture), _) => {
                let mask = (user && may_mask && self.modifiers_may_act_alone()).then(|| {
                    (
                        self.queue(Some((VK_MASK, true))),
                        self.queue(Some((VK_MASK, false))),
                    )
                });
                Act::Gesture { gesture, mask }
            }
            (_, Placed::Swallow) => Act::Swallowed,
            (_, Placed::Hold(place, gesture, key)) => Act::Held {
                gesture: RaisedGesture { gesture, repeat: 0 },
                key,
                place,
            },
            (Pressed::Shared, Placed::Reach(place)) => Act::Shared { place },
            (pressed, Placed::Reach(place)) => {
                // A gesture observed only when held (Enter) and not held
                // passes as the text it types, reported as any unobserved
                // key.
                let observed = match pressed {
                    Pressed::Observed(gesture) if user && !self.map.holds_only(&gesture) => {
                        Some(RaisedGesture { gesture, repeat: 0 })
                    }
                    Pressed::Pass
                    | Pressed::Observed(_)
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
            modifier,
        }
    }

    /// Whether the modifiers down in the application could act if
    /// released alone: Alt or a Windows key, or Control and Shift
    /// together. Only modifiers whose press reached the application, or
    /// is deferred to, count.
    fn modifiers_may_act_alone(&self) -> bool {
        let reached = |name: KeyPart| {
            self.held_modifiers.iter().any(|key| {
                generic_modifier_name(key.0) == Some(name)
                    && self.keys_down.get(key).is_some_and(|down| down.reached)
            })
        };
        reached(ALT) || reached(WINDOWS) || (reached(CONTROL) && reached(SHIFT))
    }

    /// Whether either Alt key is down, as the transitions the machine
    /// decided left it: the hook reports its changes to Core.
    #[must_use]
    pub fn alt_down(&self) -> bool {
        self.held_modifiers
            .iter()
            .any(|key| generic_modifier_name(key.0) == Some(ALT))
    }

    /// Notes that the key Core passed on with place `place` reached the
    /// hook on its way to the application, and with it every key ahead of
    /// it, since keys are passed on in order: one Windows dropped is not
    /// waited for once a later one arrives. A place not in line changes
    /// nothing; nothing else changes either.
    pub fn passed_on(&mut self, place: u32) {
        if !self.line.iter().any(|waiting| waiting.place == place) {
            return;
        }
        while let Some(front) = self.line.pop_front() {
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
    /// modifiers among them, and its line, as NVDA clears its recorded
    /// modifiers (`books/dev/src/reference/crates/verbatim-core.md`, "The
    /// secure desktop and the lock state"). The Alt keys `alts_down` gives,
    /// each a virtual-key code and extended flag, read only then, are the
    /// ones the keyboard's own state has physically down now; they stay
    /// down, their presses having reached the application, since NVDA
    /// judges a held Alt, the task switcher's, from the keyboard's
    /// physical state (`docs/nvda/app-modules-mechanism.md`, "App
    /// modules"). The count and the forgetting are one step, so that
    /// neither is held without the other.
    pub fn desktop(&mut self, switches: u32, alts_down: impl FnOnce() -> Vec<(u16, bool)>) {
        if switches == self.desktop_switches {
            return;
        }
        self.desktop_switches = switches;
        self.held_modifiers.clear();
        self.keys_down.clear();
        self.lone_modifier = LoneModifier::Idle;
        self.line.clear();
        for key in alts_down() {
            self.held_modifiers.insert(key);
            self.keys_down.insert(key, KeyDown { reached: true });
        }
    }

    /// Whether a key transition waits in the line.
    #[must_use]
    pub fn has_outstanding(&self) -> bool {
        !self.line.is_empty()
    }

    /// The deferred transitions not yet passed on, in order: each key's
    /// virtual-key code and whether it is a press.
    pub fn deferred_transitions(&self) -> impl Iterator<Item = (u16, bool)> + '_ {
        self.line.iter().filter_map(|waiting| waiting.transition)
    }

    /// Where a transition the rules above passed or swallowed goes,
    /// recording what it did to its key (`books/dev/src/reference/crates/verbatim-input.md`): a caret key's press is held while the
    /// permit lets it be (`held`, its gesture and caret key); any other
    /// transition that would pass is deferred while a transition waits in
    /// the line and the permit lets it be, unless it is a lock key or
    /// Verbatim's own; a release is swallowed while no press of its key has
    /// reached the application since it went down or was last held.
    fn place(
        &mut self,
        event: KeyEvent,
        source: KeySource,
        permit: HoldPermit,
        swallowed: bool,
        held: Option<(GestureId, CaretKey)>,
    ) -> Placed {
        let key: KeyCode = (event.vk, event.extended);
        if event.pressed {
            let down = self.keys_down.entry(key).or_default();
            if swallowed {
                return Placed::Swallow;
            }
            // A held press is sent again with its own release, so it
            // leaves nothing of this key down in the application.
            down.reached = held.is_none();
            if let Some((gesture, caret)) = held {
                return Placed::Hold(self.queue(None), gesture, caret);
            }
        } else if self
            .keys_down
            .remove(&key)
            .is_some_and(|down| !down.reached)
        {
            return Placed::Swallow;
        }
        let deferred = source == KeySource::User
            && ToggleKey::from_vk(event.vk).is_none()
            && permit != HoldPermit::None
            && !self.line.is_empty();
        Placed::Reach(deferred.then(|| self.queue(Some((event.vk, event.pressed)))))
    }

    /// Puts a transition held back or deferred in line, giving it the next
    /// place.
    fn queue(&mut self, transition: Option<(u16, bool)>) -> u32 {
        self.last_place = self.last_place.checked_add(1).unwrap_or(1);
        self.line.push_back(Waiting {
            place: self.last_place,
            transition,
        });
        self.last_place
    }

    /// What a key-down does to speech, as NVDA decides it
    /// (`docs/nvda/input.md`, "What a key press does to speech"): the
    /// volume keys and a key Windows does not know leave speech alone; with
    /// speech interrupt for typed characters off, so do a typed character
    /// and Shift; with speech interrupt for Enter off, so does Enter; Shift
    /// on its own pauses or resumes speech, but not while held, where
    /// Windows repeats it; every other key cancels it, modifiers included.
    /// Read before the press is recorded as held.
    fn speech_effect(&self, event: KeyEvent) -> Option<KeySpeechEffect> {
        let key: KeyCode = (event.vk, event.extended);
        if (event.extended && (VK_VOLUME_MUTE..=VK_VOLUME_UP).contains(&event.vk))
            || event.vk == VK_UNKNOWN
        {
            return None;
        }
        let is_shift = matches!(event.vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT);
        if !self.config.interrupt_for_characters && (is_shift || self.is_typed_character(event)) {
            return None;
        }
        if !self.config.interrupt_for_enter && event.vk == VK_RETURN {
            return None;
        }
        if is_shift {
            if self.held_modifiers.contains(&key) {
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
    fn is_typed_character(&self, event: KeyEvent) -> bool {
        let vk = event.vk;
        if self.is_verbatim_modifier(vk, event.extended) {
            return false;
        }
        let modifiers_allow = self
            .held_modifiers
            .iter()
            .all(|&(held, _)| matches!(held, VK_SHIFT | VK_LSHIFT | VK_RSHIFT));
        let character_key = vk == VK_SPACE
            || (0x30..=0x39).contains(&vk)
            || (0x41..=0x5A).contains(&vk)
            || (0xBA..=0xC0).contains(&vk)
            || (0xDB..=0xDF).contains(&vk)
            || vk == 0xE2;
        let lock_key = matches!(vk, VK_CAPITAL | VK_NUMLOCK | VK_SCROLL);
        lock_key || (character_key && modifiers_allow)
    }

    /// Decides a key-down in three steps: what part the key plays, where that
    /// leaves the lone-modifier lifecycle, and what chord it completes; and
    /// says whether the key is a modifier.
    fn on_press(&mut self, event: KeyEvent, now: u64, num_lock: bool) -> (Pressed, bool) {
        let key: KeyCode = (event.vk, event.extended);

        // Step one: the key's part in this press. A modifier key whose press
        // belongs to the operating system is not acting as the modifier, so
        // it is named and treated like any other ordinary key.
        let hands_to_os =
            self.lone_modifier
                .hands_press_to_os(key, now, self.config.multi_press_timeout);
        let role = self.role_of(key, hands_to_os);

        // Step two: advance the lifecycle, whatever this press turns out to
        // mean, so the record of lone taps is right even for keys Verbatim
        // will decline to name.
        self.lone_modifier = LoneModifier::after_press(key, hands_to_os, role);
        let modifier = role == KeyRole::Modifier || is_normal_modifier(event.vk);
        (
            self.chord(event, key, role, hands_to_os, now, num_lock),
            modifier,
        )
    }

    /// Step three of a key-down: names the key, builds the chord it
    /// completes, and decides.
    fn chord(
        &mut self,
        event: KeyEvent,
        key: KeyCode,
        role: KeyRole,
        hands_to_os: bool,
        now: u64,
        num_lock: bool,
    ) -> Pressed {
        // Step three: name the key, build the chord it completes, and decide.
        let main_name = match role {
            KeyRole::Modifier => keys::VERBATIM_MODIFIER_NAME,
            KeyRole::Named(_) if num_lock && is_numpad_operator(event.vk) => {
                self.last_gesture = None;
                return Pressed::Pass;
            }
            KeyRole::Named(name) => name,
            KeyRole::Unnamed => {
                self.last_gesture = None;
                return Pressed::Pass;
            }
        };
        if role == KeyRole::Modifier || is_normal_modifier(event.vk) {
            self.held_modifiers.insert(key);
        }

        let gesture = self.build_gesture(key, main_name);
        if self.map.contains(&gesture) {
            let repeat = self.count_press(&gesture, now);
            return Pressed::Emit(RaisedGesture { gesture, repeat });
        }

        // Nothing bound. A key other than a modifier ends the multi-press
        // streak, as NVDA forgets its last script when an unbound gesture
        // comes between two presses of a bound one.
        if role != KeyRole::Modifier && !is_normal_modifier(event.vk) {
            self.last_gesture = None;
        }

        // A companion key that completes no gesture reaches
        // the application as a bare keypress, so pressing the modifier and
        // page-up still pages the application instead of doing nothing at
        // all. The modifier key itself is still swallowed, since caps lock
        // must not toggle while it is the modifier; in share mode its real
        // transitions go down the hook chain instead, for the screen reader
        // hooked behind Verbatim to see and swallow in its turn.
        if role == KeyRole::Modifier {
            if self.config.keys.share_modifier {
                return Pressed::Shared;
            }
            return Pressed::Swallow;
        }
        // A double tap passes the modifier key to the operating system; in
        // share mode the screen reader behind Verbatim decides that press's
        // fate as much as any other.
        if hands_to_os && self.config.keys.share_modifier {
            return Pressed::Shared;
        }
        if self.map.observes(&gesture) || self.map.holds_only(&gesture) {
            return Pressed::Observed(gesture);
        }
        Pressed::Pass
    }

    /// Decides a key-up: where the release leaves the lone-modifier
    /// lifecycle. Whether it is swallowed is decided by what its key's
    /// presses did ([`place`](Self::place)).
    fn on_release(&mut self, event: KeyEvent, now: u64) {
        let key: KeyCode = (event.vk, event.extended);
        self.lone_modifier = self.lone_modifier.after_release(key, now);
        self.held_modifiers.remove(&key);
    }

    /// What part a key plays in the press being decided. A configured
    /// modifier key acts as the modifier unless its press has been handed to
    /// the operating system, in which case it is just the key on the keycap.
    fn role_of(&self, key: KeyCode, hands_to_os: bool) -> KeyRole {
        let (vk, extended) = key;
        if !hands_to_os && self.is_verbatim_modifier(vk, extended) {
            KeyRole::Modifier
        } else if let Some(name) = keys::name_from_vk(vk, extended) {
            KeyRole::Named(name)
        } else {
            KeyRole::Unnamed
        }
    }

    /// The repeat count this emission carries, advancing the multi-press
    /// streak: an auto-repeat of a held key counts as a press, measured
    /// from the previous one, as NVDA counts it (`docs/nvda/input.md`, "Script resolution").
    fn count_press(&mut self, gesture: &GestureId, now: u64) -> u8 {
        self.repeat_count = match &self.last_gesture {
            Some((last, at))
                if last == gesture && since(*at, now) < self.config.multi_press_timeout =>
            {
                self.repeat_count.saturating_add(1)
            }
            _ => 0,
        };
        self.last_gesture = Some((gesture.clone(), now));
        self.repeat_count
    }

    /// Whether the given key is configured to act as the Verbatim modifier.
    fn is_verbatim_modifier(&self, vk: u16, extended: bool) -> bool {
        (self.config.keys.caps_lock && vk == VK_CAPITAL)
            || (self.config.keys.insert && vk == VK_INSERT && extended)
            || (self.config.keys.numpad_insert && vk == VK_INSERT && !extended)
    }

    /// Builds the normalized gesture identifier for the key going down, from
    /// the held modifiers (generalized to their generic names) plus the main
    /// key name.
    fn build_gesture(&self, current_key: KeyCode, main: KeyPart) -> GestureId {
        let mut parts: Vec<KeyPart> =
            Vec::with_capacity(self.held_modifiers.len().saturating_add(1));
        for &(vk, extended) in &self.held_modifiers {
            // The key going down is the main key, not one of its own
            // modifiers, even when it is a modifier held across an auto-repeat.
            if (vk, extended) == current_key {
                continue;
            }
            if self.is_verbatim_modifier(vk, extended) {
                parts.push(keys::VERBATIM_MODIFIER_NAME);
            } else if let Some(name) = generic_modifier_name(vk) {
                parts.push(name);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_model::CaretMotion;

    /// Builds a map of bound gestures from raw identifiers.
    fn map_of(ids: &[&str]) -> GestureMap {
        GestureMap::new(ids.iter().map(|id| GestureId::parse(id).expect("valid id")))
    }

    /// A decision whole: what it does to speech, what the hook does, and
    /// whether the key is a modifier.
    fn decided(speech: Option<KeySpeechEffect>, act: Act, modifier: bool) -> Decision {
        Decision {
            speech,
            act,
            modifier,
        }
    }

    /// A transition that reaches the application now, reporting `typing`.
    const fn passes(typing: PressReport) -> Act {
        Act::Reaches {
            place: None,
            observed: None,
            typing,
            toggle: None,
        }
    }

    /// The same, deferred to `place` in line.
    const fn deferred(place: u32, typing: PressReport) -> Act {
        Act::Reaches {
            place: Some(place),
            observed: None,
            typing,
            toggle: None,
        }
    }

    /// The gesture `id`, raised for the `repeat`th time in a row.
    fn raised(id: &str, repeat: u8) -> RaisedGesture {
        RaisedGesture {
            gesture: GestureId::parse(id).expect("valid id"),
            repeat,
        }
    }

    /// The decision of a key that raises the gesture `id` for the
    /// `repeat`th time in a row, unmasked: speech is cancelled, and the key
    /// is no modifier.
    fn raised_once(id: &str, repeat: u8) -> Decision {
        let gesture = Act::Gesture {
            gesture: raised(id, repeat),
            mask: None,
        };
        decided(Some(KeySpeechEffect::Cancel), gesture, false)
    }

    /// A time on the run's shared clock, in microseconds, for a test to
    /// start from.
    const START: u64 = 1_000_000_000;

    /// `n` milliseconds, in microseconds.
    const fn ms(n: u64) -> u64 {
        n * 1_000
    }

    /// A caret key is held in a field and a terminal, Enter only in a field
    /// where no input method composes, and a focus with no text holds
    /// nothing.
    #[test]
    fn a_field_holds_caret_keys_and_enter_and_a_terminal_all_but_enter() {
        const RIGHT: u16 = 0x27;
        let permits = |text, composes: bool| {
            [RIGHT, VK_RETURN].map(|vk| HoldPermit::in_front(text, vk, || composes))
        };
        let (defer, hold) = (HoldPermit::Defer, HoldPermit::HoldAndDefer);
        assert_eq!(permits(FocusTextKind::None, false), [defer, defer]);
        assert_eq!(permits(FocusTextKind::Field, false), [hold, hold]);
        assert_eq!(permits(FocusTextKind::Field, true), [hold, defer]);
        assert_eq!(permits(FocusTextKind::Terminal, false), [hold, defer]);
        assert_eq!(permits(FocusTextKind::Terminal, true), [hold, defer]);
    }

    fn machine(config: DecisionConfig, ids: &[&str]) -> DecisionMachine {
        DecisionMachine::new(config, map_of(ids))
    }

    fn down(vk: u16, extended: bool) -> KeyEvent {
        KeyEvent::new(vk, extended, true)
    }

    fn up(vk: u16, extended: bool) -> KeyEvent {
        KeyEvent::new(vk, extended, false)
    }

    fn key(event: KeyEvent, now: u64) -> KeyInput {
        KeyInput::user(event, now)
    }

    const CAPS: u16 = 0x14;
    const INSERT: u16 = 0x2D;
    const V: u16 = 0x56;
    const Z: u16 = 0x5A;
    const A: u16 = 0x41;
    const CONTROL: u16 = 0x11;

    /// NVDA's `isModifier` (`keyboardHandler.py` 553 to 554): the Verbatim
    /// modifier acting as one, in share mode too, and Shift, Control, Alt
    /// and the Windows keys; not a letter, nor a release, nor the Verbatim
    /// key handed to Windows by a double tap.
    #[test]
    fn a_press_says_whether_its_key_is_a_modifier() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        let modifiers = [
            (CAPS, false),
            (INSERT, true),
            (CONTROL, false),
            (ALT, false),
        ];
        for (vk, extended) in modifiers {
            assert!(m.on_key(key(down(vk, extended), t)).modifier, "key {vk:#x}");
            assert!(!m.on_key(key(up(vk, extended), t)).modifier, "key {vk:#x}");
        }
        for (vk, extended) in [(LEFT_SHIFT, false), (LEFT_WINDOWS, true)] {
            assert!(m.on_key(key(down(vk, extended), t)).modifier, "key {vk:#x}");
            assert_eq!(
                m.on_key(key(up(vk, extended), t)),
                decided(None, passes(PressReport::Nothing), false)
            );
        }
        assert!(!m.on_key(key(down(A, false), t)).modifier);
        assert_eq!(
            m.on_key(key(up(A, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        // A double tap hands the second press to Windows.
        assert_eq!(
            m.on_key(key(down(CAPS, false), t + ms(10))),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t + ms(20))),
            decided(None, Act::Swallowed, false)
        );
        assert!(!m.on_key(key(down(CAPS, false), t + ms(30))).modifier);
        assert_eq!(
            m.on_key(key(up(CAPS, false), t + ms(40))),
            decided(None, passes(PressReport::Nothing), false)
        );
        let mut config = DecisionConfig::default();
        config.keys.share_modifier = true;
        let mut shared = machine(config, &[]);
        assert!(shared.on_key(key(down(INSERT, true), t)).modifier);
    }

    #[test]
    fn every_key_press_cancels_speech_bound_or_not() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        // A typed letter, a lone Control, the Verbatim modifier, and a bound
        // gesture all cancel; releases do nothing.
        for (vk, extended) in [(A, false), (CONTROL, false), (CAPS, false), (V, false)] {
            assert_eq!(
                m.on_key(key(down(vk, extended), t)).speech,
                Some(KeySpeechEffect::Cancel),
                "key {vk:#x}"
            );
        }
        assert_eq!(m.on_key(key(up(V, false), t)).speech, None);
        // The volume keys and a key Windows does not know leave speech alone.
        assert_eq!(m.on_key(key(down(0xAE, true), t)).speech, None);
        assert_eq!(m.on_key(key(down(0xFF, false), t)).speech, None);
    }

    #[test]
    fn with_the_typed_character_interrupt_off_typing_and_shift_leave_speech_alone() {
        let config = DecisionConfig {
            interrupt_for_characters: false,
            ..DecisionConfig::default()
        };
        let mut m = machine(config, &[]);
        let t = START;
        assert_eq!(m.on_key(key(down(A, false), t)).speech, None);
        assert_eq!(
            m.on_key(key(up(A, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(m.on_key(key(down(0x20, false), t)).speech, None);
        assert_eq!(
            m.on_key(key(up(0x20, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        // Shift no longer pauses, and Shift with a letter is still typing.
        assert_eq!(m.on_key(key(down(0xA0, false), t)).speech, None);
        assert_eq!(m.on_key(key(down(A, false), t)).speech, None);
        assert_eq!(
            m.on_key(key(up(A, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(
            m.on_key(key(up(0xA0, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        // A modified letter and a command key still cancel.
        assert_eq!(
            m.on_key(key(down(CONTROL, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::Translated),
                true
            )
        );
        assert_eq!(
            m.on_key(key(down(A, false), t)).speech,
            Some(KeySpeechEffect::Cancel)
        );
        assert_eq!(
            m.on_key(key(up(A, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(
            m.on_key(key(up(CONTROL, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(
            m.on_key(key(down(0x0D, false), t)).speech,
            Some(KeySpeechEffect::Cancel)
        );
    }

    #[test]
    fn with_the_enter_interrupt_off_enter_leaves_speech_alone() {
        let config = DecisionConfig {
            interrupt_for_enter: false,
            ..DecisionConfig::default()
        };
        let mut m = machine(config, &[]);
        let t = START;
        assert_eq!(m.on_key(key(down(0x0D, false), t)).speech, None);
        assert_eq!(
            m.on_key(key(up(0x0D, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(
            m.on_key(key(down(A, false), t)).speech,
            Some(KeySpeechEffect::Cancel)
        );
    }

    #[test]
    fn with_num_lock_on_numpad_plus_types_its_character() {
        let mut m = machine(DecisionConfig::default(), &["kb:numpadplus"]);
        let t = START;
        let plus = 0x6B;
        assert_eq!(
            m.on_key(key(down(plus, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:numpadplus", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            m.on_key(key(up(plus, false), t)),
            decided(None, Act::Swallowed, false)
        );
        let decision = m.on_key(KeyInput {
            num_lock: true,
            ..KeyInput::user(down(plus, false), t)
        });
        assert_eq!(
            decision,
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert!(decision.emitted().is_none());
        assert_eq!(
            m.on_key(key(up(plus, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
    }

    #[test]
    fn an_observed_gesture_passes_and_is_reported() {
        let map = GestureMap::new([GestureId::parse("kb:v+verbatim").expect("valid id")])
            .with_observed([GestureId::parse("kb:leftarrow").expect("valid id")]);
        let mut m = DecisionMachine::new(DecisionConfig::default(), map);
        let t = START;
        let left = 0x25;
        let decision = m.on_key(key(down(left, true), t));
        assert_eq!(
            decision,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: Some(raised("kb:leftarrow", 0)),
                    typing: PressReport::Translated,
                    toggle: None
                },
                false
            )
        );
        assert!(decision.emitted().is_none());
        let observed = decision.observed().expect("observed");
        assert_eq!(observed.gesture.as_str(), "kb:leftarrow");
        assert_eq!(observed.repeat, 0);
        assert_eq!(
            m.on_key(key(up(left, true), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        // The numpad twin is a different key and is not observed.
        assert!(m.on_key(key(down(left, false), t)).observed().is_none());
    }

    #[test]
    fn shift_alone_toggles_pause_once_per_press() {
        let mut m = machine(DecisionConfig::default(), &[]);
        let t = START;
        let left_shift = 0xA0;
        assert_eq!(
            m.on_key(key(down(left_shift, false), t)).speech,
            Some(KeySpeechEffect::TogglePause)
        );
        // Held: Windows repeats the press, which must not toggle again.
        assert_eq!(m.on_key(key(down(left_shift, false), t)).speech, None);
        assert_eq!(
            m.on_key(key(up(left_shift, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(
            m.on_key(key(down(left_shift, false), t)).speech,
            Some(KeySpeechEffect::TogglePause)
        );
    }

    /// A Verbatim modifier down when the input desktop switched away gets
    /// no release; once the machine is told, V alone types, forming no
    /// gesture with it.
    #[test]
    fn a_switch_away_forgets_the_modifier_held_before_it() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        m.desktop(1, Vec::new);
        let v_down = m.on_key(key(down(V, false), t));
        assert_eq!(
            v_down,
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert!(v_down.emitted().is_none());
    }

    /// An Alt the keyboard has physically down at a switch stays down,
    /// as NVDA reads Alt from the keyboard's state, and its release
    /// reaches the application and lets it go.
    #[test]
    fn a_switch_keeps_the_alt_physically_down() {
        let mut m = machine(DecisionConfig::default(), &[]);
        let t = START;
        assert_eq!(
            m.on_key(key(down(ALT, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::Translated),
                true
            )
        );
        m.desktop(1, || vec![(ALT, false)]);
        assert!(m.alt_down());
        assert_eq!(
            m.on_key(key(up(ALT, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert!(!m.alt_down());
        m.desktop(2, Vec::new);
        assert!(!m.alt_down());
    }

    #[test]
    fn caps_then_v_emits_and_swallows_all_four_transitions() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;

        let caps_down = m.on_key(key(down(CAPS, false), t));
        assert_eq!(
            caps_down,
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert!(caps_down.emitted().is_none());

        let v_down = m.on_key(key(down(V, false), t));
        assert_eq!(
            v_down,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        let emitted = v_down.emitted().expect("gesture emitted");
        assert_eq!(emitted.gesture.as_str(), "kb:v+verbatim");

        assert_eq!(
            m.on_key(key(up(V, false), t)),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, Act::Swallowed, false)
        );
    }

    #[test]
    fn double_tap_within_timeout_toggles_caps_lock_through() {
        let mut m = machine(DecisionConfig::default(), &[]);
        let t = START;

        // First tap acts as the modifier and is swallowed.
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, Act::Swallowed, false)
        );

        // Second tap, comfortably inside the window, passes through both
        // transitions so the OS toggles caps lock.
        let t2 = t + ms(100);
        let second = m.on_key(key(down(CAPS, false), t2));
        assert_eq!(
            second,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: None,
                    typing: PressReport::Translated,
                    toggle: Some(ToggleKey::CapsLock)
                },
                false
            )
        );
        assert!(
            !matches!(second.act, Act::Shared { .. }),
            "Verbatim alone decides its fate"
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t2)),
            decided(None, passes(PressReport::Nothing), false)
        );

        // In share mode the double tap passes for the screen reader behind
        // Verbatim, which decides whether it reaches the operating system.
        let mut m = machine(
            DecisionConfig {
                keys: VerbatimKeys {
                    share_modifier: true,
                    ..VerbatimKeys::default()
                },
                ..DecisionConfig::default()
            },
            &[],
        );
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Shared { place: None },
                true
            )
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        let second = m.on_key(key(down(CAPS, false), t2));
        assert_eq!(
            second,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Shared { place: None },
                false
            )
        );
        assert_eq!(second.act, Act::Shared { place: None });
    }

    #[test]
    fn tap_then_wait_past_timeout_acts_as_modifier_again() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;

        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, Act::Swallowed, false)
        );

        // Beyond the timeout, caps acts as the modifier again.
        let t2 = t + ms(600);
        assert_eq!(
            m.on_key(key(down(CAPS, false), t2)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let v = m.on_key(key(down(V, false), t2));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            v.emitted().expect("emitted").gesture.as_str(),
            "kb:v+verbatim"
        );
    }

    #[test]
    fn triple_tap_second_passes_and_third_is_modifier() {
        let mut m = machine(DecisionConfig::default(), &[]);
        let t = START;

        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, Act::Swallowed, false)
        );

        let t2 = t + ms(100);
        assert_eq!(
            m.on_key(key(down(CAPS, false), t2)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: None,
                    typing: PressReport::Translated,
                    toggle: Some(ToggleKey::CapsLock)
                },
                false
            )
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t2)),
            decided(None, passes(PressReport::Nothing), false)
        );

        // The passed-through tap does not arm another passthrough; the next
        // press is the modifier again.
        let t3 = t2 + ms(100);
        assert_eq!(
            m.on_key(key(down(CAPS, false), t3)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
    }

    #[test]
    fn extended_insert_acts_as_modifier() {
        // The modifier always names itself `verbatim` in the gesture, whether
        // caps lock, insert, or numpad insert is the physical key.
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        assert_eq!(
            m.on_key(key(down(INSERT, true), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            v.emitted().expect("emitted").gesture.as_str(),
            "kb:v+verbatim"
        );
    }

    #[test]
    fn numpad_insert_acts_as_modifier_and_is_distinct() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        // Non-extended insert is the numpad insert.
        assert_eq!(
            m.on_key(key(down(INSERT, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        let emitted = v.emitted().expect("emitted");
        assert_eq!(emitted.gesture.as_str(), "kb:v+verbatim");
        assert_eq!(emitted.repeat, 0);

        // It is told apart from the extended Insert: with only that one a
        // modifier, the numpad Insert passes and V is an ordinary key.
        let config = DecisionConfig {
            keys: VerbatimKeys {
                numpad_insert: false,
                ..VerbatimKeys::default()
            },
            ..DecisionConfig::default()
        };
        let mut m = machine(config, &["kb:v+verbatim"]);
        assert_eq!(
            m.on_key(key(down(INSERT, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert!(v.emitted().is_none());
    }

    #[test]
    fn insert_disabled_when_only_numpad_configured() {
        let config = DecisionConfig {
            keys: VerbatimKeys {
                caps_lock: false,
                insert: false,
                ..VerbatimKeys::default()
            },
            ..DecisionConfig::default()
        };
        let mut m = machine(config, &["kb:v+verbatim"]);
        let t = START;
        // Extended insert is not a modifier here, so it passes through and V
        // is an ordinary keystroke.
        assert_eq!(
            m.on_key(key(down(INSERT, true), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert!(v.emitted().is_none());
    }

    #[test]
    fn verbatim_plus_unbound_key_passes_through_bare() {
        // NVDA behavior: the modifier stays swallowed, but an unbound
        // companion key reaches the application as a bare keypress, so an
        // unrecognized chord is not eaten.
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let z = m.on_key(key(down(Z, false), t));
        assert_eq!(
            z,
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert!(z.emitted().is_none());
        assert_eq!(
            m.on_key(key(up(Z, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        // The bound chord still works after the passed-through key, and the
        // modifier's own transitions remain swallowed throughout.
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            v.emitted().expect("emitted").gesture.as_str(),
            "kb:v+verbatim"
        );
        assert_eq!(
            m.on_key(key(up(V, false), t)),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, Act::Swallowed, false)
        );
    }

    #[test]
    fn control_verbatim_key_builds_normalized_chord() {
        let mut m = machine(DecisionConfig::default(), &["kb:control+v+verbatim"]);
        let t = START;
        // Control alone passes through and is tracked as a held modifier.
        assert_eq!(
            m.on_key(key(down(CONTROL, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::Translated),
                true
            )
        );
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:control+v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            v.emitted().expect("emitted").gesture.as_str(),
            "kb:control+v+verbatim"
        );
    }

    #[test]
    fn generalized_modifier_uses_generic_name() {
        // A right-control variant must generalize to `control`.
        let mut m = machine(DecisionConfig::default(), &["kb:control+v+verbatim"]);
        let t = START;
        assert_eq!(
            m.on_key(key(down(0xA3, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::Translated),
                true
            )
        ); // right control
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v.emitted().expect("emitted").gesture.as_str(),
            "kb:control+v+verbatim"
        );
    }

    #[test]
    fn injected_events_are_treated_like_physical() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        let caps = KeyEvent {
            injected: true,
            ..down(CAPS, false)
        };
        let v = KeyEvent {
            injected: true,
            ..down(V, false)
        };
        assert_eq!(
            m.on_key(key(caps, t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let decision = m.on_key(key(v, t));
        assert_eq!(
            decision,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        let emitted = decision.emitted().expect("emitted");
        assert_eq!(emitted.gesture.as_str(), "kb:v+verbatim");
        assert_eq!(emitted.repeat, 0);
    }

    #[test]
    fn trapped_key_up_swallowed_while_unrelated_key_up_passes() {
        let mut m = machine(DecisionConfig::default(), &[]);
        let t = START;

        // An ordinary keystroke with no modifier passes on the way down and up.
        assert_eq!(
            m.on_key(key(down(A, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert_eq!(
            m.on_key(key(up(A, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );

        // The modifier is trapped on the way down and again on the way up.
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, Act::Swallowed, false)
        );
    }

    #[test]
    fn unknown_vk_passes_through_even_with_modifier_held() {
        let mut m = machine(DecisionConfig::default(), &[]);
        let t = START;
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        // 0x07 is undefined and unnamed; it passes through.
        assert_eq!(
            m.on_key(key(down(0x07, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
    }

    #[test]
    fn solo_bound_gesture_fires_without_modifier() {
        // No Verbatim modifier held, but F6 is bound as a solo gesture.
        let mut m = machine(DecisionConfig::default(), &["kb:f6"]);
        let t = START;
        let f6 = m.on_key(key(down(0x75, false), t)); // VK_F6
        assert_eq!(
            f6,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:f6", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(f6.emitted().expect("emitted").gesture.as_str(), "kb:f6");
        assert_eq!(
            m.on_key(key(up(0x75, false), t)),
            decided(None, Act::Swallowed, false)
        );
    }

    #[test]
    fn modifier_only_gesture_can_be_bound() {
        // Binding the modifier alone still emits while swallowing.
        let mut m = machine(DecisionConfig::default(), &["kb:verbatim"]);
        let t = START;
        let caps = m.on_key(key(down(CAPS, false), t));
        assert_eq!(
            caps,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:verbatim", 0),
                    mask: None
                },
                true
            )
        );
        assert_eq!(
            caps.emitted().expect("emitted").gesture.as_str(),
            "kb:verbatim"
        );
    }

    #[test]
    fn share_mode_passes_modifier_transitions_but_chords_still_fire() {
        // With share_modifier on, the modifier's own down and up pass down
        // the hook chain (for a screen reader hooked behind Verbatim), an
        // unbound companion key passes so that reader can form the chord,
        // and bound Verbatim chords still fire and are swallowed.
        let config = DecisionConfig {
            keys: VerbatimKeys {
                share_modifier: true,
                ..VerbatimKeys::default()
            },
            ..DecisionConfig::default()
        };
        let mut m = machine(config, &["kb:v+verbatim"]);
        let t = START;

        let caps = m.on_key(key(down(CAPS, false), t));
        assert_eq!(
            caps,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Shared { place: None },
                true
            )
        );
        assert_eq!(
            caps.act,
            Act::Shared { place: None },
            "passed as the shared modifier"
        );
        let z = m.on_key(key(down(Z, false), t));
        assert!(!matches!(z.act, Act::Shared { .. }));
        assert_eq!(
            z,
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert!(z.emitted().is_none());
        assert_eq!(
            m.on_key(key(up(Z, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );

        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            v.emitted().expect("emitted").gesture.as_str(),
            "kb:v+verbatim"
        );
        assert_eq!(
            m.on_key(key(up(V, false), t)),
            decided(None, Act::Swallowed, false)
        );

        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
    }

    #[test]
    fn auto_repeat_of_modifier_does_not_break_chords() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        // Caps auto-repeats (repeated down with no up).
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let v = m.on_key(key(down(V, false), t));
        assert_eq!(
            v,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            v.emitted().expect("emitted").gesture.as_str(),
            "kb:v+verbatim"
        );
    }

    /// Presses and releases `kb:v+verbatim` once as a genuine (non-repeated)
    /// press at time `t`, returning the repeat count it carried.
    fn press_v_verbatim(m: &mut DecisionMachine, t: u64) -> u8 {
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let v = m.on_key(key(down(V, false), t));
        let repeat = v.emitted().expect("emitted").repeat;
        let gesture = Act::Gesture {
            gesture: raised("kb:v+verbatim", repeat),
            mask: None,
        };
        assert_eq!(v, decided(Some(KeySpeechEffect::Cancel), gesture, false));
        assert_eq!(
            m.on_key(key(up(V, false), t)),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t)),
            decided(None, Act::Swallowed, false)
        );
        repeat
    }

    #[test]
    fn first_press_carries_repeat_zero() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        assert_eq!(press_v_verbatim(&mut m, t), 0);
    }

    /// Each press within the multi-press timeout of the one before counts
    /// one more; a press after it has elapsed starts again at 0.
    #[test]
    fn presses_within_the_window_count_up_and_one_after_it_starts_again() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let mut t = START;
        let mut repeats = vec![press_v_verbatim(&mut m, t)];
        for gap in [100, 100, 600] {
            t += ms(gap);
            repeats.push(press_v_verbatim(&mut m, t));
        }
        // The last is well past the 500 ms timeout since the third press.
        assert_eq!(repeats, [0, 1, 2, 0]);
    }

    #[test]
    fn a_different_gesture_resets_the_streak() {
        let mut m = machine(
            DecisionConfig::default(),
            &["kb:v+verbatim", "kb:a+verbatim"],
        );
        let t = START;
        assert_eq!(press_v_verbatim(&mut m, t), 0);

        // Press a different bound gesture within the window.
        let t2 = t + ms(100);
        assert_eq!(
            m.on_key(key(down(CAPS, false), t2)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let a = m.on_key(key(down(A, false), t2));
        assert_eq!(
            a,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:a+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            m.on_key(key(up(A, false), t2)),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t2)),
            decided(None, Act::Swallowed, false)
        );
        // verbatim+v again, still within the original window: the streak
        // was broken by the different gesture, so this is a fresh press.
        let t3 = t2 + ms(100);
        assert_eq!(press_v_verbatim(&mut m, t3), 0);
    }

    #[test]
    fn an_unbound_key_between_presses_resets_the_streak_but_a_modifier_does_not() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        assert_eq!(press_v_verbatim(&mut m, t), 0);
        let t2 = t + ms(50);
        assert_eq!(
            m.on_key(key(down(CONTROL, false), t2)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::Translated),
                true
            )
        );
        assert_eq!(
            m.on_key(key(up(CONTROL, false), t2)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(
            press_v_verbatim(&mut m, t2 + ms(50)),
            1,
            "a lone modifier does not end the streak"
        );
        let t3 = t2 + ms(100);
        assert_eq!(
            m.on_key(key(down(A, false), t3)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert_eq!(
            m.on_key(key(up(A, false), t3)),
            decided(None, passes(PressReport::Nothing), false)
        );
        assert_eq!(
            press_v_verbatim(&mut m, t3 + ms(50)),
            0,
            "an unbound key ends it, as in NVDA"
        );
    }

    /// Holding the gesture's own key down auto-repeats its key-down with
    /// no intervening key-up: each auto-repeat within the multi-press
    /// timeout of the one before counts as a further press, as NVDA counts
    /// it (`docs/nvda/input.md`, "Script resolution"). Derived from
    /// NVDA's pinned source, since injected key downs do not auto-repeat
    /// and no capture could be made (Dickson's ruling of 2026-11-20 for
    /// captures that cannot be made).
    #[test]
    fn auto_repeat_advances_the_repeat_count() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let t = START;
        assert_eq!(
            m.on_key(key(down(CAPS, false), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        let first = m.on_key(key(down(V, false), t));
        assert_eq!(first, raised_once("kb:v+verbatim", 0));

        // Auto-repeat: V goes down again with no key-up in between, each
        // within the timeout of the one before.
        let repeat1 = m.on_key(key(down(V, false), t + ms(400)));
        assert_eq!(
            repeat1,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 1),
                    mask: None
                },
                false
            )
        );
        let repeat2 = m.on_key(key(down(V, false), t + ms(800)));
        assert_eq!(
            repeat2,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim", 2),
                    mask: None
                },
                false
            )
        );

        assert_eq!(
            m.on_key(key(up(V, false), t + ms(800))),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.on_key(key(up(CAPS, false), t + ms(800))),
            decided(None, Act::Swallowed, false)
        );
        // A second press afterward, within the window, is the fourth.
        assert_eq!(press_v_verbatim(&mut m, t + ms(850)), 3);
    }

    #[test]
    fn repeat_count_saturates_instead_of_overflowing() {
        let mut m = machine(DecisionConfig::default(), &["kb:v+verbatim"]);
        let mut t = START;
        let mut last = 0;
        for _ in 0..=300 {
            last = press_v_verbatim(&mut m, t);
            t += ms(10);
        }
        assert_eq!(last, u8::MAX);
    }

    const RIGHT: u16 = 0x27;
    /// Right Arrow's caret key.
    const RIGHT_KEY: CaretKey = CaretKey {
        motion: CaretMotion::NextCharacter,
        select: false,
    };
    const X: u16 = 0x58;
    const ESCAPE: u16 = 0x1B;

    /// A machine binding Verbatim+Right Arrow, holding Right Arrow and
    /// observing Escape.
    fn holding_machine() -> DecisionMachine {
        let id = |raw| GestureId::parse(raw).expect("valid id");
        DecisionMachine::new(
            DecisionConfig::default(),
            GestureMap::new([id("kb:rightarrow+verbatim")])
                .with_observed([id("kb:escape")])
                .with_held([(id("kb:rightarrow"), RIGHT_KEY)]),
        )
    }

    /// The user's `event` at `now`, with `permit`.
    fn with(permit: HoldPermit, event: KeyEvent, now: u64) -> KeyInput {
        KeyInput::user(event, now).permitted(permit)
    }

    const HOLD: HoldPermit = HoldPermit::HoldAndDefer;

    /// While a held key has not reached the application, every later key
    /// that would pass, a typed letter and its release included, is
    /// deferred behind it in the order pressed, and the letter still
    /// reports what it types; a later caret key is held in its own turn.
    /// Once the keys passed on come back, up to the last one held back,
    /// keys pass again; one passed on with a later place clears those
    /// before it, which Windows may have dropped.
    #[test]
    fn keys_behind_a_held_key_are_deferred_in_order_until_it_is_passed_on() {
        let mut m = holding_machine();
        let t = START;
        let held = m.on_key(with(HOLD, down(RIGHT, true), t));
        assert_eq!(
            held,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        assert_eq!(held.typing(), PressReport::Nothing);
        assert_eq!(
            m.on_key(with(HOLD, up(RIGHT, true), t)),
            decided(None, Act::Swallowed, false)
        );
        let x = m.on_key(with(HOLD, down(X, false), t));
        assert_eq!(
            x,
            decided(
                Some(KeySpeechEffect::Cancel),
                deferred(2, PressReport::TranslatedOrPassed),
                false
            )
        );
        assert_eq!(x.typing(), PressReport::TranslatedOrPassed);
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 3
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(HOLD, up(X, false), t)),
            decided(None, deferred(4, PressReport::Nothing), false)
        );
        // The first Right Arrow and the letter come back passed on: the
        // keys behind them still wait.
        m.passed_on(1);
        m.passed_on(2);
        assert_eq!(
            m.on_key(with(HOLD, down(X, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                deferred(5, PressReport::TranslatedOrPassed),
                false
            )
        );
        // The last key held back comes back, clearing the second Right
        // Arrow and the letter's release though they never came: a key
        // pressed now passes.
        m.passed_on(5);
        assert!(!m.has_outstanding());
        assert_eq!(
            m.on_key(with(HOLD, down(X, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert_eq!(
            m.on_key(with(HOLD, up(X, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        // The modifiers and releases sent around a held key carry no
        // place, and clear nothing.
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 6
                },
                false
            )
        );
        m.passed_on(0);
        assert_eq!(
            m.on_key(with(HOLD, down(X, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                deferred(7, PressReport::TranslatedOrPassed),
                false
            )
        );
    }

    /// A lock key pressed while a held key has not reached the application
    /// passes at once, press and release, and is not deferred: its state is
    /// announced from Windows' own, and Windows translates the numpad's
    /// keys by Num Lock's state before the hook sees them. Caps Lock, the
    /// Verbatim key by default, reaches the application on a double press,
    /// whose first press is the Verbatim key's and swallowed. A letter after
    /// them is still deferred.
    #[test]
    fn a_lock_key_passes_at_once_behind_a_held_key() {
        let mut m = holding_machine();
        let t = START;
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        let mut decisions = Vec::new();
        for (vk, extended, presses) in [(CAPS, false, 2), (0x90, true, 1), (0x91, false, 1)] {
            for _ in 0..presses {
                for event in [down(vk, extended), up(vk, extended)] {
                    decisions.push(m.on_key(with(HOLD, event, t + ms(10))));
                }
            }
        }
        let cancel = Some(KeySpeechEffect::Cancel);
        let toggles = |toggle| Act::Reaches {
            place: None,
            observed: None,
            typing: PressReport::Translated,
            toggle: Some(toggle),
        };
        let released = decided(None, passes(PressReport::Nothing), false);
        assert_eq!(
            decisions,
            [
                decided(cancel, Act::Swallowed, true),
                decided(None, Act::Swallowed, false),
                decided(cancel, toggles(ToggleKey::CapsLock), false),
                released.clone(),
                decided(cancel, toggles(ToggleKey::NumLock), false),
                released.clone(),
                decided(cancel, toggles(ToggleKey::ScrollLock), false),
                released,
            ]
        );
        assert_eq!(
            m.on_key(with(HOLD, down(X, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                deferred(2, PressReport::TranslatedOrPassed),
                false
            )
        );
    }

    /// While Core's view lets keys be held and the focus has text, a caret
    /// key in the held set is held back, press and release, and reported
    /// observed; a key observed but not held (Escape) still passes; with
    /// the focus without text the caret key passes and is reported
    /// observed, as before.
    #[test]
    fn a_caret_key_is_held_while_holding_is_on() {
        let mut m = holding_machine();
        let t = START;
        let held = m.on_key(with(HOLD, down(RIGHT, true), t));
        assert_eq!(
            held,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        assert_eq!(
            held.observed().map(|observed| observed.gesture.clone()),
            Some(GestureId::parse("kb:rightarrow").expect("valid id"))
        );
        assert_eq!(
            m.on_key(with(HOLD, up(RIGHT, true), t)),
            decided(None, Act::Swallowed, false)
        );
        m.passed_on(1);
        let escape = m.on_key(with(HOLD, down(ESCAPE, false), t));
        assert_eq!(
            escape,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: Some(raised("kb:escape", 0)),
                    typing: PressReport::Translated,
                    toggle: None
                },
                false
            )
        );
        assert!(escape.observed().is_some());
        assert_eq!(
            m.on_key(with(HOLD, up(ESCAPE, false), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
        let defer = HoldPermit::Defer;
        let passed = m.on_key(with(defer, down(RIGHT, true), t));
        assert_eq!(
            passed,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: Some(raised("kb:rightarrow", 0)),
                    typing: PressReport::Translated,
                    toggle: None
                },
                false
            )
        );
        assert!(passed.observed().is_some());
        assert_eq!(
            m.on_key(with(defer, up(RIGHT, true), t)),
            decided(None, passes(PressReport::Nothing), false)
        );
    }

    /// Enter, held only: while Core's view lets keys be held and the focus
    /// has text, it is held and reported observed, as a caret key; with
    /// keys not held, it passes, reported as the text it types and as no
    /// gesture; behind a held key it is held in its own turn.
    #[test]
    fn a_gesture_held_only_is_observed_only_when_held() {
        const ENTER: u16 = 0x0D;
        let id = |raw| GestureId::parse(raw).expect("valid id");
        let mut m = DecisionMachine::new(
            DecisionConfig::default(),
            GestureMap::new([])
                .with_held([(id("kb:rightarrow"), RIGHT_KEY)])
                .with_held_only([(
                    id("kb:enter"),
                    CaretKey {
                        motion: CaretMotion::NewLine,
                        select: false,
                    },
                )]),
        );
        let t = START;
        let held = m.on_key(with(HOLD, down(ENTER, false), t));
        assert_eq!(
            held,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:enter", 0),
                    key: CaretKey {
                        motion: CaretMotion::NewLine,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        assert_eq!(
            held.observed().map(|observed| observed.gesture.clone()),
            Some(id("kb:enter"))
        );
        assert_eq!(held.typing(), PressReport::Nothing);
        assert_eq!(
            m.on_key(with(HOLD, up(ENTER, false), t)),
            decided(None, Act::Swallowed, false)
        );
        m.passed_on(1);
        for permit in [HoldPermit::Defer, HoldPermit::None] {
            let passed = m.on_key(with(permit, down(ENTER, false), t));
            assert_eq!(
                passed,
                decided(
                    Some(KeySpeechEffect::Cancel),
                    passes(PressReport::TranslatedOrPassed),
                    false
                ),
                "{permit:?}"
            );
            assert_eq!(passed.observed(), None, "{permit:?}");
            assert_eq!(
                passed.typing(),
                PressReport::TranslatedOrPassed,
                "{permit:?}"
            );
            assert_eq!(
                m.on_key(with(permit, up(ENTER, false), t)),
                decided(None, passes(PressReport::Nothing), false),
                "{permit:?}"
            );
        }
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 2
                },
                false
            )
        );
        let behind = m.on_key(with(HOLD, down(ENTER, false), t));
        assert_eq!(
            behind,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:enter", 0),
                    key: CaretKey {
                        motion: CaretMotion::NewLine,
                        select: false
                    },
                    place: 3
                },
                false
            )
        );
        assert!(behind.observed().is_some());
    }

    #[test]
    fn a_key_with_a_meaning_outside_the_text_is_not_watched() {
        // Pause, Print Screen, Sleep, Volume Up, Play/Pause, Launch Mail.
        for vk in [0x13, 0x2C, 0x5F, 0xAF, 0xB3, 0xB4] {
            assert!(!may_edit(vk), "{vk:#04x}");
        }
        // Left Control and Caps Lock, as before.
        for vk in [0xA2, 0x14] {
            assert!(!may_edit(vk), "{vk:#04x}");
        }
        // Keys Verbatim does not know that may move the caret: bash's
        // Control+A and Alt+F, and F3, Find Next.
        for vk in [0x41, 0x46, 0x72] {
            assert!(may_edit(vk), "{vk:#04x}");
        }
    }

    #[test]
    fn a_held_keys_release_is_swallowed_after_its_pass_on() {
        let mut m = holding_machine();
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        m.passed_on(1);
        assert_eq!(
            m.on_key(with(HOLD, up(RIGHT, true), START)),
            decided(None, Act::Swallowed, false)
        );
    }

    /// Verbatim+Right Arrow pressed twice, its count reaching 1; then Right
    /// Arrow held in text, which ends the streak, the Verbatim modifier
    /// pressed, and Right's auto-repeat completing the gesture: that
    /// auto-repeat is a fresh press, counted 0 rather than carrying the
    /// streak's 1, and each auto-repeat after it counts as a further press,
    /// as NVDA counts it (`docs/nvda/input.md`, "Script resolution").
    #[test]
    fn a_held_keys_auto_repeat_completing_a_gesture_counts_as_a_fresh_press() {
        let mut m = holding_machine();
        let right = |m: &mut DecisionMachine, now| m.on_key(with(HOLD, down(RIGHT, true), now));
        let raised_right = |repeat| raised_once("kb:rightarrow+verbatim", repeat);
        let mut t = START;
        for expected in [0, 1] {
            assert_eq!(
                m.on_key(with(HOLD, down(INSERT, true), t)),
                decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
            );
            assert_eq!(right(&mut m, t), raised_right(expected));
            assert_eq!(
                m.on_key(with(HOLD, up(RIGHT, true), t)),
                decided(None, Act::Swallowed, false)
            );
            assert_eq!(
                m.on_key(with(HOLD, up(INSERT, true), t)),
                decided(None, Act::Swallowed, false)
            );
            t += ms(33);
        }
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(HOLD, down(INSERT, true), t + ms(33))),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(right(&mut m, t + ms(66)), raised_right(0));
        assert_eq!(right(&mut m, t + ms(99)), raised_right(1));
    }

    /// Right Arrow held in a search box whose results list takes the focus:
    /// its auto-repeat after holding switches off passes, and so does its
    /// release, so the list and Windows see the key come up.
    #[test]
    fn a_held_keys_auto_repeat_passed_after_holding_switches_off_has_its_release_passed() {
        let mut m = holding_machine();
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        m.passed_on(1);
        let none = HoldPermit::None;
        assert_eq!(
            m.on_key(with(none, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: Some(raised("kb:rightarrow", 0)),
                    typing: PressReport::Translated,
                    toggle: None
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(none, up(RIGHT, true), START)),
            decided(None, passes(PressReport::Nothing), false)
        );
    }

    /// Verbatim+Right Arrow, the modifier let go before Right: Right's
    /// auto-repeat passes, and so does its release.
    #[test]
    fn a_gestures_key_whose_auto_repeat_passes_after_the_modifier_is_let_go_has_its_release_passed()
    {
        let mut m = holding_machine();
        let none = HoldPermit::None;
        assert_eq!(
            m.on_key(with(none, down(INSERT, true), START)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(
            m.on_key(with(none, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:rightarrow+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(none, up(INSERT, true), START)),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.on_key(with(none, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: Some(raised("kb:rightarrow", 0)),
                    typing: PressReport::Translated,
                    toggle: None
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(none, up(RIGHT, true), START)),
            decided(None, passes(PressReport::Nothing), false)
        );
    }

    /// Right Arrow passed, then held once the focus has text: the held
    /// press is sent again with its own release, so the user's release is
    /// swallowed rather than reach the application a second time.
    #[test]
    fn a_held_press_after_one_that_passed_has_its_release_swallowed() {
        let mut m = holding_machine();
        let none = HoldPermit::None;
        assert_eq!(
            m.on_key(with(none, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: Some(raised("kb:rightarrow", 0)),
                    typing: PressReport::Translated,
                    toggle: None
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(HOLD, up(RIGHT, true), START)),
            decided(None, Act::Swallowed, false)
        );
    }

    #[test]
    fn passed_on_changes_only_the_line() {
        let mut m = holding_machine();
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        assert_eq!(
            m.on_key(with(HOLD, down(X, false), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                deferred(2, PressReport::TranslatedOrPassed),
                false
            )
        );
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 3
                },
                false
            )
        );
        let mut expected = m.clone();
        m.passed_on(9);
        assert_eq!(m, expected);
        m.passed_on(2);
        expected.line.drain(..2);
        assert_eq!(m, expected);
    }

    /// Verbatim's own keys pass, neither held nor deferred though a key
    /// waits in line and the focus has text, and report no speech effect,
    /// observed gesture or typing.
    #[test]
    fn own_input_is_neither_held_nor_deferred_and_reports_nothing_passed() {
        let mut m = holding_machine();
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), START)),
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Held {
                    gesture: raised("kb:rightarrow", 0),
                    key: CaretKey {
                        motion: CaretMotion::NextCharacter,
                        select: false
                    },
                    place: 1
                },
                false
            )
        );
        for event in [
            down(CONTROL, false),
            up(CONTROL, false),
            down(ESCAPE, false),
        ] {
            let decision = m.on_key(with(HOLD, event, START).by(KeySource::Own));
            let modifier = event.pressed && event.vk == CONTROL;
            assert_eq!(
                decision,
                decided(None, passes(PressReport::Nothing), modifier),
                "{event:?}"
            );
        }
    }

    const ALT: u16 = 0xA4;
    const RIGHT_ALT: u16 = 0xA5;
    const HOME: u16 = 0x24;
    const LEFT_WINDOWS: u16 = 0x5B;
    const LEFT_SHIFT: u16 = 0xA0;
    const LEFT_CONTROL: u16 = 0xA2;

    /// The user's `event` at `now` with `permit`, where Core's view lets
    /// keys be held, so that a gesture may be masked.
    fn masking(permit: HoldPermit, event: KeyEvent, now: u64) -> KeyInput {
        KeyInput::user(event, now).permitted(permit).masking()
    }

    /// The decision of each press of `keys`, each a key and whether it is
    /// extended, with nothing in line and a mask allowed.
    fn presses(m: &mut DecisionMachine, keys: &[(u16, bool)]) -> Vec<Decision> {
        keys.iter()
            .map(|&(vk, extended)| m.on_key(masking(HoldPermit::None, down(vk, extended), START)))
            .collect()
    }

    /// The decision of a press of `vk` held before a gesture's last key:
    /// the Verbatim key is swallowed, and a modifier reaches the
    /// application, Shift pausing speech and any other cancelling it.
    fn held_before(vk: u16) -> Decision {
        match vk {
            INSERT => decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true),
            LEFT_SHIFT => decided(
                Some(KeySpeechEffect::TogglePause),
                passes(PressReport::Translated),
                true,
            ),
            _ => decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::Translated),
                true,
            ),
        }
    }

    /// The decision of the press that raises `id` the first time, with
    /// `mask` behind it.
    fn masked(id: &str, mask: Option<(u32, u32)>) -> Decision {
        let gesture = Act::Gesture {
            gesture: raised(id, 0),
            mask,
        };
        decided(Some(KeySpeechEffect::Cancel), gesture, false)
    }

    /// Verbatim+Alt+Home with nothing in line: the gesture is swallowed
    /// with a mask behind it, the unknown key's press and release in line;
    /// Home's release is swallowed, and Alt's, which would pass, waits
    /// behind the mask. Once the mask and Alt's release come back passed
    /// on, Alt passes again and a second press counts as a double press,
    /// masked in its turn.
    #[test]
    fn a_gesture_with_alt_down_is_masked_and_alts_release_waits_behind_it() {
        let mut m = machine(DecisionConfig::default(), &["kb:verbatim+alt+home"]);
        let none = HoldPermit::None;
        let defer = HoldPermit::Defer;
        let mut t = START;
        for (repeat, first) in [(0, 1), (1, 4)] {
            assert_eq!(
                m.on_key(masking(none, down(INSERT, true), t)),
                held_before(INSERT)
            );
            assert_eq!(
                m.on_key(with(none, down(ALT, false), t)),
                decided(
                    Some(KeySpeechEffect::Cancel),
                    passes(PressReport::Translated),
                    true
                )
            );
            assert_eq!(
                m.on_key(masking(none, down(HOME, true), t)),
                Decision {
                    modifier: false,
                    speech: Some(KeySpeechEffect::Cancel),
                    act: Act::Gesture {
                        gesture: RaisedGesture {
                            gesture: GestureId::parse("kb:verbatim+alt+home").expect("valid id"),
                            repeat,
                        },
                        mask: Some((first, first + 1)),
                    },
                }
            );
            assert_eq!(
                m.on_key(masking(defer, up(HOME, true), t)),
                decided(None, Act::Swallowed, false)
            );
            assert_eq!(
                m.on_key(masking(defer, up(ALT, false), t)),
                decided(None, deferred(first + 2, PressReport::Nothing), false)
            );
            assert_eq!(
                m.on_key(masking(defer, up(INSERT, true), t)),
                decided(None, Act::Swallowed, false)
            );
            assert_eq!(
                m.deferred_transitions().collect::<Vec<_>>(),
                [(VK_MASK, true), (VK_MASK, false), (ALT, false)]
            );
            m.passed_on(first + 2);
            t += ms(100);
        }
    }

    /// Alt held before the Verbatim key, left or right (Alt Gr), a Windows
    /// key, and Control and Shift together each get a mask behind the
    /// gesture; Control or Shift
    /// alone does not, nor does a chord nothing is bound to.
    #[test]
    fn only_alt_a_windows_key_or_control_and_shift_together_are_masked() {
        // The keys pressed in turn, and the last press's decision.
        type Case = (&'static [(u16, bool)], Decision);
        let ids = [
            "kb:verbatim+alt+home",
            "kb:verbatim+leftwindows+x",
            "kb:verbatim+control+shift+x",
            "kb:verbatim+control+x",
            "kb:verbatim+shift+x",
        ];
        let alt_home = || masked("kb:alt+home+verbatim", Some((1, 2)));
        let cases: [Case; 7] = [
            (&[(ALT, false), (INSERT, true), (HOME, true)], alt_home()),
            (
                &[(RIGHT_ALT, true), (INSERT, true), (HOME, true)],
                alt_home(),
            ),
            (
                &[(LEFT_WINDOWS, true), (INSERT, true), (X, false)],
                masked("kb:leftwindows+verbatim+x", Some((1, 2))),
            ),
            (
                &[
                    (LEFT_CONTROL, false),
                    (LEFT_SHIFT, false),
                    (INSERT, true),
                    (X, false),
                ],
                masked("kb:control+shift+verbatim+x", Some((1, 2))),
            ),
            (
                &[(LEFT_CONTROL, false), (INSERT, true), (X, false)],
                masked("kb:control+verbatim+x", None),
            ),
            (
                &[(LEFT_SHIFT, false), (INSERT, true), (X, false)],
                masked("kb:shift+verbatim+x", None),
            ),
            (
                &[(ALT, false), (INSERT, true), (Z, false)],
                decided(
                    Some(KeySpeechEffect::Cancel),
                    passes(PressReport::TranslatedOrPassed),
                    false,
                ),
            ),
        ];
        for (keys, last) in cases {
            let mut m = machine(DecisionConfig::default(), &ids);
            let (before, _) = keys.split_at(keys.len() - 1);
            let mut expected: Vec<_> = before.iter().map(|&(vk, _)| held_before(vk)).collect();
            expected.push(last);
            assert_eq!(presses(&mut m, keys), expected, "{keys:?}");
        }
    }

    /// A modifier whose own press was swallowed, as a gesture's, never
    /// reached the application, and its release is swallowed too, so it
    /// cannot act alone: with Verbatim+Left Alt bound, Alt's press is that
    /// gesture, and Verbatim+Alt+Home after it gets no mask; likewise
    /// with Verbatim+Left Control bound, Shift pressed after it, and
    /// Verbatim+Control+Shift+X.
    #[test]
    fn a_modifier_whose_press_was_swallowed_is_not_masked() {
        let mut m = machine(
            DecisionConfig::default(),
            &["kb:verbatim+leftalt", "kb:verbatim+alt+home"],
        );
        let cancel = Some(KeySpeechEffect::Cancel);
        let unmasked = |id| Act::Gesture {
            gesture: raised(id, 0),
            mask: None,
        };
        let decisions: Vec<Decision> = [(INSERT, true), (ALT, false), (HOME, true)]
            .into_iter()
            .map(|(vk, extended)| m.on_key(masking(HoldPermit::None, down(vk, extended), START)))
            .collect();
        assert_eq!(
            decisions,
            [
                decided(cancel, Act::Swallowed, true),
                decided(cancel, unmasked("kb:verbatim+leftalt"), true),
                decided(cancel, unmasked("kb:verbatim+alt+home"), false),
            ]
        );
        let mut m = machine(
            DecisionConfig::default(),
            &["kb:verbatim+leftcontrol", "kb:verbatim+control+shift+x"],
        );
        let decisions: Vec<Decision> = [
            (INSERT, true),
            (LEFT_CONTROL, false),
            (LEFT_SHIFT, false),
            (X, false),
        ]
        .into_iter()
        .map(|(vk, extended)| m.on_key(masking(HoldPermit::None, down(vk, extended), START)))
        .collect();
        // Shift alone after a gesture still pauses speech, as it does
        // everywhere.
        let shift = Act::Reaches {
            place: None,
            observed: None,
            typing: PressReport::Translated,
            toggle: None,
        };
        assert_eq!(
            decisions,
            [
                decided(cancel, Act::Swallowed, true),
                decided(cancel, unmasked("kb:verbatim+leftcontrol"), true),
                decided(Some(KeySpeechEffect::TogglePause), shift, true),
                decided(cancel, unmasked("kb:verbatim+control+shift+x"), false),
            ]
        );
    }

    /// Verbatim+Alt+Home held with auto-repeat: the repeat is masked too,
    /// counted as a further press; while Core's view lets no key be held, or
    /// for Verbatim's own key, a gesture gets no mask.
    #[test]
    fn auto_repeat_is_masked_and_no_mask_without_the_view_or_for_own_keys() {
        let mut m = machine(DecisionConfig::default(), &["kb:verbatim+alt+home"]);
        assert_eq!(
            presses(&mut m, &[(ALT, false), (INSERT, true), (HOME, true)]),
            [
                held_before(ALT),
                held_before(INSERT),
                masked("kb:alt+home+verbatim", Some((1, 2)))
            ]
        );
        let repeat = m.on_key(masking(HoldPermit::Defer, down(HOME, true), START + ms(33)));
        assert_eq!(
            repeat,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:alt+home+verbatim", 1),
                    mask: Some((3, 4))
                },
                false
            )
        );
        let mut m = machine(DecisionConfig::default(), &["kb:verbatim+alt+home"]);
        let alt = passes(PressReport::Translated);
        for (event, act) in [
            (down(ALT, false), alt),
            (down(INSERT, true), Act::Swallowed),
        ] {
            let decision = m.on_key(masking(HoldPermit::None, event, START));
            assert_eq!(decision, decided(Some(KeySpeechEffect::Cancel), act, true));
        }
        let unmasked = m.on_key(key(down(HOME, true), START));
        assert_eq!(
            unmasked,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:alt+home+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert_eq!(
            m.on_key(key(up(HOME, true), START)),
            decided(None, Act::Swallowed, false)
        );
        let own = m.on_key(
            masking(HoldPermit::None, down(HOME, true), START + ms(600)).by(KeySource::Own),
        );
        assert_eq!(
            own,
            decided(
                None,
                Act::Gesture {
                    gesture: raised("kb:alt+home+verbatim", 0),
                    mask: None
                },
                false
            )
        );
        assert!(!m.has_outstanding());
    }
}
