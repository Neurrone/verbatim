//! The keys the plane presses for a client, with `verbatim_win32::keyboard`.
//! They go to whatever application has the keyboard focus.

use std::io;

use verbatim_input::combo::{KeyTransition, ParsedCombo};
use verbatim_input::extra::{FAULT_KEY, FAULT_TAG};
use verbatim_win32::keyboard::{KeyInput, send_all};

/// Presses each of `combos`, in order, with one `SendInput`, for
/// [`SendKeys`](crate::protocol::Request::SendKeys): all of a batch is parsed
/// before any of it is pressed.
///
/// # Errors
///
/// As [`send_all`].
pub(super) fn press(combos: &[ParsedCombo]) -> io::Result<()> {
    send_all(&inputs_of(combos))
}

/// What presses `combos`, in order.
fn inputs_of(combos: &[ParsedCombo]) -> Vec<KeyInput> {
    let transitions = combos.iter().flat_map(ParsedCombo::transitions);
    transitions
        .map(|KeyTransition { key, up }| KeyInput::key(key.vk, key.extended, up, 0))
        .collect()
}

/// Sends the keyboard hook's fault key, a press and its release of
/// [`FAULT_KEY`] tagged [`FAULT_TAG`], with one `SendInput`, for the
/// control protocol's `InjectFault { fault: PanicHook }`.
///
/// # Errors
///
/// As [`send_all`].
pub(super) fn press_fault_key() -> io::Result<()> {
    send_all(&fault_key())
}

/// The fault key's press and its release.
fn fault_key() -> [KeyInput; 2] {
    [false, true].map(|up| KeyInput::key(FAULT_KEY, None, up, FAULT_TAG))
}

#[cfg(test)]
mod tests {
    use verbatim_input::combo::parse_all;

    use super::{fault_key, inputs_of};

    /// Only the arrow of a key that the numpad has too is extended, and a client's
    /// keys carry no tag, as the fault key's press and release both do.
    #[test]
    fn a_key_goes_with_its_extended_flag_and_only_the_fault_key_with_a_tag() {
        let keys = ["downarrow", "numpad2", "tab"].map(str::to_owned);
        let shown = |input: &super::KeyInput| (input.vk, input.extended, input.up, input.extra);
        let pressed: Vec<_> = inputs_of(&parse_all(&keys).expect("three keys"))
            .iter()
            .map(shown)
            .collect();
        assert_eq!(
            pressed,
            [
                (0x28, true, false, 0),
                (0x28, true, true, 0),
                (0x28, false, false, 0),
                (0x28, false, true, 0),
                (0x09, false, false, 0),
                (0x09, false, true, 0),
            ]
        );
        assert_eq!(
            fault_key().each_ref().map(shown),
            [
                (0x07, false, false, 0x5642_4654),
                (0x07, false, true, 0x5642_4654)
            ]
        );
    }
}
