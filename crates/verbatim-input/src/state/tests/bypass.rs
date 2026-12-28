//! Keys while Core's thread has run past the Core activity limit
//! (`books/dev/src/explanation/design/containment.md`, "Keys around a stuck
//! Core"): they pass around Core, but a key with a transition among the unsent
//! keys waits behind them.

use super::{
    A, CAPS, HOLD, LEFT_CONTROL, RIGHT, START, X, decided, deferred, down, holding_machine, key,
    passes, raised, up, with,
};
use crate::state::decision::{Act, KeySpeechEffect, PressReport};

/// A key that passes around Core: it reaches the application now and
/// reports nothing.
const AROUND: Act = passes(PressReport::Nothing);

/// With nothing unsent, an unresponsive Core's keys reach the application
/// with the table of keys unread: the Verbatim modifier and a bound gesture
/// pass, each press still cancelling speech, where a responsive Core's
/// would be swallowed and raised. The modifier is still tracked, so a key
/// once Core keeps up again completes the chord.
#[test]
fn with_nothing_unsent_keys_pass_around_an_unresponsive_core() {
    let mut responsive = holding_machine();
    assert_eq!(
        responsive.on_key(key(down(CAPS, false), START)),
        decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true)
    );
    assert_eq!(
        responsive.on_key(key(down(RIGHT, true), START)).emitted(),
        Some(&raised("kb:rightarrow+verbatim"))
    );

    let mut m = holding_machine();
    let around = |event| key(event, START).unresponsive();
    assert_eq!(
        m.on_key(around(down(CAPS, false))),
        decided(Some(KeySpeechEffect::Cancel), AROUND, true)
    );
    assert_eq!(
        m.on_key(around(down(RIGHT, true))),
        decided(Some(KeySpeechEffect::Cancel), AROUND, false)
    );
    assert_eq!(
        m.on_key(around(up(RIGHT, true))),
        decided(None, AROUND, false)
    );
    assert!(!m.has_outstanding());
    assert_eq!(
        m.on_key(key(down(RIGHT, true), START)).emitted(),
        Some(&raised("kb:rightarrow+verbatim"))
    );
    assert_eq!(
        m.on_key(around(up(CAPS, false))),
        decided(None, AROUND, false)
    );
}

/// With a held caret key and a letter deferred behind it, an unresponsive
/// Core's other keys pass ahead of them, where a responsive Core's are
/// deferred; the letter's release still waits behind its press, and the
/// held key's auto-repeat waits behind them too, and with it its release.
#[test]
fn a_key_with_a_transition_unsent_still_waits_behind_it() {
    let start = |m: &mut crate::state::TestMachine| {
        assert_eq!(
            m.on_key(with(HOLD, down(RIGHT, true), START)).act,
            Act::Held {
                gesture: raised("kb:rightarrow"),
                place: 1
            }
        );
        assert_eq!(
            m.on_key(with(HOLD, down(X, false), START)).act,
            deferred(2, PressReport::TranslatedOrPassed)
        );
    };
    let mut responsive = holding_machine();
    start(&mut responsive);
    assert_eq!(
        responsive.on_key(with(HOLD, down(A, false), START)).act,
        deferred(3, PressReport::TranslatedOrPassed)
    );

    let mut m = holding_machine();
    start(&mut m);
    let around = |event| with(HOLD, event, START).unresponsive();
    assert_eq!(
        m.on_key(around(down(A, false))),
        decided(Some(KeySpeechEffect::Cancel), AROUND, false)
    );
    assert_eq!(m.on_key(around(up(A, false))), decided(None, AROUND, false));
    assert_eq!(
        m.on_key(around(up(X, false))),
        decided(None, deferred(3, PressReport::Nothing), false)
    );
    assert_eq!(
        m.on_key(around(down(RIGHT, true))),
        decided(
            Some(KeySpeechEffect::Cancel),
            deferred(4, PressReport::Nothing),
            false
        )
    );
    assert_eq!(
        m.on_key(around(up(RIGHT, true))),
        decided(None, deferred(5, PressReport::Nothing), false)
    );
    assert_eq!(
        m.deferred_transitions().collect::<Vec<_>>(),
        [(X, true), (X, false), (RIGHT, true), (RIGHT, false)]
    );
}

/// A release passes around Core only when its press reached the
/// application: one whose press was swallowed while Core kept up is
/// swallowed, and one pressed around Core passes once Core keeps up.
#[test]
fn a_release_passes_only_when_its_press_did() {
    let mut m = holding_machine();
    assert_eq!(m.on_key(key(down(CAPS, false), START)).act, Act::Swallowed);
    assert_eq!(
        m.on_key(key(up(CAPS, false), START).unresponsive()),
        decided(None, Act::Swallowed, false)
    );
    assert_eq!(
        m.on_key(with(HOLD, down(RIGHT, true), START).unresponsive())
            .act,
        AROUND
    );
    assert_eq!(
        m.on_key(with(HOLD, up(RIGHT, true), START)),
        decided(None, passes(PressReport::Nothing), false)
    );
}

/// The release of a key whose press the hook never saw passes around Core,
/// as it does while Core keeps up, since the application may have the key
/// down: with nothing unsent, and ahead of a held key.
#[test]
fn an_unseen_presss_release_passes_around_core() {
    let release = with(HOLD, up(LEFT_CONTROL, false), START);
    let passed = decided(None, AROUND, false);
    assert_eq!(holding_machine().on_key(release), passed);

    let mut m = holding_machine();
    assert_eq!(m.on_key(release.unresponsive()), passed);
    assert_eq!(
        m.on_key(with(HOLD, down(RIGHT, true), START)).act,
        Act::Held {
            gesture: raised("kb:rightarrow"),
            place: 1
        }
    );
    assert_eq!(m.on_key(release.unresponsive()), passed);
    assert_eq!(m.deferred_transitions().count(), 0);
}

/// A held caret key's release, with no auto-repeat between, is swallowed
/// around Core: its press did not reach the application, and Core sends
/// the key again, press and release, once its caret is read.
#[test]
fn a_held_keys_release_is_swallowed_around_core() {
    let mut m = holding_machine();
    assert_eq!(
        m.on_key(with(HOLD, down(RIGHT, true), START)).act,
        Act::Held {
            gesture: raised("kb:rightarrow"),
            place: 1
        }
    );
    assert_eq!(
        m.on_key(with(HOLD, up(RIGHT, true), START).unresponsive()),
        decided(None, Act::Swallowed, false)
    );
    assert!(m.has_outstanding());
    assert_eq!(m.deferred_transitions().count(), 0);
}
