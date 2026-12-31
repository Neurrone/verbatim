//! `act SendHeldStroke`: the keys Core sends in a held caret key's place, sent
//! by its shell with one `SendInput`, to a window of the test's own in front.

use verbatim_live::core_shell::acts;
use verbatim_model::stroke::{HeldStroke, Modifier, SentTransition, Stroke};
use verbatim_recording::recorder::unrecorded;
use verbatim_windows_calls::api::Injected;
use verbatim_windows_calls::api::others::ShellApi as _;

use crate::common::{KeyMoved, OwnWindow, bring_to_front};

/// `VK_CONTROL`.
const CONTROL: u16 = 0x11;
/// `VK_LCONTROL`.
const LEFT_CONTROL: u16 = 0xA2;
/// `VK_RCONTROL`.
const RIGHT_CONTROL: u16 = 0xA3;
/// `VK_END`.
const END: u16 = 0x23;
/// `VK_DOWN`.
const DOWN: u16 = 0x28;

/// The stroke of the key `vk`, the hook's unsent key `sequence`.
const fn stroke(vk: u16, sequence: u32) -> Stroke {
    Stroke {
        vk,
        scan_code: 0,
        extended: true,
        sequence,
    }
}

/// Control and Down Arrow held, with End pressed and released behind it.
fn held_then_end() -> Vec<SentTransition> {
    let end = |pressed, sequence| SentTransition::Deferred {
        stroke: stroke(END, sequence),
        pressed,
    };
    vec![
        SentTransition::Held(HeldStroke {
            stroke: stroke(DOWN, 1),
            modifiers: vec![Modifier::Control],
        }),
        end(true, 2),
        end(false, 3),
    ]
}

/// What a window in front is given of them: each key pressed and released
/// once, the modifier around its key.
fn given() -> [KeyMoved; 6] {
    let [control, end, down] = [CONTROL, END, DOWN].map(usize::from);
    [
        KeyMoved::Pressed(control),
        KeyMoved::Pressed(down),
        KeyMoved::Released(down),
        KeyMoved::Released(control),
        KeyMoved::Pressed(end),
        KeyMoved::Released(end),
    ]
}

/// Windows takes the keys, and the window in front is given each once,
/// pressed and released, and none again of a modifier the user holds.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn effect() {
    let own = OwnWindow::show_in_front();
    let sent = acts(unrecorded())
        .send_keys(&held_then_end())
        .expect("a live call");
    assert_eq!(sent, Injected::All(6));
    assert_eq!(own.keys(6), given());
    a_modifier_already_down_is_left_down(&own);
}

/// The window the keys were held for has closed: Windows takes them all the
/// same, and the window in front by then is given them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let next = OwnWindow::show_in_front();
    let own = OwnWindow::show();
    bring_to_front(own.window());
    drop(own);
    bring_to_front(next.window());
    let sent = acts(unrecorded())
        .send_keys(&held_then_end())
        .expect("a live call");
    assert_eq!(sent, Injected::All(6));
    assert_eq!(next.keys(6), given());
}

/// The stroke of the Control key `vk`, of which only the right one is an
/// extended key.
const fn control_stroke(vk: u16) -> Stroke {
    Stroke {
        extended: vk == RIGHT_CONTROL,
        ..stroke(vk, 1)
    }
}

/// Releases both Controls when dropped, so that a failed test leaves
/// neither down for the next.
struct ReleasesControls;

impl Drop for ReleasesControls {
    fn drop(&mut self) {
        let releases = [LEFT_CONTROL, RIGHT_CONTROL].map(control_stroke);
        // Those still down are released, whatever the test came to.
        let _ = acts(unrecorded()).release_at_exit(&releases.to_vec());
    }
}

/// Holds, by the keys `own`, in front, is given, that a Control Windows
/// already has down is not pressed again around a held Control and Down
/// Arrow, nor released after it: one whose press the send just before passed
/// on, left or right, and one whose press is ahead in the same send. Once its
/// release is ahead in the same send, it is pressed.
fn a_modifier_already_down_is_left_down(own: &OwnWindow) {
    let _controls = ReleasesControls;
    let control = |vk, pressed| SentTransition::Deferred {
        stroke: control_stroke(vk),
        pressed,
    };
    let down = || {
        SentTransition::Held(HeldStroke {
            stroke: stroke(DOWN, 2),
            modifiers: vec![Modifier::Control],
        })
    };
    let given = |sent: Vec<SentTransition>, inputs: u32| {
        let taken = acts(unrecorded()).send_keys(&sent).expect("a live call");
        assert_eq!(taken, Injected::All(inputs));
        own.keys(usize::try_from(inputs).expect("a few keys"))
    };
    let [control_key, down_key] = [CONTROL, DOWN].map(usize::from);
    let pressed = KeyMoved::Pressed(control_key);
    let released = KeyMoved::Released(control_key);
    let moved = [KeyMoved::Pressed(down_key), KeyMoved::Released(down_key)];
    for side in [LEFT_CONTROL, RIGHT_CONTROL] {
        assert_eq!(given(vec![control(side, true)], 1), [pressed]);
        assert_eq!(given(vec![down()], 2), moved);
        assert_eq!(
            given(vec![control(side, false), down()], 5),
            [released, pressed, moved[0], moved[1], released]
        );
        assert_eq!(
            given(vec![control(side, true), down()], 3),
            [pressed, moved[0], moved[1]]
        );
        assert_eq!(given(vec![control(side, false)], 1), [released]);
    }
}
