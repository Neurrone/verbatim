//! `act ReleaseAtExit`: the releases Core sends as it exits, for the keys it
//! kept whose release will not reach it, sent by its shell with one
//! `SendInput`, to a window of the test's own in front.

use verbatim_live::core_shell::acts;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_recording::recorder::unrecorded;
use verbatim_windows_calls::api::Injected;
use verbatim_windows_calls::api::others::ShellApi as _;

use crate::common::{KeyMoved, OwnWindow, bring_to_front};

/// The End key.
const END: Stroke = Stroke {
    vk: 0x23,
    scan_code: 0,
    extended: true,
    sequence: 1,
};

/// The End key held down, released when dropped if the test did not get to
/// it, so that a failed test leaves no key down for the next.
struct Held;

impl Held {
    /// Presses the key, which `own`, the window in front, is given.
    fn press(own: &OwnWindow) -> Self {
        let press = SentTransition::Deferred {
            stroke: END,
            pressed: true,
        };
        let held = Self;
        let sent = acts(unrecorded())
            .send_keys(&vec![press])
            .expect("a live call");
        assert_eq!(sent, Injected::All(1));
        assert_eq!(own.keys(1), [KeyMoved::Pressed(usize::from(END.vk))]);
        held
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let release = SentTransition::Deferred {
                stroke: END,
                pressed: false,
            };
            // The test has already failed.
            let _ = acts(unrecorded()).send_keys(&vec![release]);
        }
    }
}

/// What Windows took of the key's release at Core's exit.
fn release() -> Injected {
    acts(unrecorded())
        .release_at_exit(&vec![END])
        .expect("a live call")
}

/// A key that is down is released once, and the window in front is given the
/// release; the same key, up by then, has nothing sent for it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn effect() {
    let own = OwnWindow::show_in_front();
    let _held = Held::press(&own);
    assert_eq!(release(), Injected::All(1));
    assert_eq!(own.keys(1), [KeyMoved::Released(usize::from(END.vk))]);
    assert_eq!(release(), Injected::All(0), "the key is up");
}

/// The window the key was pressed in has closed: Windows takes the release
/// all the same, and the window in front by then is given it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let next = OwnWindow::show_in_front();
    let own = OwnWindow::show();
    bring_to_front(own.window());
    let _held = Held::press(&own);
    drop(own);
    bring_to_front(next.window());
    assert_eq!(release(), Injected::All(1));
    assert_eq!(next.keys(1), [KeyMoved::Released(usize::from(END.vk))]);
}
