//! Which keys cancel speech, and which are reported as typing.

use verbatim_model::GestureId;

use super::{
    A, ALT, CAPS, CONTROL, INSERT, LEFT_SHIFT, LEFT_WINDOWS, START, V, decided, down, key, machine,
    ms, passes, raised, up,
};
use crate::map::GestureMap;
use crate::state::DecisionMachine;
use crate::state::decision::{Act, DecisionConfig, KeyInput, KeySpeechEffect, PressReport};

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
