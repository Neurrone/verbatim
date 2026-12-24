//! What the keyboard hook tells Core of a key, once it has decided the key
//! and carried out its effect on speech: the rewrite's report, which Core
//! resolves against its own records as it takes it.

use verbatim_model::KeySeq;

use crate::KeyEvent;
use crate::state::{Act, Decision, KeySource, Verdict};

/// What the hook tells Core, in the order it decided keys.
///
/// Core's `take` line writes it whole, a key with its event and its whole
/// decision, which Core's thread holds, so that a replay from a checkpoint
/// gives Core each key from its `take` with no hook state
/// (`docs/design/trace.md`, "The hook has no part"). The key's own `key`
/// line comes first: the hook pushes a key's record before it posts
/// anything of the key, and Core's shell writes the records it finds as
/// it takes the post, before it writes the post's `take` line.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromHook {
    /// A key transition Core takes something from.
    Key(HookedKey),
    /// An end-to-end harness's numbered key stroke has been decided
    /// (`crate::harness`): everything it caused was told before this.
    Handled(u64),
    /// Windows refused the post of the item told before this, which only a
    /// system out of memory does, and it went with a later key: told once for
    /// each run of refusals. Core's thread logs it as a defect, since the
    /// hook's thread may not log.
    WakeRefused {
        /// Windows' error code, when it gave one.
        os_error: Option<i32>,
    },
}

/// A key transition the hook decided, with its number and its time,
/// written whole in Core's `take` of it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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

    /// Every report reads back from Core's `take` line as it was told, a
    /// key whole: its event and its whole decision, a gesture with its
    /// mask's places and a key held with its caret key among them, so a
    /// replay from a checkpoint gives Core the key the hook gave.
    #[test]
    fn every_report_reads_back_whole() {
        use verbatim_model::{CaretKey, CaretMotion};

        use crate::{PressReport, RaisedGesture, ToggleKey};

        let gesture = RaisedGesture {
            gesture: GestureId::parse("kb:verbatim+t").expect("a gesture"),
            repeat: 1,
        };
        let decided = |act: Act, speech: Option<KeySpeechEffect>| HookedKey {
            key: KeySeq::new(7),
            at_us: 1_234,
            event: KeyEvent::new(0x54, false, true).scanned(0x14),
            decision: Decision {
                speech,
                act,
                modifier: false,
            },
        };
        let tapped: [Option<HookedKey>; 2] = control_tap(KeySource::User).try_into().expect("two");
        let [Some(press), None] = tapped else {
            panic!("the user's press alone reaches Core");
        };
        let told = [
            FromHook::Key(press),
            FromHook::Key(decided(
                Act::Gesture {
                    gesture: gesture.clone(),
                    mask: Some((2, 3)),
                },
                Some(KeySpeechEffect::Cancel),
            )),
            FromHook::Key(decided(
                Act::Held {
                    gesture,
                    key: CaretKey {
                        motion: CaretMotion::PreviousCharacter,
                        select: true,
                    },
                    place: 4,
                },
                Some(KeySpeechEffect::TogglePause),
            )),
            FromHook::Key(decided(
                Act::Reaches {
                    place: Some(5),
                    observed: None,
                    typing: PressReport::TranslatedOrPassed,
                    toggle: Some(ToggleKey::CapsLock),
                },
                None,
            )),
            FromHook::Key(decided(Act::Shared { place: None }, None)),
            FromHook::Key(decided(Act::Swallowed, None)),
            FromHook::Handled(3),
            FromHook::WakeRefused { os_error: Some(8) },
            FromHook::WakeRefused { os_error: None },
        ];
        for report in told {
            let line = serde_json::to_string(&report).expect("a report serializes");
            let read: FromHook = serde_json::from_str(&line).expect("a report reads back");
            assert_eq!(read, report, "{line}");
        }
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
