//! The Verbatim modifier, the chords it makes, and its double tap.

use std::convert::Infallible;

use verbatim_model::ModifierKeys;

use super::{
    ALT, BARE, CAPS, CONTROL, INSERT, RELEASED, RIGHT_ALT, RIGHT_CONTROL, RIGHT_SHIFT,
    RIGHT_WINDOWS, START, V, Z, act, caps_config, decided, down, each_does, key, machine, ms,
    passes, raised, raises, toggles, up,
};
use crate::state::TestMachine;
use crate::state::decision::{Act, DecisionConfig, HoldPermit, KeySpeechEffect, PressReport};
use crate::{AltsDown, KeyEvent, ToggleKey};

/// The machine told of a desktop switch, with `alts` physically down.
fn switched(m: &mut TestMachine, switches: u32, alts: AltsDown) {
    m.desktop(switches, || Ok::<_, Infallible>(alts)).unwrap();
}

/// An Alt the keyboard has physically down at a switch stays down, as NVDA reads
/// Alt from the keyboard's state, until its release, which reaches the application;
/// one that is up is let go, though its release comes late.
#[test]
fn a_switch_keeps_the_alt_physically_down() {
    for alt in [(ALT, false), (RIGHT_ALT, true)] {
        let mut m = machine(DecisionConfig::of_test(), &["kb:alt+z"]);
        let z = |m: &mut TestMachine| {
            let pressed = act(m, down(Z, false), START);
            act(m, up(Z, false), START);
            pressed
        };
        let alts = AltsDown {
            left: alt.0 == ALT,
            right: alt.0 == RIGHT_ALT,
        };
        switched(&mut m, 1, alts);
        assert_eq!(z(&mut m), raises("kb:alt+z"), "{alt:?}");
        assert_eq!(act(&mut m, up(alt.0, alt.1), START), RELEASED);
        assert_eq!(z(&mut m), BARE, "{alt:?} let go");

        act(&mut m, down(alt.0, alt.1), START);
        let neither = AltsDown {
            left: false,
            right: false,
        };
        switched(&mut m, 2, neither);
        assert_eq!(z(&mut m), BARE, "{alt:?} up at the switch");
        assert_eq!(act(&mut m, up(alt.0, alt.1), START), RELEASED);
    }
}

/// An injected key is decided as a physical one.
#[test]
fn caps_then_v_emits_and_swallows_all_four_transitions() {
    for injected in [false, true] {
        let mut m = machine(caps_config(), &["kb:v+verbatim"]);
        let mut decide = |event| m.on_key(key(KeyEvent { injected, ..event }, START));

        let caps_down = decide(down(CAPS, false));
        assert_eq!(
            caps_down,
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true),
            "injected: {injected}"
        );
        assert!(caps_down.emitted().is_none());

        let v_down = decide(down(V, false));
        assert_eq!(
            v_down,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Gesture {
                    gesture: raised("kb:v+verbatim"),
                    mask: None
                },
                false
            ),
            "injected: {injected}"
        );
        let emitted = v_down.emitted().expect("gesture emitted");
        assert_eq!(emitted.gesture.as_str(), "kb:v+verbatim");

        for event in [up(V, false), up(CAPS, false)] {
            assert_eq!(
                decide(event),
                decided(None, Act::Swallowed, false),
                "injected: {injected}, {event:?}"
            );
        }
    }
}

/// The second of two quick taps goes to Windows, which toggles Caps Lock, and arms no
/// other, so the third is the Verbatim key again. In share mode the second goes to the
/// screen reader behind, which decides it, and is told as no toggle.
#[test]
fn double_tap_within_timeout_toggles_caps_lock_through() {
    let taps = |share_modifier| {
        let config = DecisionConfig {
            share_modifier,
            ..caps_config()
        };
        let mut m = machine(config, &[]);
        [0, 100, 200].map(|after| {
            let now = START + ms(after);
            [down(CAPS, false), up(CAPS, false)].map(|event| act(&mut m, event, now))
        })
    };
    let verbatim = [Act::Swallowed, Act::Swallowed];
    let handed_over = [toggles(ToggleKey::CapsLock), RELEASED];
    assert_eq!(taps(false), [verbatim.clone(), handed_over, verbatim]);
    let shared = [Act::Shared { place: None }, RELEASED];
    assert_eq!(taps(true), [shared.clone(), shared.clone(), shared]);
}

