//! A press's repeat count, by the multi-press window and the auto-repeat.

use super::modifiers::press_v_verbatim;
use super::{
    A, CAPS, CONTROL, START, V, decided, down, key, machine, ms, passes, raised, raised_once, up,
};
use crate::state::decision::{Act, DecisionConfig, KeySpeechEffect, PressReport};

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
