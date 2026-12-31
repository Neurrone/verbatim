//! Keys held for Core's view, and the keys deferred behind them.

use verbatim_model::GestureId;

use super::{
    CAPS, CONTROL, ESCAPE, HOLD, INSERT, RIGHT, START, V, X, decided, deferred, down, held,
    holding_machine, ms, passes, raised, raised_once, up, with,
};
use crate::ToggleKey;
use crate::map::{GestureMap, KeyUse};
use crate::state::decision::{
    Act, DecisionConfig, HoldPermit, KeySource, KeySpeechEffect, PressReport,
};
use crate::state::{TestMachine, may_edit};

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
                gesture: raised("kb:rightarrow"),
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
                gesture: raised("kb:rightarrow"),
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
                gesture: raised("kb:rightarrow"),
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

/// A key passed on ahead of one before it clears both, and the key after
/// them still waits. Each is asked by its next press with Core
/// unresponsive, when a key is deferred only behind one of its own.
#[test]
fn a_key_passed_on_from_the_middle_leaves_those_after_it() {
    let mut m = holding_machine();
    let keys = [down(RIGHT, true), down(X, false), down(V, false)];
    for event in keys {
        m.on_key(with(HOLD, event, START));
    }
    m.passed_on(2);
    let nothing = PressReport::Nothing;
    let acts = [passes(nothing), passes(nothing), deferred(4, nothing)];
    for (event, act) in keys.into_iter().zip(acts) {
        assert_eq!(
            m.on_key(with(HOLD, event, START).unresponsive()),
            decided(Some(KeySpeechEffect::Cancel), act, false),
            "{event:?}"
        );
    }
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
                gesture: raised("kb:rightarrow"),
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

/// A shared Verbatim key waits its turn behind a held key, so that the screen reader
/// behind Verbatim has the keys in the order pressed.
#[test]
fn a_shared_verbatim_key_waits_behind_a_held_key() {
    let mut m = holding_machine();
    m.rules.config.share_modifier = true;
    for (event, does) in [
        (down(RIGHT, true), held("kb:rightarrow", 1)),
        (down(INSERT, true), Act::Shared { place: Some(2) }),
        (up(INSERT, true), deferred(3, PressReport::Nothing)),
    ] {
        assert_eq!(m.on_key(with(HOLD, event, START)).act, does, "{event:?}");
    }
}

/// While Core's view lets keys be held and the focus has text, a caret
/// key in the held set is held back, press and release, and reported
/// observed; a key observed but not held (Escape) still passes; with
/// the focus without text, or no hold permitted, the caret key passes
/// and is reported observed.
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
                gesture: raised("kb:rightarrow"),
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
                observed: Some(raised("kb:escape")),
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
    for permit in [HoldPermit::Defer, HoldPermit::None] {
        let passed = m.on_key(with(permit, down(RIGHT, true), t));
        assert_eq!(
            passed,
            decided(
                Some(KeySpeechEffect::Cancel),
                Act::Reaches {
                    place: None,
                    observed: Some(raised("kb:rightarrow")),
                    typing: PressReport::Translated,
                    toggle: None
                },
                false
            ),
            "{permit:?}"
        );
        assert!(passed.observed().is_some());
        assert_eq!(
            m.on_key(with(permit, up(RIGHT, true), t)),
            decided(None, passes(PressReport::Nothing), false),
            "{permit:?}"
        );
    }
}

/// Enter, held only: while Core's view lets keys be held and the focus
/// has text, it is held and reported observed, as a caret key; with
/// keys not held, it passes, reported as the text it types and as no
/// gesture; behind a held key it is held in its own turn.
#[test]
fn a_gesture_held_only_is_observed_only_when_held() {
    const ENTER: u16 = 0x0D;
    let map = GestureMap::of(&[
        ("kb:rightarrow", KeyUse::Held),
        ("kb:enter", KeyUse::HeldOnly),
    ]);
    let mut m = TestMachine::new(DecisionConfig::of_test(), map);
    let t = START;
    let held = m.on_key(with(HOLD, down(ENTER, false), t));
    assert_eq!(
        held,
        decided(
            Some(KeySpeechEffect::Cancel),
            Act::Held {
                gesture: raised("kb:enter"),
                place: 1
            },
            false
        )
    );
    assert_eq!(
        held.observed().map(|observed| observed.gesture.clone()),
        Some(GestureId::parse("kb:enter").expect("valid id"))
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
                gesture: raised("kb:rightarrow"),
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
                gesture: raised("kb:enter"),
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

/// Verbatim+Right Arrow pressed twice; then Right Arrow held in text, the
/// Verbatim modifier pressed, and Right's auto-repeat completing the gesture:
/// that auto-repeat raises it, and so does each after it.
#[test]
fn a_held_keys_auto_repeat_completing_a_gesture_raises_it_each_time() {
    let mut m = holding_machine();
    let right = |m: &mut TestMachine, now| m.on_key(with(HOLD, down(RIGHT, true), now));
    let raised_right = || raised_once("kb:rightarrow+verbatim");
    let mut t = START;
    for _ in 0..2 {
        assert_eq!(
            m.on_key(with(HOLD, down(INSERT, true), t)),
            decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
        );
        assert_eq!(right(&mut m, t), raised_right());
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
                gesture: raised("kb:rightarrow"),
                place: 1
            },
            false
        )
    );
    assert_eq!(
        m.on_key(with(HOLD, down(INSERT, true), t + ms(33))),
        decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
    );
    assert_eq!(right(&mut m, t + ms(66)), raised_right());
    assert_eq!(right(&mut m, t + ms(99)), raised_right());
}

#[test]
fn a_place_past_every_unsent_keys_changes_nothing() {
    let mut m = holding_machine();
    assert_eq!(
        m.on_key(with(HOLD, down(RIGHT, true), START)),
        decided(
            Some(KeySpeechEffect::Cancel),
            Act::Held {
                gesture: raised("kb:rightarrow"),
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
                gesture: raised("kb:rightarrow"),
                place: 3
            },
            false
        )
    );
    let expected = m.clone();
    m.passed_on(9);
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
                gesture: raised("kb:rightarrow"),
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
