//! The mask key sent behind a swallowed gesture with Alt or Windows down.

use verbatim_model::GestureId;

use super::{
    ALT, HOME, INSERT, LEFT_CONTROL, LEFT_SHIFT, LEFT_WINDOWS, RIGHT_ALT, START, X, Z, decided,
    deferred, down, key, machine, ms, passes, raised, up, with,
};
use crate::KeyEvent;
use crate::state::decision::{
    Act, Decision, DecisionConfig, HoldPermit, KeyInput, KeySource, KeySpeechEffect, PressReport,
    RaisedGesture,
};
use crate::state::{DecisionMachine, VK_MASK};

/// The user's `event` at `now` with `permit`, where Core's view lets
/// keys be held, so that a gesture may be masked.
pub(super) fn masking(permit: HoldPermit, event: KeyEvent, now: u64) -> KeyInput {
    KeyInput::user(event, now).permitted(permit).masking()
}

/// The decision of each press of `keys`, each a key and whether it is
/// extended, with nothing in line and a mask allowed.
pub(super) fn presses(m: &mut DecisionMachine, keys: &[(u16, bool)]) -> Vec<Decision> {
    keys.iter()
        .map(|&(vk, extended)| m.on_key(masking(HoldPermit::None, down(vk, extended), START)))
        .collect()
}

/// The decision of a press of `vk` held before a gesture's last key:
/// the Verbatim key is swallowed, and a modifier reaches the
/// application, Shift pausing speech and any other cancelling it.
fn held_before(vk: u16) -> Decision {
    match vk {
        INSERT => decided(Some(KeySpeechEffect::Cancel), Act::Swallowed, true),
        LEFT_SHIFT => decided(
            Some(KeySpeechEffect::TogglePause),
            passes(PressReport::Translated),
            true,
        ),
        _ => decided(
            Some(KeySpeechEffect::Cancel),
            passes(PressReport::Translated),
            true,
        ),
    }
}

/// The decision of the press that raises `id` the first time, with
/// `mask` behind it.
fn masked(id: &str, mask: Option<(u32, u32)>) -> Decision {
    let gesture = Act::Gesture {
        gesture: raised(id, 0),
        mask,
    };
    decided(Some(KeySpeechEffect::Cancel), gesture, false)
}

/// Verbatim+Alt+Home with nothing in line: the gesture is swallowed
/// with a mask behind it, the unknown key's press and release in line;
/// Home's release is swallowed, and Alt's, which would pass, waits
/// behind the mask. Once the mask and Alt's release come back passed
/// on, Alt passes again and a second press counts as a double press,
/// masked in its turn.
#[test]
fn a_gesture_with_alt_down_is_masked_and_alts_release_waits_behind_it() {
    let mut m = machine(DecisionConfig::default(), &["kb:verbatim+alt+home"]);
    let none = HoldPermit::None;
    let defer = HoldPermit::Defer;
    let mut t = START;
    for (repeat, first) in [(0, 1), (1, 4)] {
        assert_eq!(
            m.on_key(masking(none, down(INSERT, true), t)),
            held_before(INSERT)
        );
        assert_eq!(
            m.on_key(with(none, down(ALT, false), t)),
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::Translated),
                true
            )
        );
        assert_eq!(
            m.on_key(masking(none, down(HOME, true), t)),
            Decision {
                modifier: false,
                speech: Some(KeySpeechEffect::Cancel),
                act: Act::Gesture {
                    gesture: RaisedGesture {
                        gesture: GestureId::parse("kb:verbatim+alt+home").expect("valid id"),
                        repeat,
                    },
                    mask: Some((first, first + 1)),
                },
            }
        );
        assert_eq!(
            m.on_key(masking(defer, up(HOME, true), t)),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.on_key(masking(defer, up(ALT, false), t)),
            decided(None, deferred(first + 2, PressReport::Nothing), false)
        );
        assert_eq!(
            m.on_key(masking(defer, up(INSERT, true), t)),
            decided(None, Act::Swallowed, false)
        );
        assert_eq!(
            m.deferred_transitions().collect::<Vec<_>>(),
            [(VK_MASK, true), (VK_MASK, false), (ALT, false)]
        );
        m.passed_on(first + 2);
        t += ms(100);
    }
}

