// Ported from NVDA's source/keyboardHandler.py, KeyboardInputGesture.send.
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Cyrille Bougot,
// Leonard de Ruijter
// Used under the GNU General Public License, version 2 or later.

//! The stroke sender: the keys Core's unsent keys name, sent with one
//! `SendInput`. The shell keeps no line of its own: the hook reports a held
//! caret key with its stroke and every transition it deferred behind one,
//! Core keeps them among its unsent keys and names what goes, in order, as
//! `Effect::SendKeys`, which is sent here, each input carrying its place
//! among the hook's unsent keys (`passed_on_info`) so the hook lets it
//! through and knows it has gone.
//!
//! At exit, once the hook is stopped, Core names the keys whose last
//! unsent transition is a release (`Effect::ReleaseAtExit`); each that
//! Windows still has down is released, so that no key is left down.
//!
//! A held key is sent as NVDA's `KeyboardInputGesture.send`
//! (`nvda/source/keyboardHandler.py` 775 to 815) sends a gesture: the key
//! released first if Windows still has it down, the gesture's modifiers not
//! already down pressed before it and released after. A later transition
//! waits behind a held key, so its modifiers are as they were when it was
//! pressed and are not sent, unless Windows no longer has one down, as when
//! its release passed around a stuck Core or after the hook could no longer
//! hold keys (`key-holding.md`, "The shell").

use verbatim_input::extra::passed_on_info;
use verbatim_model::stroke::{HeldStroke, Modifier, SentTransition, Stroke};
use verbatim_win32::keyboard::KeyInput;

/// The inputs that send `transitions`, in order, `down` saying whether
/// Windows has a key down before any of them is sent: each held stroke as
/// NVDA's gesture send sends it, each deferred transition as it is,
/// carrying its own place.
pub(crate) fn inputs_of(
    transitions: &[SentTransition],
    down: &impl Fn(u16) -> bool,
) -> Vec<KeyInput> {
    let mut inputs = Vec::new();
    for transition in transitions {
        match transition {
            SentTransition::Held(held) => held_inputs(held, down, &mut inputs),
            SentTransition::Deferred { stroke, pressed } => {
                inputs.push(key(*stroke, !*pressed, stroke.sequence));
            }
        }
    }
    inputs
}

/// The releases of the keys of `strokes` that `down` says Windows still
/// has down, in order.
pub(crate) fn releases_at_exit(strokes: &[Stroke], down: &impl Fn(u16) -> bool) -> Vec<KeyInput> {
    still_down(strokes, down)
        .map(|stroke| key(stroke, true, stroke.sequence))
        .collect()
}

/// The strokes of `strokes` that `down` says Windows has down, in order.
fn still_down(strokes: &[Stroke], down: &impl Fn(u16) -> bool) -> impl Iterator<Item = Stroke> {
    strokes
        .iter()
        .copied()
        .filter(move |stroke| !stroke.is_unicode() && down(stroke.vk))
}

/// A modifier's virtual-key code.
const fn modifier_vk(modifier: Modifier) -> u16 {
    match modifier {
        Modifier::Shift => 0x10,
        Modifier::Control => 0x11,
        Modifier::Alt => 0x12,
    }
}

/// A modifier's left and right keys, as the hook names them.
const fn modifier_keys(modifier: Modifier) -> [u16; 2] {
    match modifier {
        Modifier::Shift => [0xA0, 0xA1],
        Modifier::Control => [0xA2, 0xA3],
        Modifier::Alt => [0xA4, 0xA5],
    }
}

/// Whether either key of `modifier` is down once `ahead` is sent: as the
/// key's last input there leaves it, or, with none there, as `down` says
/// Windows has it now.
fn modifier_down(modifier: Modifier, ahead: &[KeyInput], down: &impl Fn(u16) -> bool) -> bool {
    modifier_keys(modifier).into_iter().any(|vk| {
        let last = ahead.iter().rev().find(|input| input.vk == vk);
        last.map_or_else(|| down(vk), |input| !input.up)
    })
}

/// A keyboard input for `stroke`, a release when `up`, carrying place
/// `place` (0, which names no unsent key, for the inputs sent around a
/// held key).
fn key(stroke: Stroke, up: bool, place: u32) -> KeyInput {
    let unicode = stroke.is_unicode();
    KeyInput {
        vk: if unicode { 0 } else { stroke.vk },
        scan: u16::try_from(stroke.scan_code).unwrap_or(0),
        extended: stroke.extended,
        unicode,
        up,
        extra: passed_on_info(place),
    }
}