#[test]
fn tap_then_wait_past_timeout_acts_as_modifier_again() {
    let mut m = machine(caps_config(), &["kb:v+verbatim"]);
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
                gesture: raised("kb:v+verbatim"),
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
    let mut m = machine(caps_config(), &[]);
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
    let mut m = machine(DecisionConfig::of_test(), &["kb:v+verbatim"]);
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
                gesture: raised("kb:v+verbatim"),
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

/// Each configured Insert acts as the Verbatim key and is swallowed. One that is not
/// configured, though the other is, passes, and V with it is V alone.
#[test]
fn an_insert_acts_as_the_verbatim_key_only_where_configured() {
    let only = |insert, numpad| DecisionConfig {
        keys: ModifierKeys::new(false, insert, numpad).unwrap(),
        ..DecisionConfig::of_test()
    };
    for (config, extended, verbatim) in [
        (DecisionConfig::of_test(), true, true),
        (DecisionConfig::of_test(), false, true),
        (only(true, false), true, true),
        (only(true, false), false, false),
        (only(false, true), true, false),
        (only(false, true), false, true),
    ] {
        let mut m = machine(config, &["kb:v+verbatim"]);
        let pressed =
            [down(INSERT, extended), down(V, false)].map(|event| act(&mut m, event, START));
        let does = if verbatim {
            [Act::Swallowed, raises("kb:v+verbatim")]
        } else {
            [BARE, BARE]
        };
        assert_eq!(pressed, does, "{:?}, extended {extended}", config.keys);
    }
}

#[test]
fn insert_disabled_when_only_numpad_configured() {
    let config = DecisionConfig {
        keys: ModifierKeys::new(false, false, true).unwrap(),
        ..DecisionConfig::of_test()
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

/// As in NVDA, the Verbatim key stays swallowed while a key it makes no bound gesture
/// with reaches the application alone; the bound chord works after it.
#[test]
fn verbatim_plus_unbound_key_passes_through_bare() {
    let mut m = machine(caps_config(), &["kb:v+verbatim"]);
    let steps = [
        (down(CAPS, false), Act::Swallowed),
        (down(Z, false), BARE),
        (up(Z, false), RELEASED),
        (down(V, false), raises("kb:v+verbatim")),
        (up(V, false), Act::Swallowed),
        (up(CAPS, false), Act::Swallowed),
    ];
    each_does(&mut m, HoldPermit::None, steps);
}

/// A modifier reaches the application, and has one name in a chord whichever its side,
/// or with none, as a program may send it.
#[test]
fn a_modifier_has_one_name_in_a_chord_whichever_its_side() {
    for (vk, extended, id) in [
        (CONTROL, false, "kb:control+v+verbatim"),
        (RIGHT_CONTROL, true, "kb:control+v+verbatim"),
        (RIGHT_SHIFT, true, "kb:shift+v+verbatim"),
        (RIGHT_WINDOWS, true, "kb:leftwindows+v+verbatim"),
    ] {
        let mut m = machine(caps_config(), &[id]);
        let modifier = act(&mut m, down(vk, extended), START);
        assert_eq!(modifier, passes(PressReport::Translated), "{vk:#x}");
        assert_eq!(act(&mut m, down(CAPS, false), START), Act::Swallowed);
        assert_eq!(act(&mut m, down(V, false), START), raises(id), "{vk:#x}");
    }
}

#[test]
fn generalized_modifier_uses_generic_name() {
    // A right-control variant must generalize to `control`.
    let mut m = machine(caps_config(), &["kb:control+v+verbatim"]);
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

/// 0x07 is undefined, and has no name.
#[test]
fn unknown_vk_passes_through_even_with_modifier_held() {
    let mut m = machine(caps_config(), &[]);
    let steps = [
        (down(CAPS, false), Act::Swallowed),
        (down(0x07, false), BARE),
    ];
    each_does(&mut m, HoldPermit::None, steps);
}

#[test]
fn modifier_only_gesture_can_be_bound() {
    let mut m = machine(caps_config(), &["kb:verbatim"]);
    assert_eq!(act(&mut m, down(CAPS, false), START), raises("kb:verbatim"));
}

/// In share mode the Verbatim key goes down the hook chain, for a screen reader hooked
/// behind Verbatim, and so does a key it makes no bound chord with; a bound chord is
/// raised and swallowed all the same.
#[test]
fn share_mode_passes_modifier_transitions_but_chords_still_fire() {
    let config = DecisionConfig {
        share_modifier: true,
        ..caps_config()
    };
    let mut m = machine(config, &["kb:v+verbatim"]);
    let steps = [
        (down(CAPS, false), Act::Shared { place: None }),
        (down(Z, false), BARE),
        (up(Z, false), RELEASED),
        (down(V, false), raises("kb:v+verbatim")),
        (up(V, false), Act::Swallowed),
        (up(CAPS, false), RELEASED),
    ];
    each_does(&mut m, HoldPermit::None, steps);
}

/// The Verbatim key held repeats its press, and is still the one in the chord.
#[test]
fn auto_repeat_of_modifier_does_not_break_chords() {
    let mut m = machine(caps_config(), &["kb:v+verbatim"]);
    let steps = [
        (down(CAPS, false), Act::Swallowed),
        (down(CAPS, false), Act::Swallowed),
        (down(V, false), raises("kb:v+verbatim")),
    ];
    each_does(&mut m, HoldPermit::None, steps);
}

/// A modifier key whose press was handed to the operating system is down
/// but not acting as the modifier, so no key pressed while it stays down,
/// during the hand-over or after it, forms a chord with it.
#[test]
fn a_double_tapped_modifier_held_down_forms_no_chord() {
    let mut m = machine(caps_config(), &["kb:v+verbatim"]);
    let steps = [
        (down(CAPS, false), Act::Swallowed),
        (up(CAPS, false), Act::Swallowed),
        (down(CAPS, false), toggles(ToggleKey::CapsLock)),
        (down(V, false), BARE),
        // V's release ends the hand-over, Caps Lock still down.
        (up(V, false), RELEASED),
        (down(V, false), BARE),
        (up(V, false), RELEASED),
        (up(CAPS, false), RELEASED),
    ];
    each_does(&mut m, HoldPermit::None, steps);
}
