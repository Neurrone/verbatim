//! The Verbatim modifier, the chords it makes, and its double tap.

use std::convert::Infallible;

use verbatim_model::VerbatimKeys;

use super::{
    A, ALT, CAPS, CONTROL, INSERT, START, V, Z, decided, down, key, machine, ms, passes, raised, up,
};
use crate::state::DecisionMachine;
use crate::state::decision::{Act, DecisionConfig, KeySpeechEffect, PressReport};
use crate::{AltsDown, KeyEvent, ToggleKey};

/// The machine told of a desktop switch, with the left Alt physically down
/// or not.
fn switched(m: &mut DecisionMachine, switches: u32, left: bool) {
    let alts = || Ok::<_, Infallible>(AltsDown { left, right: false });
    m.desktop(switches, alts).unwrap();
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
    switched(&mut m, 1, false);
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
    switched(&mut m, 1, true);
    assert!(m.alt_down());
    assert_eq!(
        m.on_key(key(up(ALT, false), t)),
        decided(None, passes(PressReport::Nothing), false)
    );
    assert!(!m.alt_down());
    switched(&mut m, 2, false);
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

/// A modifier key whose press was handed to the operating system is down
/// but not acting as the modifier, so no key pressed while it stays down,
/// during the hand-over or after it, forms a chord with it.
#[test]
fn a_double_tapped_modifier_held_down_forms_no_chord() {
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
    // V during the hand-over, and again once V's release has ended it.
    for _ in 0..2 {
        assert_eq!(
            m.on_key(key(down(V, false), t2)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false
            )
        );
        assert_eq!(
            m.on_key(key(up(V, false), t2)),
            decided(None, passes(PressReport::Nothing), false)
        );
    }
    assert_eq!(
        m.on_key(key(up(CAPS, false), t2)),
        decided(None, passes(PressReport::Nothing), false)
    );
}

/// Presses and releases `kb:v+verbatim` once as a genuine (non-repeated)
/// press at time `t`, returning the repeat count it carried.
pub(super) fn press_v_verbatim(m: &mut DecisionMachine, t: u64) -> u8 {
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
