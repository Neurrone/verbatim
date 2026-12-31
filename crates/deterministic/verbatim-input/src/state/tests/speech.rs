//! Which keys cancel speech, and which are reported as typing.

use super::{
    A, ALT, BARE, CAPS, CONTROL, INSERT, LEFT_SHIFT, LEFT_WINDOWS, RELEASED, START, V, caps_config,
    decided, down, key, machine, passes, raised, raises, up,
};
use crate::map::{GestureMap, KeyUse};
use crate::state::TestMachine;
use crate::state::decision::{Act, DecisionConfig, KeyInput, KeySpeechEffect, PressReport};

/// NVDA's `isModifier` (`keyboardHandler.py` 553 to 554): the Verbatim
/// modifier acting as one, in share mode too, and Shift, Control, Alt
/// and the Windows keys; not a letter, nor a release, nor the Verbatim
/// key handed to Windows by a double tap.
#[test]
fn a_press_says_whether_its_key_is_a_modifier() {
    let mut m = machine(caps_config(), &["kb:v+verbatim"]);
    let mut tapped = |vk, extended| {
        [down(vk, extended), up(vk, extended)].map(|event| m.on_key(key(event, START)).modifier)
    };
    for (vk, extended) in [
        (CAPS, false),
        (INSERT, true),
        (CONTROL, false),
        (ALT, false),
        (LEFT_SHIFT, false),
        (LEFT_WINDOWS, true),
    ] {
        assert_eq!(tapped(vk, extended), [true, false], "key {vk:#x}");
    }
    assert_eq!(tapped(A, false), [false, false]);
    assert_eq!(tapped(CAPS, false), [true, false]);
    assert_eq!(tapped(CAPS, false), [false, false], "the second tap");

    let mut shared = machine(caps_config(), &[]);
    shared.rules.config.share_modifier = true;
    assert!(shared.on_key(key(down(INSERT, true), START)).modifier);
}

#[test]
fn every_key_press_cancels_speech_bound_or_not() {
    let mut m = machine(caps_config(), &["kb:v+verbatim"]);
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
    // Shift pauses it, whatever else is down.
    assert_eq!(
        m.on_key(key(down(LEFT_SHIFT, false), t)).speech,
        Some(KeySpeechEffect::TogglePause)
    );
    // The volume keys and a key Windows does not know leave speech alone.
    assert_eq!(m.on_key(key(down(0xAE, true), t)).speech, None);
    assert_eq!(m.on_key(key(down(0xFF, false), t)).speech, None);
}

/// A letter and Space type, Shift with a letter too, and Shift alone no longer
/// pauses; a letter with Control and a command key still cancel.
#[test]
fn with_the_typed_character_interrupt_off_typing_and_shift_leave_speech_alone() {
    const SPACE: u16 = 0x20;
    let config = DecisionConfig {
        interrupt_for_characters: false,
        ..DecisionConfig::of_test()
    };
    let mut m = machine(config, &[]);
    let cancels = Some(KeySpeechEffect::Cancel);
    for (event, speech) in [
        (down(A, false), None),
        (up(A, false), None),
        (down(SPACE, false), None),
        (up(SPACE, false), None),
        (down(LEFT_SHIFT, false), None),
        (down(A, false), None),
        (up(A, false), None),
        (up(LEFT_SHIFT, false), None),
        (down(CONTROL, false), cancels),
        (down(A, false), cancels),
        (up(A, false), None),
        (up(CONTROL, false), None),
        (down(0x0D, false), cancels),
    ] {
        assert_eq!(m.on_key(key(event, START)).speech, speech, "{event:?}");
    }
}

#[test]
fn with_the_enter_interrupt_off_enter_leaves_speech_alone() {
    let config = DecisionConfig {
        interrupt_for_enter: false,
        ..DecisionConfig::of_test()
    };
    let mut m = machine(config, &[]);
    let mut speech = |vk| m.on_key(key(down(vk, false), START)).speech;
    assert_eq!(speech(0x0D), None);
    assert_eq!(speech(A), Some(KeySpeechEffect::Cancel));
}

#[test]
fn with_num_lock_on_numpad_plus_types_its_character() {
    let mut m = machine(DecisionConfig::of_test(), &["kb:numpadplus"]);
    let mut tapped = |num_lock| {
        [down(0x6B, false), up(0x6B, false)].map(|event| {
            let input = KeyInput {
                num_lock,
                ..key(event, START)
            };
            m.on_key(input).act
        })
    };
    assert_eq!(tapped(false), [raises("kb:numpadplus"), Act::Swallowed]);
    assert_eq!(tapped(true), [BARE, RELEASED]);
}

#[test]
fn an_observed_gesture_passes_and_is_reported() {
    let map = GestureMap::of(&[
        ("kb:v+verbatim", KeyUse::Swallowed),
        ("kb:leftarrow", KeyUse::Observed),
    ]);
    let mut m = TestMachine::new(DecisionConfig::of_test(), map);
    let t = START;
    let left = 0x25;
    let decision = m.on_key(key(down(left, true), t));
    assert_eq!(
        decision,
        decided(
            Some(KeySpeechEffect::Cancel),
            Act::Reaches {
                place: None,
                observed: Some(raised("kb:leftarrow")),
                typing: PressReport::Translated,
                toggle: None
            },
            false
        )
    );
    assert!(decision.emitted().is_none());
    let observed = decision.observed().expect("observed");
    assert_eq!(observed.gesture.as_str(), "kb:leftarrow");
    assert_eq!(
        m.on_key(key(up(left, true), t)),
        decided(None, passes(PressReport::Nothing), false)
    );
    // The numpad twin is a different key and is not observed.
    assert!(m.on_key(key(down(left, false), t)).observed().is_none());
}

#[test]
fn shift_alone_toggles_pause_once_per_press() {
    let mut m = machine(DecisionConfig::of_test(), &[]);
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
