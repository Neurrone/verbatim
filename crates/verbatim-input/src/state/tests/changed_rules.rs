//! Keys that are down as the rules change: rows of the table in
//! `books/dev/src/explanation/design/key-holding.md`, "Keys held as the rules change".

use super::*;

/// What the machine does with the user's `event` at `now`.
fn act(m: &mut TestMachine, event: KeyEvent, now: u64) -> Act {
    m.on_key(key(event, now)).act
}

/// Caps Lock passed to the application, which toggles it.
fn toggles() -> Act {
    Act::Reaches {
        place: None,
        observed: None,
        typing: PressReport::Translated,
        toggle: Some(ToggleKey::CapsLock),
    }
}

/// A release that reaches the application.
const RELEASED: Act = passes(PressReport::Nothing);

/// A key that reaches the application and may have edited the text.
const BARE: Act = passes(PressReport::TranslatedOrPassed);

/// The bound gesture `id`, raised with no mask.
fn raises(id: &str) -> Act {
    Act::Gesture {
        gesture: raised(id),
        mask: None,
    }
}

/// Caps Lock held as the Verbatim key as it stops being one is swallowed till it is
/// up, so it does not toggle and Windows is not left with it down. It is then an
/// ordinary key, however soon it is pressed: its tap hands nothing over, so the
/// Verbatim key behind it is not passed on too.
#[test]
fn a_verbatim_key_held_as_it_stops_being_one_stays_it_until_it_is_up() {
    let mut m = machine(caps_config(), &[]);
    let caps = down(CAPS, false);
    let verbatim = decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true);
    assert_eq!(m.on_key(key(caps, START)), verbatim);
    m.rules.config = DecisionConfig::of_test();
    assert_eq!(m.on_key(key(caps, START)), verbatim);
    assert_eq!(act(&mut m, up(CAPS, false), START), Act::Swallowed);

    let ordinary = decided(Some(KeySpeechEffect::Cancel), toggles(), false);
    assert_eq!(m.on_key(key(caps, START)), ordinary);
    assert_eq!(act(&mut m, down(INSERT, true), START), Act::Swallowed);
}

/// Caps Lock held as an ordinary key as it becomes a Verbatim key, already toggled,
/// stays ordinary till it is up: its repeats and release pass, and a key pressed with it
/// is that key alone.
#[test]
fn an_ordinary_key_held_as_it_becomes_a_verbatim_key_stays_ordinary_until_it_is_up() {
    let mut m = machine(DecisionConfig::of_test(), &["kb:v+verbatim"]);
    assert_eq!(act(&mut m, down(CAPS, false), START), toggles());
    m.rules.config = caps_config();
    let repeat = m.on_key(key(down(CAPS, false), START));
    let ordinary = decided(Some(KeySpeechEffect::Cancel), toggles(), false);
    assert_eq!(repeat, ordinary);
    assert_eq!(act(&mut m, down(V, false), START), BARE);
    assert_eq!(act(&mut m, up(V, false), START), RELEASED);
    assert_eq!(act(&mut m, up(CAPS, false), START), RELEASED);

    assert_eq!(act(&mut m, down(CAPS, false), START), Act::Swallowed);
    assert_eq!(act(&mut m, down(V, false), START), raises("kb:v+verbatim"));
}

/// A tap's time is judged by the rules in force at the next press, from the release.
#[test]
fn a_tap_is_judged_by_the_time_in_force_at_the_next_press() {
    for (timeout, after, second) in [(100, 200, Act::Swallowed), (1_000, 700, toggles())] {
        let mut m = machine(caps_config(), &[]);
        act(&mut m, down(CAPS, false), START);
        act(&mut m, up(CAPS, false), START);
        m.rules.config.multi_press_timeout = Duration::from_millis(timeout);
        let pressed = act(&mut m, down(CAPS, false), START + ms(after));
        assert_eq!(pressed, second, "{timeout}");
    }
}

/// What a gesture's key does is asked at each press of it, repeats included, and its
/// release goes where its presses did.
#[test]
fn a_gesture_held_as_the_table_changes_does_what_the_new_table_says() {
    let (bound, unbound) = (map_of(&["kb:v+verbatim"]), map_of(&[]));
    let v = raises("kb:v+verbatim");
    // The table as it goes down and what that does, then the table after.
    let held = |before: &GestureMap, first: &Act, after: &GestureMap| {
        let mut m = TestMachine::new(DecisionConfig::of_test(), before.clone());
        act(&mut m, down(INSERT, true), START);
        assert_eq!(act(&mut m, down(V, false), START), *first);
        m.rules = HookRules {
            config: caps_config(),
            gestures: after.clone(),
        };
        m
    };
    // Each: its repeat, its release, and its next press.
    let after = |mut m: TestMachine| {
        let next = [down(V, false), up(V, false), down(V, false)];
        next.map(|event| act(&mut m, event, START))
    };
    let still = after(held(&bound, &v, &bound));
    assert_eq!(still, [v.clone(), Act::Swallowed, v.clone()]);
    let lost = after(held(&bound, &v, &unbound));
    assert_eq!(lost, [BARE, RELEASED, BARE]);
    let gained = after(held(&unbound, &BARE, &bound));
    assert_eq!(gained, [v.clone(), RELEASED, v.clone()]);

    let mut m = held(&bound, &v, &unbound);
    assert_eq!(act(&mut m, up(V, false), START), Act::Swallowed);
}

/// Whether a key cuts speech is asked at each press by the rules in force, but a key held as
/// a Verbatim key types no character, and Shift pauses once however long it is held.
#[test]
fn a_key_held_as_typings_interrupt_changes_cuts_speech_by_the_new_setting() {
    let quiet = |config| DecisionConfig {
        interrupt_for_characters: false,
        ..config
    };
    let (cut, pause) = (KeySpeechEffect::Cancel, KeySpeechEffect::TogglePause);
    let speech = |m: &mut TestMachine, event| m.on_key(key(event, START)).speech;

    let mut m = machine(DecisionConfig::of_test(), &[]);
    assert_eq!(speech(&mut m, down(X, false)), Some(cut));
    m.rules.config = quiet(DecisionConfig::of_test());
    assert_eq!(speech(&mut m, down(X, false)), None);
    m.rules.config = DecisionConfig::of_test();
    assert_eq!(speech(&mut m, down(X, false)), Some(cut));
    assert_eq!(speech(&mut m, up(X, false)), None);

    let shift = down(LEFT_SHIFT, false);
    assert_eq!(speech(&mut m, shift), Some(pause));
    m.rules.config = quiet(DecisionConfig::of_test());
    assert_eq!(speech(&mut m, shift), None);
    m.rules.config = DecisionConfig::of_test();
    assert_eq!(speech(&mut m, shift), None);
    assert_eq!(speech(&mut m, up(LEFT_SHIFT, false)), None);
    assert_eq!(speech(&mut m, shift), Some(pause));

    let caps = down(CAPS, false);
    let mut m = machine(caps_config(), &[]);
    assert_eq!(speech(&mut m, caps), Some(cut));
    m.rules.config = quiet(DecisionConfig::of_test());
    assert_eq!(speech(&mut m, caps), Some(cut));
    speech(&mut m, up(CAPS, false));
    assert_eq!(speech(&mut m, caps), None);
    m.rules.config = quiet(caps_config());
    assert_eq!(speech(&mut m, caps), None);
}
