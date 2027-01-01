//! The hook's keys as Core takes them, and the unsent keys' order, exit and
//! end.

use std::sync::mpsc::channel;

use verbatim_model::stroke::{HeldStroke, Modifier, SentTransition, Stroke};
use verbatim_protocol::peer::Time;

use super::*;
use crate::machinery::jobs::tickets::{Timed, Timers};

fn stroke(vk: u16) -> Stroke {
    Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence: 0,
    }
}

/// Down held, then Control pressed and released behind it, then a held
/// key its job consumed: the unsent keys as Core's end finds them.
fn held_with_control_behind(timers: &mut Timers) -> UnsentKeys {
    let mut unsent = UnsentKeys::default();
    for (key, vk) in [(KeySeq::new(1), 0x28), (KeySeq::new(2), 0x26)] {
        let held = HeldStroke {
            stroke: stroke(vk),
            modifiers: Vec::new(),
        };
        unsent.hold(key, held, timers.at(Time(0), Timed::Key(key)));
    }
    for pressed in [true, false] {
        assert_eq!(unsent.defer((stroke(0x11), pressed), None), []);
    }
    assert_eq!(unsent.consume(KeySeq::new(2)), KeyState::Held);
    unsent
}

/// The exit releases each key whose last unsent transition is a
/// release, a held key counting as one, in the order of those
/// releases; not a key still down, nor a character typed as Unicode.
#[test]
fn the_exit_releases_the_keys_held_down() {
    let (drops, _dropped) = channel();
    let mut timers = Timers::new(drops);
    let mut unsent = UnsentKeys::default();
    let key = KeySeq::new(1);
    let held = HeldStroke {
        stroke: stroke(65),
        modifiers: Vec::new(),
    };
    unsent.hold(key, held, timers.at(Time(0), Timed::Key(key)));
    let unicode = Stroke {
        vk: verbatim_model::stroke::VK_PACKET,
        ..stroke(0x41)
    };
    for (stroke, pressed) in [
        (stroke(66), true),
        (stroke(67), false),
        (stroke(66), false),
        (stroke(68), true),
        (unicode, false),
    ] {
        assert_eq!(unsent.defer((stroke, pressed), None), []);
    }
    assert_eq!(unsent.exit(), [stroke(65), stroke(67), stroke(66)]);
    assert_eq!(unsent.ready(), [], "every unsent key is dropped");
}

/// Core's end takes the held strokes and deferred transitions in
/// order, not a dropped key, and only once.
#[test]
fn the_end_takes_the_unsent_keys_in_order() {
    let (drops, _dropped) = channel();
    let mut timers = Timers::new(drops);
    let mut unsent = held_with_control_behind(&mut timers);
    let down = HeldStroke {
        stroke: stroke(0x28),
        modifiers: Vec::new(),
    };
    let control = |pressed| SentTransition::Deferred {
        stroke: stroke(0x11),
        pressed,
    };
    assert_eq!(
        unsent.take_at_end(),
        [SentTransition::Held(down), control(true), control(false)]
    );
    assert_eq!(unsent.take_at_end(), [], "they are taken once");
}

