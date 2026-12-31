//! The mask key sent behind a swallowed gesture with Alt or Windows down.

use super::{
    ALT, BARE, HOME, INSERT, LEFT_CONTROL, LEFT_SHIFT, LEFT_WINDOWS, RIGHT_ALT, START, X, Z,
    deferred, down, key, machine, passes, raised, raises, up,
};
use crate::KeyEvent;
use crate::state::decision::{Act, DecisionConfig, HoldPermit, KeyInput, KeySource, PressReport};
use crate::state::{TestMachine, VK_MASK};

/// The user's `event` at `now` with `permit`, where Core's view lets
/// keys be held, so that a gesture may be masked.
fn masking(permit: HoldPermit, event: KeyEvent, now: u64) -> KeyInput {
    KeyInput::user(event, now).permitted(permit).masking()
}

/// What each press of `keys` does, each a key and whether it is
/// extended, with no unsent key and a mask allowed.
fn presses(m: &mut TestMachine, keys: &[(u16, bool)]) -> Vec<Act> {
    keys.iter()
        .map(|&(vk, extended)| {
            m.on_key(masking(HoldPermit::None, down(vk, extended), START))
                .act
        })
        .collect()
}

/// What the press of `vk` before a gesture's last key does: the Verbatim
/// key is swallowed, and another modifier reaches the application.
fn held_before(vk: u16) -> Act {
    match vk {
        INSERT => Act::Swallowed,
        _ => passes(PressReport::Translated),
    }
}

/// The gesture `id` raised with a `mask` behind it.
fn masked(id: &str, mask: (u32, u32)) -> Act {
    Act::Gesture {
        gesture: raised(id),
        mask: Some(mask),
    }
}

/// Verbatim+Alt+Home with no unsent key: the gesture is swallowed
/// with a mask behind it, the unknown key's press and release unsent;
/// Home's release is swallowed, and Alt's, which would pass, waits
/// behind the mask. Once the mask and Alt's release come back passed
/// on, Alt passes again and a second press is
/// masked in its turn.
#[test]
fn a_gesture_with_alt_down_is_masked_and_alts_release_waits_behind_it() {
    let mut m = machine(DecisionConfig::of_test(), &["kb:verbatim+alt+home"]);
    for first in [1, 4] {
        assert_eq!(
            presses(&mut m, &[(INSERT, true), (ALT, false), (HOME, true)]),
            [
                held_before(INSERT),
                held_before(ALT),
                masked("kb:verbatim+alt+home", (first, first + 1)),
            ]
        );
        for (event, does) in [
            (up(HOME, true), Act::Swallowed),
            (up(ALT, false), deferred(first + 2, PressReport::Nothing)),
            (up(INSERT, true), Act::Swallowed),
        ] {
            let decision = m.on_key(masking(HoldPermit::Defer, event, START));
            assert_eq!(decision.act, does, "{event:?}");
        }
        assert_eq!(
            m.deferred_transitions().collect::<Vec<_>>(),
            [(VK_MASK, true), (VK_MASK, false), (ALT, false)]
        );
        m.passed_on(first + 2);
    }
}

