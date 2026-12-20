//! Parsing and synthesis for [`crate::protocol::Request::SendKeys`].
//!
//! Parsing is pure (no I/O, no injection) so it can be exhaustively unit
//! tested; [`parse_all`] validates every entry in a batch before
//! [`inject`] is ever called, so a batch containing one unknown key name
//! injects nothing at all.

use std::io;

use verbatim_input::keys::{KeyName, vk_from_name};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
};

/// Modifier names recognized in the all-but-last position of a plus-joined
/// `SendKeys` entry such as `shift+tab`. These are exactly the names
/// [`verbatim_input::keys::vk_from_name`] also resolves, so parsing only
/// needs to check membership before resolving the virtual key. The last
/// three are screen-reader modifiers, held to press an NVDA key such as
/// `insert+t` when the agent drives NVDA.
const MODIFIER_NAMES: &[&str] = &[
    "control",
    "shift",
    "alt",
    "leftwindows",
    "rightwindows",
    "insert",
    "numpadinsert",
    "capslock",
];

/// One parsed `SendKeys` entry: zero or more modifiers held down for the
/// duration of one key press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCombo {
    /// Modifiers, in the order they were written; pressed down in this
    /// order and released in reverse.
    pub modifiers: Vec<KeyName>,
    /// The key pressed while the modifiers are held.
    pub key: KeyName,
}

/// The `SendKeys` entry that presses the keyboard gesture `identifier`:
/// its keys, with the Verbatim modifier pressed as Insert, a Verbatim
/// modifier by default and NVDA's: `kb:verbatim+v` as `insert+v`, and
/// `kb:numpad8` as `numpad8`.
///
/// # Errors
///
/// Returns a human-readable message when `identifier` is not a keyboard
/// gesture.
pub fn gesture_keys(identifier: &str) -> Result<String, String> {
    let keys = identifier
        .strip_prefix("kb:")
        .ok_or_else(|| format!("only a keyboard gesture can be pressed, not {identifier}"))?;
    Ok(keys
        .split('+')
        .map(|key| if key == "verbatim" { "insert" } else { key })
        .collect::<Vec<_>>()
        .join("+"))
}

/// Parses one plus-joined entry such as `shift+tab` or a bare `enter`.
///
/// # Errors
///
/// Returns a human-readable message when a modifier position holds a name
/// outside [`MODIFIER_NAMES`], or when any name fails to resolve via
/// [`vk_from_name`].
pub fn parse_combo(entry: &str) -> Result<ParsedCombo, String> {
    let parts: Vec<&str> = entry.split('+').collect();
    let Some((key_name, modifier_names)) = parts.split_last() else {
        return Err(format!("empty key combination: {entry:?}"));
    };
    if key_name.is_empty() {
        return Err(format!("empty key name in combination: {entry:?}"));
    }
    let mut modifiers = Vec::with_capacity(modifier_names.len());
    for name in modifier_names {
        if !MODIFIER_NAMES.contains(name) {
            return Err(format!("not a recognized modifier name: {name:?}"));
        }
        let resolved =
            vk_from_name(name).ok_or_else(|| format!("unknown modifier name: {name:?}"))?;
        modifiers.push(resolved);
    }
    let key = vk_from_name(key_name).ok_or_else(|| format!("unknown key name: {key_name:?}"))?;
    Ok(ParsedCombo { modifiers, key })
}

/// Parses every entry, gated: any unknown name in any entry fails the whole
/// batch before [`inject`] is ever called, so a bad entry injects nothing.
///
/// # Errors
///
/// Returns the first parse error encountered, in entry order.
pub fn parse_all(keys: &[String]) -> Result<Vec<ParsedCombo>, String> {
    keys.iter().map(|entry| parse_combo(entry)).collect()
}

/// Parses the name of one key to press down, or release, on its own, such
/// as `control` held while other keys are sent: any name
/// [`vk_from_name`] resolves.
///
/// # Errors
///
/// Returns a human-readable message when the name does not resolve, or is
/// a plus-joined combination.
pub fn parse_key(name: &str) -> Result<KeyName, String> {
    if name.contains('+') {
        return Err(format!(
            "one key is pressed or released at a time, not a combination: {name:?}"
        ));
    }
    vk_from_name(name).ok_or_else(|| format!("unknown key name: {name:?}"))
}