/// Core's end leaves no key down, over every mix of up to four unsent
/// keys behind a held one: held keys, deferred presses and releases,
/// a release whose press was sent before, and a character typed as
/// Unicode. The end sends the unsent keys in order, then only releases,
/// each of a key down at the time, and leaves none down.
#[test]
fn the_end_leaves_no_key_down() {
    let unicode = Stroke {
        vk: verbatim_model::stroke::VK_PACKET,
        ..stroke(0x41)
    };
    let held = |vk| HeldStroke {
        stroke: stroke(vk),
        modifiers: Vec::new(),
    };
    let deferred = |stroke, pressed| SentTransition::Deferred { stroke, pressed };
    let alphabet = [
        SentTransition::Held(held(0x41)),
        deferred(stroke(0x41), true),
        deferred(stroke(0x41), false),
        deferred(stroke(0x10), true),
        deferred(stroke(0x10), false),
        deferred(unicode, true),
    ];
    let mut mixes = vec![vec![SentTransition::Held(held(0x28))]];
    let mut checked = 0;
    for _ in 0..4 {
        mixes = mixes
            .iter()
            .flat_map(|mix| {
                alphabet.iter().map(move |item| {
                    let mut longer = mix.clone();
                    longer.push(item.clone());
                    longer
                })
            })
            .collect();
        for mix in &mixes {
            let (drops, _dropped) = channel();
            let mut timers = Timers::new(drops);
            let mut unsent = UnsentKeys::default();
            for (number, item) in (1..).zip(mix) {
                match item {
                    SentTransition::Held(stroke) => {
                        let key = KeySeq::new(number);
                        let release = timers.at(Time(0), Timed::Key(key));
                        unsent.hold(key, stroke.clone(), release);
                    }
                    SentTransition::Deferred { stroke, pressed } => {
                        assert_eq!(unsent.defer((*stroke, *pressed), None), []);
                    }
                }
            }
            let sent = unsent.take_at_end();
            assert_eq!(sent[..mix.len()], mix[..], "the unsent keys, in order");
            let mut down: Vec<u16> = Vec::new();
            for (place, transition) in sent.iter().enumerate() {
                let added = place >= mix.len();
                match transition {
                    SentTransition::Deferred { stroke, .. } if stroke.is_unicode() => {
                        assert!(!added, "{mix:?}: {sent:?}");
                    }
                    // Its press and its release.
                    SentTransition::Held(held) => {
                        assert!(!added, "{mix:?}: {sent:?}");
                        down.retain(|vk| *vk != held.stroke.vk);
                    }
                    SentTransition::Deferred {
                        stroke,
                        pressed: true,
                    } => {
                        assert!(!added, "{mix:?}: {sent:?}");
                        down.retain(|vk| *vk != stroke.vk);
                        down.push(stroke.vk);
                    }
                    SentTransition::Deferred {
                        stroke,
                        pressed: false,
                    } => {
                        assert!(
                            !added || down.contains(&stroke.vk),
                            "{mix:?} releases a key it never pressed: {sent:?}"
                        );
                        down.retain(|vk| *vk != stroke.vk);
                    }
                }
            }
            assert_eq!(
                down,
                Vec::<u16>::new(),
                "{mix:?} leaves keys down: {sent:?}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 6 + 36 + 216 + 1296);
}

/// A panic inside a change leaves the unsent keys torn, and Core's end
/// then takes none of them.
#[test]
fn a_panic_inside_a_change_leaves_nothing_to_send() {
    let (drops, _dropped) = channel();
    let mut timers = Timers::new(drops);
    let mut unsent = held_with_control_behind(&mut timers);
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        unsent.panic_in_change();
    }));
    assert!(panicked.is_err());
    assert_eq!(unsent.take_at_end(), []);
}

use std::cell::RefCell;

use verbatim_input::{
    DecisionConfig, GestureMap, HoldPermit, KeyEvent, KeyInput, KeySource, KeyUse, TestMachine,
};

use crate::sim::Key;
use crate::{Reducer, ReducerStart};