/// Alt held before the Verbatim key, left or right (Alt Gr), a Windows
/// key, and Control and Shift together each get a mask behind the
/// gesture; Control or Shift
/// alone does not, nor does a chord nothing is bound to.
#[test]
fn only_alt_a_windows_key_or_control_and_shift_together_are_masked() {
    // The keys pressed in turn, and the last press's decision.
    type Case = (&'static [(u16, bool)], Decision);
    let ids = [
        "kb:verbatim+alt+home",
        "kb:verbatim+leftwindows+x",
        "kb:verbatim+control+shift+x",
        "kb:verbatim+control+x",
        "kb:verbatim+shift+x",
    ];
    let alt_home = || masked("kb:alt+home+verbatim", Some((1, 2)));
    let cases: [Case; 7] = [
        (&[(ALT, false), (INSERT, true), (HOME, true)], alt_home()),
        (
            &[(RIGHT_ALT, true), (INSERT, true), (HOME, true)],
            alt_home(),
        ),
        (
            &[(LEFT_WINDOWS, true), (INSERT, true), (X, false)],
            masked("kb:leftwindows+verbatim+x", Some((1, 2))),
        ),
        (
            &[
                (LEFT_CONTROL, false),
                (LEFT_SHIFT, false),
                (INSERT, true),
                (X, false),
            ],
            masked("kb:control+shift+verbatim+x", Some((1, 2))),
        ),
        (
            &[(LEFT_CONTROL, false), (INSERT, true), (X, false)],
            masked("kb:control+verbatim+x", None),
        ),
        (
            &[(LEFT_SHIFT, false), (INSERT, true), (X, false)],
            masked("kb:shift+verbatim+x", None),
        ),
        (
            &[(ALT, false), (INSERT, true), (Z, false)],
            decided(
                Some(KeySpeechEffect::Cancel),
                passes(PressReport::TranslatedOrPassed),
                false,
            ),
        ),
    ];
    for (keys, last) in cases {
        let mut m = machine(DecisionConfig::default(), &ids);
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
    let mut m = machine(
        DecisionConfig::default(),
        &["kb:verbatim+leftalt", "kb:verbatim+alt+home"],
    );
    let cancel = Some(KeySpeechEffect::Cancel);
    let unmasked = |id| Act::Gesture {
        gesture: raised(id, 0),
        mask: None,
    };
    let decisions: Vec<Decision> = [(INSERT, true), (ALT, false), (HOME, true)]
        .into_iter()
        .map(|(vk, extended)| m.on_key(masking(HoldPermit::None, down(vk, extended), START)))
        .collect();
    assert_eq!(
        decisions,
        [
            decided(cancel, Act::Swallowed, true),
            decided(cancel, unmasked("kb:verbatim+leftalt"), true),
            decided(cancel, unmasked("kb:verbatim+alt+home"), false),
        ]
    );
    let mut m = machine(
        DecisionConfig::default(),
        &["kb:verbatim+leftcontrol", "kb:verbatim+control+shift+x"],
    );
    let decisions: Vec<Decision> = [
        (INSERT, true),
        (LEFT_CONTROL, false),
        (LEFT_SHIFT, false),
        (X, false),
    ]
    .into_iter()
    .map(|(vk, extended)| m.on_key(masking(HoldPermit::None, down(vk, extended), START)))
    .collect();
    // Shift alone after a gesture still pauses speech, as it does
    // everywhere.
    let shift = Act::Reaches {
        place: None,
        observed: None,
        typing: PressReport::Translated,
        toggle: None,
    };
    assert_eq!(
        decisions,
        [
            decided(cancel, Act::Swallowed, true),
            decided(cancel, unmasked("kb:verbatim+leftcontrol"), true),
            decided(Some(KeySpeechEffect::TogglePause), shift, true),
            decided(cancel, unmasked("kb:verbatim+control+shift+x"), false),
        ]
    );
}

/// Verbatim+Alt+Home held with auto-repeat: the repeat is masked too,
/// counted as a further press; while Core's view lets no key be held, or
/// for Verbatim's own key, a gesture gets no mask.
#[test]
fn auto_repeat_is_masked_and_no_mask_without_the_view_or_for_own_keys() {
    let mut m = machine(DecisionConfig::default(), &["kb:verbatim+alt+home"]);
    assert_eq!(
        presses(&mut m, &[(ALT, false), (INSERT, true), (HOME, true)]),
        [
            held_before(ALT),
            held_before(INSERT),
            masked("kb:alt+home+verbatim", Some((1, 2)))
        ]
    );
    let repeat = m.on_key(masking(HoldPermit::Defer, down(HOME, true), START + ms(33)));
    assert_eq!(
        repeat,
        decided(
            Some(KeySpeechEffect::Cancel),
            Act::Gesture {
                gesture: raised("kb:alt+home+verbatim", 1),
                mask: Some((3, 4))
            },
            false
        )
    );
    let mut m = machine(DecisionConfig::default(), &["kb:verbatim+alt+home"]);
    let alt = passes(PressReport::Translated);
    for (event, act) in [
        (down(ALT, false), alt),
        (down(INSERT, true), Act::Swallowed),
    ] {
        let decision = m.on_key(masking(HoldPermit::None, event, START));
        assert_eq!(decision, decided(Some(KeySpeechEffect::Cancel), act, true));
    }
    let unmasked = m.on_key(key(down(HOME, true), START));
    assert_eq!(
        unmasked,
        decided(
            Some(KeySpeechEffect::Cancel),
            Act::Gesture {
                gesture: raised("kb:alt+home+verbatim", 0),
                mask: None
            },
            false
        )
    );
    assert_eq!(
        m.on_key(key(up(HOME, true), START)),
        decided(None, Act::Swallowed, false)
    );
    let own =
        m.on_key(masking(HoldPermit::None, down(HOME, true), START + ms(600)).by(KeySource::Own));
    assert_eq!(
        own,
        decided(
            None,
            Act::Gesture {
                gesture: raised("kb:alt+home+verbatim", 0),
                mask: None
            },
            false
        )
    );
    assert!(!m.has_outstanding());
}
