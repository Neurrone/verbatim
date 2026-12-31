//! The decision machine's tests over scripted key streams and scripted time.

mod bypass;
mod changed_rules;
mod holding;
mod masking;
mod modifiers;
mod speech;

use verbatim_model::{FocusTextKind, KeyboardLayout, ModifierKeys};

use super::*;

/// Builds a map of bound gestures from raw identifiers.
fn map_of(ids: &[&str]) -> GestureMap {
    let swallowed = |id| (GestureId::parse(id).expect("valid id"), KeyUse::Swallowed);
    ids.iter().copied().map(swallowed).collect()
}

/// A decision whole: what it does to speech, what the hook does, and
/// whether the key is a modifier.
fn decided(speech: Option<KeySpeechEffect>, act: Act, modifier: bool) -> Decision {
    Decision {
        speech,
        act,
        modifier,
    }
}

/// A transition that reaches the application now, reporting `typing`.
const fn passes(typing: PressReport) -> Act {
    Act::Reaches {
        place: None,
        observed: None,
        typing,
        toggle: None,
    }
}

/// The same, deferred to `place`.
const fn deferred(place: u32, typing: PressReport) -> Act {
    Act::Reaches {
        place: Some(place),
        observed: None,
        typing,
        toggle: None,
    }
}

/// The gesture `id`, raised.
fn raised(id: &str) -> RaisedGesture {
    RaisedGesture {
        gesture: GestureId::parse(id).expect("valid id"),
    }
}

/// What the machine does with the user's `event` at `now`.
fn act(m: &mut TestMachine, event: KeyEvent, now: u64) -> Act {
    m.on_key(key(event, now)).act
}

/// Each of `steps`, the user's transitions at [`START`] with `permit`, does what it says.
fn each_does<const N: usize>(m: &mut TestMachine, permit: HoldPermit, steps: [(KeyEvent, Act); N]) {
    for (at, (event, does)) in steps.into_iter().enumerate() {
        let act = m.on_key(with(permit, event, START)).act;
        assert_eq!(act, does, "step {at}: {event:?}");
    }
}

/// A lock key passed to the application, which toggles its lock.
fn toggles(lock: ToggleKey) -> Act {
    Act::Reaches {
        place: None,
        observed: None,
        typing: PressReport::Translated,
        toggle: Some(lock),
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

/// The gesture `id`'s key held, at `place`.
fn held(id: &str, place: u32) -> Act {
    Act::Held {
        gesture: raised(id),
        place,
    }
}

/// A time on the run's shared clock, in microseconds, for a test to
/// start from.
const START: u64 = 1_000_000_000;

/// `n` milliseconds, in microseconds.
const fn ms(n: u64) -> u64 {
    n * 1_000
}

/// A caret key is held in a field and a terminal, Enter only in a field
/// where no input method composes, and a focus with no text holds
/// nothing.
#[test]
fn a_field_holds_caret_keys_and_enter_and_a_terminal_all_but_enter() {
    const RIGHT: u16 = 0x27;
    let permits = |text, composes: bool| {
        [RIGHT, VK_RETURN].map(|vk| {
            HoldPermit::in_front(text, vk, || Ok::<_, std::convert::Infallible>(composes)).unwrap()
        })
    };
    let (defer, hold) = (HoldPermit::Defer, HoldPermit::HoldAndDefer);
    assert_eq!(permits(FocusTextKind::None, false), [defer, defer]);
    assert_eq!(permits(FocusTextKind::Field, false), [hold, hold]);
    assert_eq!(permits(FocusTextKind::Field, true), [hold, defer]);
    assert_eq!(permits(FocusTextKind::Terminal, false), [hold, defer]);
    assert_eq!(permits(FocusTextKind::Terminal, true), [hold, defer]);
}

fn machine(config: DecisionConfig, ids: &[&str]) -> TestMachine {
    TestMachine::new(config, map_of(ids))
}

/// The default configuration but that Caps Lock acts as the Verbatim key too, as
/// in the laptop layout.
fn caps_config() -> DecisionConfig {
    DecisionConfig {
        keys: ModifierKeys::of_layout(KeyboardLayout::Laptop),
        ..DecisionConfig::of_test()
    }
}

fn down(vk: u16, extended: bool) -> KeyEvent {
    KeyEvent::new(vk, extended, true)
}

fn up(vk: u16, extended: bool) -> KeyEvent {
    KeyEvent::new(vk, extended, false)
}

fn key(event: KeyEvent, now: u64) -> KeyInput {
    KeyInput::user(event, now)
}

const CAPS: u16 = 0x14;
const INSERT: u16 = 0x2D;
const V: u16 = 0x56;
const Z: u16 = 0x5A;
const A: u16 = 0x41;
const CONTROL: u16 = 0x11;

const RIGHT: u16 = 0x27;
const X: u16 = 0x58;
const ESCAPE: u16 = 0x1B;

/// A machine binding Verbatim+Right Arrow, holding Right Arrow and
/// observing Escape, Caps Lock a Verbatim key.
fn holding_machine() -> TestMachine {
    let map = GestureMap::of(&[
        ("kb:rightarrow+verbatim", KeyUse::Swallowed),
        ("kb:escape", KeyUse::Observed),
        ("kb:rightarrow", KeyUse::Held),
    ]);
    TestMachine::new(caps_config(), map)
}

/// The user's `event` at `now`, with `permit`.
fn with(permit: HoldPermit, event: KeyEvent, now: u64) -> KeyInput {
    KeyInput::user(event, now).permitted(permit)
}

const HOLD: HoldPermit = HoldPermit::HoldAndDefer;

const ALT: u16 = 0xA4;
const RIGHT_ALT: u16 = 0xA5;
const HOME: u16 = 0x24;
const LEFT_WINDOWS: u16 = 0x5B;
const LEFT_SHIFT: u16 = 0xA0;
const RIGHT_SHIFT: u16 = 0xA1;
const LEFT_CONTROL: u16 = 0xA2;
const RIGHT_CONTROL: u16 = 0xA3;
const RIGHT_WINDOWS: u16 = 0x5C;
