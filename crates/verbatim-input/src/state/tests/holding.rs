//! Keys held for Core's view, and the keys deferred behind them.

use verbatim_model::{CaretKey, CaretMotion, GestureId};

use super::{
    CAPS, CONTROL, ESCAPE, HOLD, INSERT, RIGHT, RIGHT_KEY, START, X, decided, deferred, down,
    holding_machine, ms, passes, raised, raised_once, up, with,
};
use crate::ToggleKey;
use crate::map::GestureMap;
use crate::state::decision::{
    Act, DecisionConfig, HoldPermit, KeySource, KeySpeechEffect, PressReport,
};
use crate::state::{DecisionMachine, may_edit};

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
fn a_gestures_key_whose_auto_repeat_passes_after_the_modifier_is_let_go_has_its_release_passed() {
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
fn passed_on_changes_only_the_unsent_keys() {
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
    expected.unsent.drain(..2);
    assert_eq!(m, expected);
}

/// Verbatim's own keys pass, neither held nor deferred though a key
/// waits to be sent and the focus has text, and report no speech effect,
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
