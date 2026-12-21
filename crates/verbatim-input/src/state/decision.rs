//! What the machine is told of a key, and what it decides: its configuration,
//! the gestures it raises, and the verdict and acts of a decision.

use std::time::Duration;

use verbatim_model::{
    CaretKey, CoreResponsiveness, FocusTextKind, GestureId, HookForeground, VerbatimKeys,
    WindowHandle,
};

use super::VK_RETURN;
use crate::{KeyEvent, ToggleKey};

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

/// A gesture the state machine decided to raise.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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
    /// press, as NVDA counts it (`scriptHandler.py` 286 to 290). Any key other than a modifier that completes no bound
    /// gesture ends the streak, as in NVDA.
    pub repeat: u8,
}

/// What a key press does to speech, as NVDA decides it (`keyboardHandler.py` 719 to 738).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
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
/// that would reach the application. One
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
    /// waits among the machine's unsent keys (`outstanding`); otherwise none,
    /// and the permit is [`HoldPermit::None`] with no read.
    #[must_use]
    pub fn gate(view: Option<HookForeground>, outstanding: bool) -> Option<HookForeground> {
        view.filter(|view| view.holds_keys && (view.focus_text.has_text() || outstanding))
    }

    /// What `view`, past [`Self::gate`], lets the machine do with a key of
    /// virtual-key code `vk` while the window `front` is in front: nothing
    /// unless it is the window the view names, since until Core catches
    /// up with a change no key is held or deferred; then
    /// [`Self::in_front`]'s rule.
    ///
    /// # Errors
    ///
    /// The error of `composes`.
    pub fn for_window<E>(
        view: HookForeground,
        front: WindowHandle,
        vk: u16,
        composes: impl FnOnce() -> Result<bool, E>,
    ) -> Result<Self, E> {
        if front == view.window {
            Self::in_front(view.focus_text, vk, composes)
        } else {
            Ok(Self::None)
        }
    }

    /// What a focus whose text is `text` lets the machine do with the key
    /// of virtual-key code `vk`, while the window Core's view names is in
    /// front and lets keys be held there: a caret key is held in a text
    /// field or a terminal, and Enter only in a text field, and there not
    /// while an input method or a keyboard text service composes in that
    /// window (`composes`, asked only then), where it may only be deferred. A
    /// focus with no text holds nothing.
    ///
    /// # Errors
    ///
    /// The error of `composes`.
    pub fn in_front<E>(
        text: FocusTextKind,
        vk: u16,
        composes: impl FnOnce() -> Result<bool, E>,
    ) -> Result<Self, E> {
        let holds = match text {
            FocusTextKind::Field => vk != VK_RETURN || !composes()?,
            FocusTextKind::Terminal => vk != VK_RETURN,
            FocusTextKind::None => false,
        };
        Ok(if holds {
            Self::HoldAndDefer
        } else {
            Self::Defer
        })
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
    /// Whether Core's thread keeps up, read by the hook for this key from
    /// Core's busy stamp: while it does not, keys pass around Core
    /// ([`DecisionMachine`](super::DecisionMachine)'s rules).
    pub core: CoreResponsiveness,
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
            core: CoreResponsiveness::Responsive,
        }
    }

    /// The same, while Core's thread has run past the Core activity limit.
    #[must_use]
    pub const fn unresponsive(self) -> Self {
        Self {
            core: CoreResponsiveness::Unresponsive,
            ..self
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
/// good or to be sent again from its place among the unsent keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Pass it to the application now.
    Pass,
    /// Swallow it for good.
    Swallow,
    /// A caret key's press, held back for its caret to be read, with its
    /// place among the unsent keys: Core has it sent again, press and release,
    /// once read.
    Hold(u32),
    /// A transition that would have passed, deferred behind a held key,
    /// with its place among the unsent keys: Core has it sent again in its
    /// turn.
    Defer(u32),
}

/// What a press that reaches the application, now or once deferred,
/// reports of what it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Swallowed for good, raising nothing: the Verbatim modifier's own
    /// transition, or a release whose key's press did not reach the
    /// application.
    Swallowed,
    /// Swallowed, raising a bound gesture.
    Gesture {
        /// The gesture.
        gesture: RaisedGesture,
        /// The places among the unsent keys of the mask's press and release,
        /// two deferred transitions of [`VK_MASK`](super::VK_MASK) the
        /// application is sent after a bound gesture swallowed while Alt, a
        /// Windows key, or Control and Shift together are down in it, so that
        /// the modifier does not act alone when released: Alt opening the menu
        /// bar, the Windows key Start, or Control+Shift switching the keyboard
        /// layout, as NVDA sends its unknown key
        /// (`nvda/source/keyboardHandler.py` 446 to 468,
        /// `canModifiersPerformAction`, and 755 to 769, `executeScript`).
        /// Only the user's gestures get one, while [`KeyInput::may_mask`] is
        /// set, and only modifiers whose press reached the application count,
        /// since a swallowed press has its release swallowed.
        mask: Option<(u32, u32)>,
    },
    /// A caret key's press held back for its caret to be read: Core has it
    /// sent again, press and release, once read.
    Held {
        /// The observed gesture it completed, its `repeat` 0.
        gesture: RaisedGesture,
        /// The caret key the gesture map gives it.
        key: CaretKey,
        /// Its place among the unsent keys.
        place: u32,
    },
    /// The transition reaches the application, now or once deferred.
    Reaches {
        /// Its place among the unsent keys when deferred behind a held key;
        /// `None` when it passes now.
        place: Option<u32>,
        /// An observed gesture this key-down completed
        /// ([`GestureMap::observes`](crate::map::GestureMap::observes)), reported so the reducer can speak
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
        /// Its place among the unsent keys when deferred; `None` when it
        /// passes now.
        place: Option<u32>,
    },
}

/// An [`Act`]'s name, as a key's `key` line gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActName {
    /// [`Act::Swallowed`]'s.
    Swallowed,
    /// [`Act::Gesture`]'s.
    Gesture,
    /// [`Act::Held`]'s.
    Held,
    /// [`Act::Reaches`]'s.
    Reaches,
    /// [`Act::Shared`]'s.
    Shared,
}

impl Act {
    /// Its name.
    #[must_use]
    pub const fn name(&self) -> ActName {
        match self {
            Self::Swallowed => ActName::Swallowed,
            Self::Gesture { .. } => ActName::Gesture,
            Self::Held { .. } => ActName::Held,
            Self::Reaches { .. } => ActName::Reaches,
            Self::Shared { .. } => ActName::Shared,
        }
    }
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
