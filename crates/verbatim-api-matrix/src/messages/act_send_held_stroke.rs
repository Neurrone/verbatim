//! `act SendHeldStroke`: the keys Core sends in a held caret key's place, sent
//! by its shell with one `SendInput`, to a window of the test's own in front.

use verbatim_live::core_shell::Shell;
use verbatim_model::stroke::{HeldStroke, Modifier, SentTransition, Stroke};
use verbatim_windows_calls::api::Injected;
use verbatim_windows_calls::api::others::ShellApi as _;

use crate::common::{KeyMoved, OwnWindow, bring_to_front};

/// `VK_CONTROL`.
const CONTROL: u16 = 0x11;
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
/// pressed and released.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn effect() {
    let own = OwnWindow::show_in_front();
    let sent = Shell.send_keys(&held_then_end()).expect("a live call");
    assert_eq!(sent, Injected::All(6));
    assert_eq!(own.keys(6), given());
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
    let sent = Shell.send_keys(&held_then_end()).expect("a live call");
    assert_eq!(sent, Injected::All(6));
    assert_eq!(next.keys(6), given());
}