/// Alt held before the Verbatim key, left or right (Alt Gr), a Windows
/// key, and Control and Shift together each get a mask behind the
/// gesture; Control or Shift
/// alone does not, nor does a chord nothing is bound to.
#[test]
fn only_alt_a_windows_key_or_control_and_shift_together_are_masked() {
    // The keys pressed in turn, and what the last press does.
    type Case = (&'static [(u16, bool)], Act);
    let ids = [
        "kb:verbatim+alt+home",
        "kb:verbatim+leftwindows+x",
        "kb:verbatim+control+shift+x",
        "kb:verbatim+control+x",
        "kb:verbatim+shift+x",
    ];
    let alt_home = || masked("kb:alt+home+verbatim", (1, 2));
    let cases: [Case; 7] = [
        (&[(ALT, false), (INSERT, true), (HOME, true)], alt_home()),
        (
            &[(RIGHT_ALT, true), (INSERT, true), (HOME, true)],
            alt_home(),
        ),
        (
            &[(LEFT_WINDOWS, true), (INSERT, true), (X, false)],
            masked("kb:leftwindows+verbatim+x", (1, 2)),
        ),
        (
            &[
                (LEFT_CONTROL, false),
                (LEFT_SHIFT, false),
                (INSERT, true),
                (X, false),
            ],
            masked("kb:control+shift+verbatim+x", (1, 2)),
        ),
        (
            &[(LEFT_CONTROL, false), (INSERT, true), (X, false)],
            raises("kb:control+verbatim+x"),
        ),
        (
            &[(LEFT_SHIFT, false), (INSERT, true), (X, false)],
            raises("kb:shift+verbatim+x"),
        ),
        (&[(ALT, false), (INSERT, true), (Z, false)], BARE),
    ];
    for (keys, last) in cases {
        let mut m = machine(DecisionConfig::of_test(), &ids);
        let (before, _) = keys.split_at(keys.len() - 1);
        let mut expected: Vec<_> = before.iter().map(|&(vk, _)| held_before(vk)).collect();
        expected.push(last);
        assert_eq!(presses(&mut m, keys), expected, "{keys:?}");
    }
}

/// A modifier whose own press was swallowed, as a gesture's, never
/// reached the application, and its release is swallowed too, so it
/// cannot act alone: with Verbatim+Left Alt bound, Alt's press is that
/// gesture, and Verbatim+Alt+Home after it gets no mask; likewise
/// with Verbatim+Left Control bound, Shift pressed after it, and
/// Verbatim+Control+Shift+X.
#[test]
fn a_modifier_whose_press_was_swallowed_is_not_masked() {
    let (alt, home) = ("kb:verbatim+leftalt", "kb:verbatim+alt+home");
    let mut m = machine(DecisionConfig::of_test(), &[alt, home]);
    assert_eq!(
        presses(&mut m, &[(INSERT, true), (ALT, false), (HOME, true)]),
        [Act::Swallowed, raises(alt), raises(home)]
    );
    let (control, x) = ("kb:verbatim+leftcontrol", "kb:verbatim+control+shift+x");
    let mut m = machine(DecisionConfig::of_test(), &[control, x]);
    let keys = [
        (INSERT, true),
        (LEFT_CONTROL, false),
        (LEFT_SHIFT, false),
        (X, false),
    ];
    let shift = held_before(LEFT_SHIFT);
    assert_eq!(
        presses(&mut m, &keys),
        [Act::Swallowed, raises(control), shift, raises(x)]
    );
}

/// Verbatim+Alt+Home held with auto-repeat: the repeat is masked too,
/// counted as a further press; while Core's view lets no key be held, or
/// for Verbatim's own key, a gesture gets no mask.
#[test]
fn auto_repeat_is_masked_and_no_mask_without_the_view_or_for_own_keys() {
    let id = "kb:alt+home+verbatim";
    let mut m = machine(DecisionConfig::of_test(), &[id]);
    presses(&mut m, &[(ALT, false), (INSERT, true)]);
    let mut home = |input| m.on_key(input).act;
    let pressed = down(HOME, true);
    let first = home(masking(HoldPermit::None, pressed, START));
    assert_eq!(first, masked(id, (1, 2)));
    let repeat = home(masking(HoldPermit::Defer, pressed, START));
    assert_eq!(repeat, masked(id, (3, 4)));

    let mut m = machine(DecisionConfig::of_test(), &[id]);
    presses(&mut m, &[(ALT, false), (INSERT, true)]);
    assert_eq!(m.on_key(key(pressed, START)).act, raises(id), "no view");
    m.on_key(key(up(HOME, true), START));
    let own = masking(HoldPermit::None, pressed, START).by(KeySource::Own);
    assert_eq!(m.on_key(own).act, raises(id), "Verbatim's own");
    assert!(!m.has_outstanding());
}
