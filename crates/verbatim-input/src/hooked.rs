//! What the keyboard hook tells Core of a key, once it has decided the key
//! and carried out its effect on speech: the rewrite's report, which Core
//! resolves against its own records as it takes it.

use verbatim_model::KeySeq;

use crate::KeyEvent;
use crate::state::{Act, Decision, KeySource, Verdict};

/// What the hook tells Core, in the order it decided keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromHook {
    /// A key transition Core takes something from.
    Key(HookedKey),
    /// An end-to-end harness's numbered key stroke has been decided
    /// (`crate::harness`): everything it caused was told before this.
    Handled(u64),
    /// Windows refused the wake of the item told before this, which only
    /// a system out of memory does; the item came with a later wake. Core's
    /// thread logs it as a defect, since the hook's thread may not log.
    WakeRefused {
        /// Windows' error code, when it gave one.
        os_error: Option<i32>,
    },
    /// Raw input reported `transitions` key transitions the hook's
    /// procedure was not called for: the hook appears removed
    /// (`docs/design/containment.md`, section 4). Core's thread logs it at
    /// warning; nothing is reinstalled.
    HookAppearsRemoved {
        /// The count at its crossing.
        transitions: u32,
        /// The window in front, and its process, which say whether a
        /// window of higher integrity took keys the hook never sees.
        front: Option<FrontWindow>,
    },
    /// A `WM_INPUT` of the hook thread's could not be read, and is not
    /// counted: told once, logged at warning by Core's thread.
    RawInputUnread {
        /// The failure's `HRESULT`.
        os_error: i32,
    },
}

/// The window in front, as the hook read it, and its process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct FrontWindow {
    /// Its handle.
    pub window: isize,
    /// Its process, `None` once the window has gone.
    pub process: Option<u32>,
}

/// What the hook told Core, as Core's `take` line writes it: a key by its
/// number alone, since the key's own `key` line holds its event and
/// decision. That line comes first: the hook pushes a key's record before
/// it posts anything of the key, and Core's shell writes the records it
/// finds after taking the hook's ring and before writing the ring's
/// `take` lines.
impl serde::Serialize for FromHook {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "snake_case")]
        enum Told {
            Key(u64),
            Handled(u64),
            WakeRefused {
                os_error: Option<i32>,
            },
            HookAppearsRemoved {
                transitions: u32,
                front: Option<FrontWindow>,
            },
            RawInputUnread {
                os_error: i32,
            },
        }
        match self {
            Self::Key(hooked) => Told::Key(hooked.key.get()),
            Self::Handled(number) => Told::Handled(*number),
            Self::WakeRefused { os_error } => Told::WakeRefused {
                os_error: *os_error,
            },
            Self::HookAppearsRemoved { transitions, front } => Told::HookAppearsRemoved {
                transitions: *transitions,
                front: *front,
            },
            Self::RawInputUnread { os_error } => Told::RawInputUnread {
                os_error: *os_error,
            },
        }
        .serialize(serializer)
    }
}

/// A key transition the hook decided, with its number and its time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookedKey {
    key: KeySeq,
    at_us: u64,
    event: KeyEvent,
    decision: Decision,
}

impl HookedKey {
    /// The transition `event`, numbered `key` (a press's own number, a
    /// release its press's), sent by `source` and decided at `at_us` on
    /// the run's clock as `decision` says, when Core takes something from
    /// it: a press that does something to speech or is not swallowed
    /// alone, a transition deferred behind a held key, or a gesture with a
    /// mask. Any other, an ordinary release, is told nothing, so that it
    /// wakes no thread; nor is a key Verbatim sent itself, the Control tap
    /// that lets it take the foreground, as NVDA ignores the keys it
    /// injects (`keyboardHandler.py` 120 to 127, `ignoreInjection`, and
    /// 226 to 227, where `internal_keyDownEvent` passes such a key on
    /// before reading it).
    #[must_use]
    pub fn for_core(
        key: KeySeq,
        at_us: u64,
        event: KeyEvent,
        source: KeySource,
        decision: Decision,
    ) -> Option<Self> {
        if source == KeySource::Own {
            return None;
        }
        let hooked = Self {
            key,
            at_us,
            event,
            decision,
        };
        let deferred = matches!(hooked.decision.verdict(), Verdict::Defer(_));
        let masked = matches!(hooked.decision.act, Act::Gesture { mask: Some(_), .. });
        (hooked.reaches_core() || deferred || masked).then_some(hooked)
    }

    /// Whether its press reaches Core as a press: every press that does
    /// something to speech, so that say-all stops at its cut, and every
    /// other but one swallowed with no gesture, the Verbatim modifier's own.
    #[must_use]
    pub fn reaches_core(&self) -> bool {
        let named = self.decision.emitted().or(self.decision.observed());
        let swallowed = self.decision.verdict() == Verdict::Swallow && named.is_none();
        self.event.pressed && (!swallowed || self.decision.speech.is_some())
    }

    /// Its number.
    #[must_use]
    pub const fn key(&self) -> KeySeq {
        self.key
    }

    /// When the hook decided it, in microseconds on the run's clock.
    #[must_use]
    pub const fn at_us(&self) -> u64 {
        self.at_us
    }

    /// The transition.
    #[must_use]
    pub const fn event(&self) -> KeyEvent {
        self.event
    }

    /// What the hook decided.
    #[must_use]
    pub const fn decision(&self) -> &Decision {
        &self.decision
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::GestureId;

    use super::*;
    use crate::state::{DecisionConfig, DecisionMachine, KeyInput};
    use crate::{KeySpeechEffect, KeyboardLayout, Tables};

    /// Left Control, which Verbatim taps itself to take the foreground.
    const VK_LCONTROL: u16 = 0xA2;

    /// What Core is told of a Left Control press and its release, sent by
    /// `source`, as the hook decides them with no hook view.
    fn control_tap(source: KeySource) -> Vec<Option<HookedKey>> {
        let menu = GestureId::parse("kb:verbatim+v").expect("a gesture");
        let tables = Tables::for_layout(KeyboardLayout::Desktop, menu);
        let mut machine = DecisionMachine::new(DecisionConfig::default(), tables.gesture_map());
        [true, false]
            .into_iter()
            .map(|pressed| {
                let tapped = KeyEvent::new(VK_LCONTROL, false, pressed).scanned(0x1D);
                let event = if source == KeySource::Own {
                    tapped.injected()
                } else {
                    tapped
                };
                let decision = machine.on_key(KeyInput::user(event, 1_000).by(source));
                HookedKey::for_core(KeySeq::new(1), 1_000, event, source, decision)
            })
            .collect()
    }

    /// A Control tap Verbatim sends itself tells Core nothing, as NVDA
    /// ignores the keys it injects, while the user's own reaches Core as
    /// a press that cuts speech.
    #[test]
    fn a_key_verbatim_sends_itself_never_reaches_core() {
        assert_eq!(control_tap(KeySource::Own), [None, None]);
        let user = control_tap(KeySource::User);
        let [Some(press), None] = user.as_slice() else {
            panic!("the user's press alone reaches Core: {user:?}");
        };
        assert!(press.reaches_core());
        assert_eq!(press.decision().speech, Some(KeySpeechEffect::Cancel));
    }
}