/// Injects one transition of `key`, down or, with `up`, up, as a stroke
/// of its own: numbered `number` for the end-to-end harness, and marked as
/// the stroke's last event, when a number is given
/// ([`verbatim_input::harness`]), so Verbatim reports it handled once the
/// key's transition has been handed on.
///
/// # Errors
///
/// As [`inject`].
pub fn inject_transition(key: KeyName, up: bool, number: Option<u64>) -> io::Result<()> {
    let extra = number.map_or(0, |number| {
        usize::try_from(verbatim_input::harness::encode(number, true)).unwrap_or(0)
    });
    inject_inputs(&[keybd_input(key, up, extra)])
}

/// Sends the keyboard hook's fault key, a press and its release of
/// [`verbatim_input::extra::FAULT_KEY`] tagged
/// [`verbatim_input::extra::FAULT_TAG`], with one `SendInput`, for the
/// control protocol's `InjectFault { fault: PanicHook }`.
///
/// # Errors
///
/// As [`inject`].
pub fn inject_fault_key() -> io::Result<()> {
    let key = KeyName {
        vk: verbatim_input::extra::FAULT_KEY,
        extended: None,
    };
    let tag = verbatim_input::extra::FAULT_TAG;
    inject_inputs(&[keybd_input(key, false, tag), keybd_input(key, true, tag)])
}

/// Builds one `KEYBDINPUT` [`INPUT`] for a virtual key transition, with
/// `extra` as its extra information.
fn keybd_input(key: KeyName, key_up: bool, extra: usize) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if key.extended == Some(true) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if key_up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key.vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: extra,
            },
        },
    }
}

/// Synthesizes real OS keyboard input for every parsed combo, in order:
/// modifier-downs, key-down, key-up, modifier-ups (reverse order).
///
/// # Errors
///
/// Returns an I/O error if `SendInput` reports it injected fewer events
/// than requested (the OS blocked injection, e.g. a secure desktop is
/// active).
///
/// # Panics
///
/// Never in practice: only if the size of `INPUT` did not fit in an `i32`.
///
/// # Safety-adjacent notes
///
/// This calls the Win32 `SendInput` API, which affects whatever
/// application currently has keyboard focus system-wide; callers must have
/// already validated every key name via [`parse_all`] before calling this,
/// per the crate's "reject before injecting anything" contract.
pub fn inject(combos: &[ParsedCombo]) -> io::Result<()> {
    inject_inputs(&build(combos, None))
}

/// [`inject`], numbering each combo for the end-to-end harness
/// ([`verbatim_input::harness`]): the first combo is `first`, the next
/// `first + 1`, and so on, each of its key events carrying its number and
/// its last event marked as the last. Returns the last combo's number, or
/// `first - 1` when `combos` is empty.
///
/// # Errors
///
/// As [`inject`], and when the numbers would pass `u64`'s range, before
/// anything is injected.
pub fn inject_numbered(combos: &[ParsedCombo], first: u64) -> io::Result<u64> {
    let last = u64::try_from(combos.len())
        .ok()
        .and_then(|count| first.checked_add(count))
        .and_then(|next| next.checked_sub(1))
        .ok_or_else(|| {
            io::Error::other(format!(
                "{} combos cannot be numbered from {first}",
                combos.len()
            ))
        })?;
    inject_inputs(&build(combos, Some(first)))?;
    Ok(last)
}

/// The key events for `combos`, numbered from `first` when given.
fn build(combos: &[ParsedCombo], first: Option<u64>) -> Vec<INPUT> {
    let mut inputs = Vec::new();
    for (index, combo) in combos.iter().enumerate() {
        let extra = |last: bool| {
            first.map_or(0, |first| {
                // Within `inject_numbered`'s checked range.
                let number = first.saturating_add(u64::try_from(index).unwrap_or(u64::MAX));
                usize::try_from(verbatim_input::harness::encode(number, last)).unwrap_or(0)
            })
        };
        for modifier in &combo.modifiers {
            inputs.push(keybd_input(*modifier, false, extra(false)));
        }
        inputs.push(keybd_input(combo.key, false, extra(false)));
        inputs.push(keybd_input(
            combo.key,
            true,
            extra(combo.modifiers.is_empty()),
        ));
        let count = combo.modifiers.len();
        for (position, modifier) in combo.modifiers.iter().rev().enumerate() {
            inputs.push(keybd_input(
                *modifier,
                true,
                extra(position.saturating_add(1) == count),
            ));
        }
    }
    inputs
}

