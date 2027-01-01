//! Key combinations by name, as a client writes them in the control protocol's
//! `SendKeys` and the test agent's: parsed here, and sent by the crate that
//! asked, with `verbatim_win32::keyboard`.

use crate::keys::{KeyName, vk_from_name};

/// Modifier names recognized in the all-but-last position of a plus-joined
/// `SendKeys` entry such as `shift+tab`. These are exactly the names
/// [`vk_from_name`] also resolves, so parsing only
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

/// One key pressed or released, as its sender gives it to Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyTransition {
    /// The key.
    pub key: KeyName,
    /// A release, or else a press.
    pub up: bool,
}

impl ParsedCombo {
    /// What presses it: the modifiers down, the key down and up, and the
    /// modifiers up in reverse.
    #[must_use]
    pub fn transitions(&self) -> Vec<KeyTransition> {
        let pressed = |key: &KeyName| KeyTransition {
            key: *key,
            up: false,
        };
        let released = |key: &KeyName| KeyTransition {
            key: *key,
            up: true,
        };
        let down = self.modifiers.iter().map(pressed);
        let key = [pressed(&self.key), released(&self.key)];
        let up = self.modifiers.iter().rev().map(released);
        down.chain(key).chain(up).collect()
    }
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
/// batch, so that its caller, which sends only what this returns, sends
/// nothing for a batch with a bad entry.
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

    /// The modifiers go down in the order written and up in reverse, around the
    /// key's press and release.
    #[test]
    fn a_combination_releases_its_modifiers_in_reverse_around_its_key() {
        let shown: Vec<(KeyName, bool)> = combo(&["control", "shift"], "tab")
            .transitions()
            .iter()
            .map(|transition| (transition.key, transition.up))
            .collect();
        let [control, shift, tab] = ["control", "shift", "tab"].map(|n| vk_from_name(n).unwrap());
        assert_eq!(
            shown,
            [
                (control, false),
                (shift, false),
                (tab, false),
                (tab, true),
                (shift, true),
                (control, true),
            ]
        );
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
