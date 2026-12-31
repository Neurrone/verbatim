//! Keys held for Core's view, and the keys deferred behind them.

use super::{
    BARE, CAPS, CONTROL, ESCAPE, HOLD, INSERT, RELEASED, RIGHT, START, V, X, decided, deferred,
    down, each_does, held, holding_machine, passes, raised, raises, toggles, up, with,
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
    let typed = PressReport::TranslatedOrPassed;
    let mut m = holding_machine();
    let steps = [
        (down(RIGHT, true), held("kb:rightarrow", 1)),
        (up(RIGHT, true), Act::Swallowed),
        (down(X, false), deferred(2, typed)),
        (down(RIGHT, true), held("kb:rightarrow", 3)),
        (up(X, false), deferred(4, PressReport::Nothing)),
    ];
    each_does(&mut m, HOLD, steps);
    // The first Right Arrow and the letter come back passed on: the
    // keys behind them still wait. A deferred key cuts speech as any.
    m.passed_on(1);
    m.passed_on(2);
    let letter = m.on_key(with(HOLD, down(X, false), START));
    let cut = Some(KeySpeechEffect::Cancel);
    assert_eq!(letter, decided(cut, deferred(5, typed), false));
    // A place no unsent key has changes nothing.
    let waiting = m.clone();
    m.passed_on(9);
    assert_eq!(m, waiting);
    // The last key held back comes back, clearing the second Right
    // Arrow and the letter's release though they never came: a key
    // pressed now passes.
    m.passed_on(5);
    assert!(!m.has_outstanding());
    let steps = [
        (down(X, false), BARE),
        (up(X, false), RELEASED),
        (down(RIGHT, true), held("kb:rightarrow", 6)),
    ];
    each_does(&mut m, HOLD, steps);
    // The modifiers and releases sent around a held key carry no
    // place, and clear nothing.
    m.passed_on(0);
    each_does(&mut m, HOLD, [(down(X, false), deferred(7, typed))]);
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
    const NUM_LOCK: u16 = 0x90;
    const SCROLL_LOCK: u16 = 0x91;
    let mut m = holding_machine();
    let steps = [
        (down(RIGHT, true), held("kb:rightarrow", 1)),
        (down(CAPS, false), Act::Swallowed),
        (up(CAPS, false), Act::Swallowed),
        (down(CAPS, false), toggles(ToggleKey::CapsLock)),
        (up(CAPS, false), RELEASED),
        (down(NUM_LOCK, true), toggles(ToggleKey::NumLock)),
        (up(NUM_LOCK, true), RELEASED),
        (down(SCROLL_LOCK, false), toggles(ToggleKey::ScrollLock)),
        (up(SCROLL_LOCK, false), RELEASED),
        (down(X, false), deferred(2, PressReport::TranslatedOrPassed)),
    ];
    each_does(&mut m, HOLD, steps);
}

/// A shared Verbatim key waits its turn behind a held key, so that the screen reader
/// behind Verbatim has the keys in the order pressed.
#[test]
fn a_shared_verbatim_key_waits_behind_a_held_key() {
    let mut m = holding_machine();
    m.rules.config.share_modifier = true;
    let steps = [
        (down(RIGHT, true), held("kb:rightarrow", 1)),
        (down(INSERT, true), Act::Shared { place: Some(2) }),
        (up(INSERT, true), deferred(3, PressReport::Nothing)),
    ];
    each_does(&mut m, HOLD, steps);
}

/// While Core's view lets keys be held and the focus has text, a caret
/// key in the held set is held back, press and release, cuts speech, and is
/// reported observed; a key observed but not held (Escape) still passes; with
/// the focus without text, or no hold permitted, the caret key passes
/// and is reported observed.
#[test]
fn a_caret_key_is_held_while_holding_is_on() {
    let observes = |id| Act::Reaches {
        place: None,
        observed: Some(raised(id)),
        typing: PressReport::Translated,
        toggle: None,
    };
    let mut m = holding_machine();
    let pressed = m.on_key(with(HOLD, down(RIGHT, true), START));
    let cut = Some(KeySpeechEffect::Cancel);
    assert_eq!(pressed, decided(cut, held("kb:rightarrow", 1), false));
    assert_eq!(pressed.observed(), Some(&raised("kb:rightarrow")));
    each_does(&mut m, HOLD, [(up(RIGHT, true), Act::Swallowed)]);
    m.passed_on(1);
    let escape = m.on_key(with(HOLD, down(ESCAPE, false), START));
    assert_eq!(escape.act, observes("kb:escape"));
    assert_eq!(escape.observed(), Some(&raised("kb:escape")));
    each_does(&mut m, HOLD, [(up(ESCAPE, false), RELEASED)]);
    for permit in [HoldPermit::Defer, HoldPermit::None] {
        let steps = [
            (down(RIGHT, true), observes("kb:rightarrow")),
            (up(RIGHT, true), RELEASED),
        ];
        each_does(&mut m, permit, steps);
    }
}

/// Enter, held only: while Core's view lets keys be held and the focus
/// has text, it is held, as a caret key; with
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
    let steps = [
        (down(ENTER, false), held("kb:enter", 1)),
        (up(ENTER, false), Act::Swallowed),
    ];
    each_does(&mut m, HOLD, steps);
    m.passed_on(1);
    for permit in [HoldPermit::Defer, HoldPermit::None] {
        let steps = [(down(ENTER, false), BARE), (up(ENTER, false), RELEASED)];
        each_does(&mut m, permit, steps);
    }
    let steps = [
        (down(RIGHT, true), held("kb:rightarrow", 2)),
        (down(ENTER, false), held("kb:enter", 3)),
    ];
    each_does(&mut m, HOLD, steps);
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

/// Right Arrow held in text, then the Verbatim key pressed: Right Arrow's
/// auto-repeat, which now completes a gesture, raises it, and so does each
/// after it.
#[test]
fn a_held_keys_auto_repeat_completing_a_gesture_raises_it_each_time() {
    let mut m = holding_machine();
    let steps = [
        (down(RIGHT, true), held("kb:rightarrow", 1)),
        (down(INSERT, true), Act::Swallowed),
        (down(RIGHT, true), raises("kb:rightarrow+verbatim")),
        (down(RIGHT, true), raises("kb:rightarrow+verbatim")),
    ];
    each_does(&mut m, HOLD, steps);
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