/// Injects `inputs` with one `SendInput` call.
fn inject_inputs(inputs: &[INPUT]) -> io::Result<()> {
    if inputs.is_empty() {
        return Ok(());
    }
    let input_size = i32::try_from(std::mem::size_of::<INPUT>()).map_err(io::Error::other)?;
    // SAFETY: `inputs` is a valid, live slice of properly initialized
    // `INPUT` values for the duration of this call; `SendInput` does not
    // retain the pointer afterward.
    let sent = unsafe { SendInput(inputs, input_size) };
    if usize::try_from(sent).ok() != Some(inputs.len()) {
        return Err(io::Error::other(format!(
            "SendInput injected {sent} of {} events",
            inputs.len()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The combination of `modifiers`, in order, and `key`, each resolved by
    /// its name.
    fn combo(modifiers: &[&str], key: &str) -> ParsedCombo {
        ParsedCombo {
            modifiers: modifiers
                .iter()
                .map(|name| vk_from_name(name).expect("a key name"))
                .collect(),
            key: vk_from_name(key).expect("a key name"),
        }
    }

    #[test]
    fn a_gesture_is_pressed_with_the_verbatim_modifier_as_insert() {
        assert_eq!(gesture_keys("kb:verbatim+v").as_deref(), Ok("insert+v"));
        assert_eq!(
            gesture_keys("kb:verbatim+shift+f9").as_deref(),
            Ok("insert+shift+f9")
        );
        assert_eq!(gesture_keys("kb:numpad8").as_deref(), Ok("numpad8"));
        assert_eq!(
            gesture_keys("br:routing"),
            Err("only a keyboard gesture can be pressed, not br:routing".to_owned())
        );
    }

    /// Each entry's parse: a bare key, modifiers in their order, the screen
    /// readers' modifiers, and each way an entry is refused, naming the
    /// part refused.
    #[test]
    fn a_combination_is_parsed_into_its_modifiers_in_order_and_its_key() {
        let unknown = || Err("unknown key name: \"hyperspace\"".to_owned());
        let rows: [(&str, Result<ParsedCombo, String>); 11] = [
            ("enter", Ok(combo(&[], "enter"))),
            ("shift+tab", Ok(combo(&["shift"], "tab"))),
            (
                "control+alt+delete",
                Ok(combo(&["control", "alt"], "delete")),
            ),
            ("insert+t", Ok(combo(&["insert"], "t"))),
            ("capslock+t", Ok(combo(&["capslock"], "t"))),
            (
                "numpadinsert+numpad5",
                Ok(combo(&["numpadinsert"], "numpad5")),
            ),
            ("hyperspace", unknown()),
            ("shift+hyperspace", unknown()),
            // "tab" is a real key name but never a valid modifier position.
            (
                "tab+enter",
                Err("not a recognized modifier name: \"tab\"".to_owned()),
            ),
            ("", Err("empty key name in combination: \"\"".to_owned())),
            (
                "shift+",
                Err("empty key name in combination: \"shift+\"".to_owned()),
            ),
        ];
        for (entry, expected) in rows {
            assert_eq!(parse_combo(entry), expected, "{entry:?}");
        }
    }

    /// A batch resolves every entry in order, or is refused whole for one
    /// bad entry; a key to hold is one key by its name.
    #[test]
    fn a_batch_parses_whole_or_not_at_all_and_a_held_key_is_one_key() {
        let keys = |entries: &[&str]| -> Vec<String> {
            entries.iter().map(|entry| (*entry).to_owned()).collect()
        };
        assert_eq!(
            parse_all(&keys(&["downarrow", "shift+tab"])),
            Ok(vec![combo(&[], "downarrow"), combo(&["shift"], "tab")])
        );
        assert_eq!(
            parse_all(&keys(&["enter", "hyperspace"])),
            Err("unknown key name: \"hyperspace\"".to_owned())
        );
        assert_eq!(parse_key("control"), Ok(vk_from_name("control").unwrap()));
        assert_eq!(
            parse_key("control+tab"),
            Err(
                "one key is pressed or released at a time, not a combination: \"control+tab\""
                    .to_owned()
            )
        );
        assert_eq!(
            parse_key("hyperspace"),
            Err("unknown key name: \"hyperspace\"".to_owned())
        );
    }
}