thread_local! {
    /// The gestures [`command`] was asked to resolve, in order.
    static RESOLVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Resolves every gesture as described, keeping its name.
fn command(_: &Core, gesture: &GestureId) -> Resolved {
    RESOLVED.with_borrow_mut(|asked| asked.push(gesture.as_str().to_owned()));
    Resolved::Refused(Refused::Described)
}

/// The gesture `id` as the hook raises it.
fn raised(id: &str) -> RaisedGesture {
    RaisedGesture {
        gesture: GestureId::parse(id).expect("a gesture"),
    }
}

/// The time the tests' keys are decided at.
const AT: u64 = 5_000;

/// The hook's decision machine and a new reducer, whose records `hooked`
/// reads.
struct Hook {
    machine: TestMachine,
    reducer: Reducer,
    last: KeySeq,
}

impl Hook {
    fn new(map: GestureMap) -> Self {
        Self {
            machine: TestMachine::new(DecisionConfig::of_test(), map),
            reducer: Reducer::new(Time(1_000), ReducerStart::of_test()),
            last: KeySeq::NONE_YET,
        }
    }

    /// What Core is given of `input`, and the place the hook gave
    /// it, if any, or its mask's.
    fn key(&mut self, input: KeyInput) -> (String, Option<u32>) {
        let decision = self.machine.on_key(input);
        let place = match decision.verdict() {
            Verdict::Hold(place) | Verdict::Defer(place) => Some(place),
            Verdict::Pass | Verdict::Swallow => decision.mask().map(|(press, _)| press),
        };
        if input.event.pressed {
            self.last = KeySeq::after(self.last);
        }
        let told = HookedKey::for_core(self.last, AT, input.event, KeySource::User, decision);
        let inputs = told.map_or_else(Vec::new, |told| {
            hooked(&self.reducer.core(), &told, command)
        });
        (format!("{inputs:?}"), place)
    }
}

/// The user's transition of `vk`, extended or not, pressed or not.
const fn event(vk: u16, extended: bool, pressed: bool) -> KeyEvent {
    KeyEvent {
        vk,
        scan_code: 0,
        extended,
        injected: false,
        pressed,
    }
}

/// The user's `event` with `permit`, Num Lock off, where Core's view
/// lets keys be held or not (`may_mask`).
const fn input(event: KeyEvent, permit: HoldPermit, may_mask: bool) -> KeyInput {
    KeyInput {
        event,
        now: AT,
        num_lock: false,
        source: KeySource::User,
        permit,
        may_mask,
        core: verbatim_model::CoreResponsiveness::Responsive,
    }
}

/// The stroke of `event` at the hook's `place`.
const fn stroke_at(event: KeyEvent, place: u32) -> Stroke {
    Stroke {
        vk: event.vk,
        scan_code: event.scan_code,
        extended: event.extended,
        sequence: place,
    }
}

/// A caret key held in a text field reaches Core as a press carrying
/// its held stroke, resolved by the gesture the hook observed; a
/// character typed behind it is a press the hook names nothing for,
/// unbound and not gone, and its transitions are deferred behind the held
/// key, the release told without a press.
#[test]
fn a_held_key_and_one_deferred_behind_it_reach_core_in_the_hooks_order() {
    let mut hook = Hook::new(
        crate::machinery::commands_and_events::commands::hook_rules(
            &verbatim_settings::Settings::default(),
        )
        .gestures,
    );
    let hold = HoldPermit::HoldAndDefer;
    let down = event(0x28, true, true);
    let (inputs, place) = hook.key(input(down, hold, false));
    let place = place.expect("the caret key is held");
    let back = HeldStroke {
        stroke: stroke_at(down, place),
        modifiers: Vec::new(),
    };
    let press = Key::at(Time(AT))
        .goes(Goes::held(back))
        .speech(KeySpeech::Cancels)
        .press()
        .named(raised("kb:downarrow"));
    let expected = vec![Input::Pressed(press, Resolved::Refused(Refused::Described))];
    assert_eq!(inputs, format!("{expected:?}"));
    assert_eq!(
        RESOLVED.with_borrow(Clone::clone),
        ["kb:downarrow"],
        "the observed gesture is resolved"
    );
    let typed = event(0x41, false, true);
    let (inputs, place) = hook.key(input(typed, hold, false));
    let place = place.expect("the character is deferred behind the held key");
    let press = Key::at(Time(AT))
        .number(2)
        .speech(KeySpeech::Cancels)
        .press();
    let expected = vec![
        Input::Pressed(press, Resolved::Refused(Refused::Unbound)),
        Input::Deferred {
            stroke: stroke_at(typed, place),
            pressed: true,
            key: Some(KeySeq::new(2)),
        },
    ];
    assert_eq!(inputs, format!("{expected:?}"));
    let release = event(0x41, false, false);
    let (inputs, place) = hook.key(input(release, hold, false));
    let place = place.expect("the release is deferred too");
    let expected = vec![Input::Deferred {
        stroke: stroke_at(release, place),
        pressed: false,
        key: None,
    }];
    assert_eq!(inputs, format!("{expected:?}"));
    assert_eq!(RESOLVED.with_borrow(Vec::len), 1, "nothing else resolved");
}

/// A modifier the hook names no gesture for, Shift or Right Control,
/// reaches Core as a press that passes, as NVDA's `isModifier` keys do
/// (`nvda/source/keyboardHandler.py` 553 to 554, `_get_isModifier`), and
/// forgets no command; any other key with no gesture, F, is unbound. The
/// release of neither reaches Core.
#[test]
fn a_modifier_the_hook_names_nothing_for_passes_and_another_key_is_unbound() {
    let mut hook = Hook::new(GestureMap::from_iter([]));
    for (vk, extended, refused) in [
        (0x10, false, Refused::Passes),
        (0xA3, true, Refused::Passes),
        (0x46, false, Refused::Unbound),
    ] {
        let mut key =
            |pressed| hook.key(input(event(vk, extended, pressed), HoldPermit::None, false));
        let (inputs, _) = key(true);
        let resolved = format!("{:?})]", Resolved::Refused(refused));
        assert!(
            inputs.starts_with("[Pressed(") && inputs.ends_with(&resolved),
            "key {vk:#04x}: {inputs}"
        );
        assert_eq!(key(false).0, "[]", "its release");
    }
}

/// The Verbatim modifier swallowed alone passes and cuts speech; a
/// gesture raised while Alt is down, where keys may be held, is
/// resolved and followed by its mask, the unknown key pressed and
/// released at the places the hook gave them.
#[test]
fn a_masked_gesture_reaches_core_with_its_mask_behind_it() {
    let gesture = GestureId::parse("kb:verbatim+alt+home").expect("a gesture");
    let mut hook = Hook::new(GestureMap::from_iter([(gesture, KeyUse::Swallowed)]));
    let masking = |event| input(event, HoldPermit::None, true);
    let insert = event(0x2D, true, true);
    let (inputs, _) = hook.key(masking(insert));
    let press = Key::at(Time(AT))
        .speech(KeySpeech::Cancels)
        .modifier(true)
        .press();
    let expected = vec![Input::Pressed(press, Resolved::Refused(Refused::Passes))];
    assert_eq!(inputs, format!("{expected:?}"));
    hook.key(masking(event(0xA4, false, true)));
    let home = event(0x24, true, true);
    let (inputs, mask_at) = hook.key(masking(home));
    let mask_at = mask_at.expect("the gesture is masked");
    assert_eq!(RESOLVED.with_borrow(Clone::clone), ["kb:alt+home+verbatim"]);
    let press = Key::at(Time(AT))
        .number(3)
        .speech(KeySpeech::Cancels)
        .press()
        .named(raised("kb:verbatim+alt+home"));
    let mask = |place, pressed| Input::Deferred {
        stroke: Stroke {
            vk: VK_MASK,
            scan_code: 0,
            extended: false,
            sequence: place,
        },
        pressed,
        key: None,
    };
    let expected = vec![
        Input::Pressed(press, Resolved::Refused(Refused::Described)),
        mask(mask_at, true),
        mask(mask_at + 1, false),
    ];
    assert_eq!(inputs, format!("{expected:?}"));
}

/// Control+Left Arrow is held, Control's press having passed; Core's
/// thread runs past its activity limit, and Control's release passes
/// around it, ahead of the held Left. Windows no longer has Control down
/// when Core sends Left, so the held stroke names it, to be pressed around
/// it as NVDA's gesture send does.
#[test]
fn a_held_key_names_its_modifiers_since_a_release_can_pass_around_core() {
    let mut hook = Hook::new(
        crate::machinery::commands_and_events::commands::hook_rules(
            &verbatim_settings::Settings::default(),
        )
        .gestures,
    );
    let hold = |event| input(event, HoldPermit::HoldAndDefer, false);
    let control = |pressed| event(0xA2, false, pressed);
    let (_, place) = hook.key(hold(control(true)));
    assert_eq!(place, None, "Control's press passes");
    let left = event(0x25, true, true);
    let (inputs, place) = hook.key(hold(left));
    let place = place.expect("the caret key is held");
    let held = HeldStroke {
        stroke: stroke_at(left, place),
        modifiers: vec![Modifier::Control],
    };
    let press = Key::at(Time(AT))
        .number(2)
        .goes(Goes::held(held))
        .speech(KeySpeech::Cancels)
        .press()
        .named(raised("kb:control+leftarrow"));
    let expected = vec![Input::Pressed(press, Resolved::Refused(Refused::Described))];
    let around = hook.machine.on_key(KeyInput {
        core: verbatim_model::CoreResponsiveness::Unresponsive,
        ..hold(control(false))
    });
    assert_eq!(around.verdict(), Verdict::Pass, "its release goes around");
    assert!(hook.machine.has_outstanding(), "Left has not been sent");
    assert_eq!(inputs, format!("{expected:?}"));
}
