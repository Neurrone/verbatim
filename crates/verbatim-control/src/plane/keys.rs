//! The keys the plane presses for a client, with `verbatim_win32::keyboard`.
//! They go to whatever application has the keyboard focus.

use std::io;

use verbatim_input::combo::{KeyTransition, ParsedCombo};
use verbatim_input::extra::{FAULT_KEY, FAULT_TAG};
use verbatim_input::keys::KeyName;
use verbatim_win32::keyboard::{KeyInput, send_all};

/// Presses each of `combos`, in order, with one `SendInput`, for
/// [`SendKeys`](crate::protocol::Request::SendKeys): all of a batch is parsed
/// before any of it is pressed.
///
/// # Errors
///
/// As [`send_all`].
pub(super) fn press(combos: &[ParsedCombo]) -> io::Result<()> {
    let transitions = combos.iter().flat_map(ParsedCombo::transitions);
    let inputs: Vec<KeyInput> = transitions.map(|each| key_input(each, 0)).collect();
    send_all(&inputs)
}

/// Sends the keyboard hook's fault key, a press and its release of
/// [`FAULT_KEY`] tagged [`FAULT_TAG`], with one `SendInput`, for the
/// control protocol's `InjectFault { fault: PanicHook }`.
///
/// # Errors
///
/// As [`send_all`].
pub(super) fn press_fault_key() -> io::Result<()> {
    let key = KeyName {
        vk: FAULT_KEY,
        extended: None,
    };
    send_all(&[false, true].map(|up| key_input(KeyTransition { key, up }, FAULT_TAG)))
}

/// `transition` as Windows is given it, with `extra` as its extra information.
fn key_input(transition: KeyTransition, extra: usize) -> KeyInput {
    KeyInput {
        vk: transition.key.vk,
        scan: 0,
        extended: transition.key.extended == Some(true),
        unicode: false,
        up: transition.up,
        extra,
    }
}