/// A modifier key's stroke, with no scan code.
const fn modifier(vk: u16) -> Stroke {
    Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence: 0,
    }
}

/// Adds the inputs that send a held key to `inputs`, as NVDA's gesture
/// send does: the key released first if `down` says Windows still has it
/// down, its modifiers that are not down once `inputs` are sent pressed
/// before it and released last. Only the last input carries the key's
/// place, so the hook takes the key as gone only once all of it has come
/// through; every other carries place 0.
fn held_inputs(held: &HeldStroke, down: &impl Fn(u16) -> bool, inputs: &mut Vec<KeyInput>) {
    let stroke = held.stroke;
    let modifiers: Vec<u16> = held
        .modifiers
        .iter()
        .filter(|&&modifier| !modifier_down(modifier, inputs, down))
        .map(|&modifier| modifier_vk(modifier))
        .collect();
    // Each transition as a stroke and whether it is a release.
    let mut transitions = Vec::new();
    if down(stroke.vk) {
        transitions.push((stroke, true));
    }
    transitions.extend(modifiers.iter().map(|&vk| (modifier(vk), false)));
    transitions.push((stroke, false));
    transitions.push((stroke, true));
    transitions.extend(modifiers.iter().rev().map(|&vk| (modifier(vk), true)));
    let last = transitions.len().saturating_sub(1);
    inputs.extend(
        transitions
            .into_iter()
            .enumerate()
            .map(|(at, (sent, up))| key(sent, up, if at == last { stroke.sequence } else { 0 })),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: u16 = 0x28;
    const RIGHT: u16 = 0x27;
    const LEFT: u16 = 0x25;
    const CONTROL: u16 = 0x11;
    const LEFT_CONTROL: u16 = 0xA2;
    const RIGHT_CONTROL: u16 = 0xA3;

    fn stroke(vk: u16, sequence: u32) -> Stroke {
        Stroke {
            vk,
            scan_code: 0,
            extended: false,
            sequence,
        }
    }

    /// The input of `vk`, a release when `up`, carrying `place`.
    fn input(vk: u16, up: bool, place: u32) -> KeyInput {
        KeyInput {
            vk,
            scan: 0,
            extended: false,
            unicode: false,
            up,
            extra: passed_on_info(place),
        }
    }

    /// A held `stroke` of a gesture with `modifiers`.
    fn held(stroke: Stroke, modifiers: &[Modifier]) -> SentTransition {
        SentTransition::Held(HeldStroke {
            stroke,
            modifiers: modifiers.to_vec(),
        })
    }

    /// `stroke`'s press or release, deferred behind a held key.
    fn deferred(stroke: Stroke, pressed: bool) -> SentTransition {
        SentTransition::Deferred { stroke, pressed }
    }

    /// Of the keys Core names at exit, a held key whose press reached
    /// Windows before it was held, its release swallowed with the held
    /// press, is still down and is released; one whose press never reached
    /// Windows is not down, and is not released; a character typed as
    /// Unicode leaves no key down.
    #[test]
    fn of_the_keys_core_names_at_exit_only_those_windows_has_down_are_released() {
        let named = [
            stroke(RIGHT, 1),
            stroke(DOWN, 2),
            stroke(verbatim_model::stroke::VK_PACKET, 3),
        ];
        let down = |vk| vk == RIGHT || vk == verbatim_model::stroke::VK_PACKET;
        assert_eq!(
            still_down(&named, &down).collect::<Vec<_>>(),
            [stroke(RIGHT, 1)]
        );
        assert_eq!(releases_at_exit(&named, &down), [input(RIGHT, true, 1)]);
    }

    /// A held Down that Windows still has down, its gesture's Control not
    /// down, is released first, then sent inside Control's press and
    /// release; only the last input carries the held key's place.
    #[test]
    fn a_held_key_is_sent_as_its_gesture_with_its_place_on_the_last_input() {
        let held = held(stroke(DOWN, 7), &[Modifier::Control]);
        let down = |vk| vk == DOWN;
        assert_eq!(
            inputs_of(&[held], &down),
            [
                input(DOWN, true, 0),
                input(CONTROL, false, 0),
                input(DOWN, false, 0),
                input(DOWN, true, 0),
                input(CONTROL, true, 7),
            ]
        );
    }

    /// A held key with nothing down is its press and release, the release
    /// carrying its place; a modifier already down is not sent.
    #[test]
    fn a_held_key_sends_no_modifier_already_down() {
        let held = held(stroke(DOWN, 3), &[Modifier::Control]);
        let down = |vk| vk == CONTROL || vk == LEFT_CONTROL;
        assert_eq!(
            inputs_of(&[held], &down),
            [input(DOWN, false, 0), input(DOWN, true, 3)]
        );
    }

    /// Deferred transitions each carry their own place, in order, after
    /// the held key ahead of them; a Unicode character is sent as one.
    #[test]
    fn deferred_transitions_each_carry_their_own_place_in_order() {
        let typed = Stroke {
            vk: verbatim_model::stroke::VK_PACKET,
            scan_code: 0x41,
            extended: false,
            sequence: 4,
        };
        let sent = [
            held(stroke(DOWN, 1), &[]),
            deferred(stroke(CONTROL, 2), true),
            deferred(stroke(CONTROL, 3), false),
            deferred(typed, true),
        ];
        let unicode = KeyInput {
            vk: 0,
            scan: 0x41,
            unicode: true,
            ..input(0, false, 4)
        };
        assert_eq!(
            inputs_of(&sent, &|_| false),
            [
                input(DOWN, false, 0),
                input(DOWN, true, 1),
                input(CONTROL, false, 2),
                input(CONTROL, true, 3),
                unicode,
            ]
        );
    }

    /// Control pressed behind a held Left, then Control+Right held, all sent
    /// at once: Control's own press, ahead of Right in the batch, has it
    /// down, so it is not pressed again, nor released while the user holds
    /// it.
    #[test]
    fn a_modifier_pressed_ahead_in_the_batch_is_down() {
        let sent = [
            held(stroke(LEFT, 1), &[]),
            deferred(stroke(LEFT_CONTROL, 2), true),
            held(stroke(RIGHT, 3), &[Modifier::Control]),
        ];
        assert_eq!(
            inputs_of(&sent, &|_| false),
            [
                input(LEFT, false, 0),
                input(LEFT, true, 1),
                input(LEFT_CONTROL, false, 2),
                input(RIGHT, false, 0),
                input(RIGHT, true, 3),
            ]
        );
    }

    /// Both Controls are down when Left is held; the left one's release
    /// waits behind it, Control+Right is held, and the right one's release
    /// goes around a stuck Core. The left one, which Windows has down until
    /// the batch is sent, is up by Right's turn, so Control is pressed
    /// around it.
    #[test]
    fn a_modifier_released_ahead_in_the_batch_is_not_down() {
        let sent = [
            held(stroke(LEFT, 1), &[Modifier::Control]),
            deferred(stroke(LEFT_CONTROL, 2), false),
            held(stroke(RIGHT, 3), &[Modifier::Control]),
        ];
        let down = |vk| vk == CONTROL || vk == LEFT_CONTROL;
        assert_eq!(
            inputs_of(&sent, &down),
            [
                input(LEFT, false, 0),
                input(LEFT, true, 1),
                input(LEFT_CONTROL, true, 2),
                input(CONTROL, false, 0),
                input(RIGHT, false, 0),
                input(RIGHT, true, 0),
                input(CONTROL, true, 3),
            ]
        );
    }

    /// A right modifier counts as its modifier, though the left one is
    /// released ahead in the batch.
    #[test]
    fn a_right_modifier_down_counts() {
        let sent = [
            held(stroke(LEFT, 1), &[Modifier::Control]),
            deferred(stroke(LEFT_CONTROL, 2), false),
            held(stroke(RIGHT, 3), &[Modifier::Control]),
        ];
        let down = |vk| [CONTROL, LEFT_CONTROL, RIGHT_CONTROL].contains(&vk);
        assert_eq!(
            inputs_of(&sent, &down),
            [
                input(LEFT, false, 0),
                input(LEFT, true, 1),
                input(LEFT_CONTROL, true, 2),
                input(RIGHT, false, 0),
                input(RIGHT, true, 3),
            ]
        );
    }
}
