//! Key names, following NVDA's vocabulary (`docs/parity/input.md`, "Spoken vocabulary and key layouts"), each mapped to its virtual-key code as
//! Microsoft's Virtual-Key Codes reference documents it.
//!
//! One table serves both directions: gesture identifiers name keys the NVDA
//! way (`downarrow`, `pageup`, `numpadinsert`), and the control plane's key
//! injection parses the same names. All names are lowercase, matching
//! gesture-identifier normalization.

use verbatim_model::KeyPart;

/// The gesture-identifier name of the Verbatim modifier, NVDA's `nvda`. It
/// names no single virtual key: which physical keys act as the modifier is a
/// configuration choice (caps lock, insert, numpad insert), so this name
/// stands in for whichever one is held.
pub const VERBATIM_MODIFIER_NAME: KeyPart = KeyPart::new("verbatim");

/// A named key: virtual-key code plus how the extended-key flag must match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyName {
    /// Virtual-key code.
    pub vk: u16,
    /// Required extended flag; `None` matches either — the key has no twin
    /// that differs only in the flag.
    pub extended: Option<bool>,
}

/// Named keys, following NVDA. Letters and digits are handled procedurally
/// by [`vk_from_name`] and [`name_from_vk`], not listed here.
///
/// The bare numpad digits (`numpad0` through `numpad9`) are the non-extended
/// twins of the navigation cluster, exactly like `insert`/`numpadinsert` and
/// `delete`/`numpaddelete` above: with Num Lock off, the physical numpad key
/// reports the same virtual-key code as its navigation-cluster counterpart,
/// distinguished only by the extended flag being clear. `numpad5` has no
/// navigation-cluster counterpart (that physical key does nothing there) and
/// reports `VK_CLEAR` instead, so it carries no twin to disambiguate against
/// and needs no required extended flag. The four numpad operator keys
/// (`numpadminus`, `numpadplus`, `numpaddivide`, `numpadmultiply`) and
/// `period` are ordinary single-vk keys with no twin, following the same
/// `None` convention as `escape` or `tab` above.
const NAMED_KEYS: &[(KeyPart, u16, Option<bool>)] = &[
    (KeyPart::new("break"), 0x03, None),
    (KeyPart::new("backspace"), 0x08, None),
    (KeyPart::new("tab"), 0x09, None),
    (KeyPart::new("enter"), 0x0D, Some(false)),
    (KeyPart::new("numpadenter"), 0x0D, Some(true)),
    (KeyPart::new("shift"), 0x10, None),
    (KeyPart::new("control"), 0x11, None),
    (KeyPart::new("alt"), 0x12, None),
    (KeyPart::new("pause"), 0x13, None),
    (KeyPart::new("capslock"), 0x14, None),
    (KeyPart::new("escape"), 0x1B, None),
    (KeyPart::new("space"), 0x20, None),
    (KeyPart::new("pageup"), 0x21, Some(true)),
    (KeyPart::new("numpad9"), 0x21, Some(false)),
    (KeyPart::new("pagedown"), 0x22, Some(true)),
    (KeyPart::new("numpad3"), 0x22, Some(false)),
    (KeyPart::new("end"), 0x23, Some(true)),
    (KeyPart::new("numpad1"), 0x23, Some(false)),
    (KeyPart::new("home"), 0x24, Some(true)),
    (KeyPart::new("numpad7"), 0x24, Some(false)),
    (KeyPart::new("leftarrow"), 0x25, Some(true)),
    (KeyPart::new("numpad4"), 0x25, Some(false)),
    (KeyPart::new("uparrow"), 0x26, Some(true)),
    (KeyPart::new("numpad8"), 0x26, Some(false)),
    (KeyPart::new("rightarrow"), 0x27, Some(true)),
    (KeyPart::new("numpad6"), 0x27, Some(false)),
    (KeyPart::new("downarrow"), 0x28, Some(true)),
    (KeyPart::new("numpad2"), 0x28, Some(false)),
    (KeyPart::new("numpad5"), 0x0C, None),
    (KeyPart::new("printscreen"), 0x2C, None),
    (KeyPart::new("insert"), 0x2D, Some(true)),
    (KeyPart::new("numpadinsert"), 0x2D, Some(false)),
    (KeyPart::new("numpad0"), 0x2D, Some(false)),
    (KeyPart::new("delete"), 0x2E, Some(true)),
    (KeyPart::new("numpaddelete"), 0x2E, Some(false)),
    (KeyPart::new("leftwindows"), 0x5B, None),
    (KeyPart::new("rightwindows"), 0x5C, None),
    (KeyPart::new("applications"), 0x5D, None),
    (KeyPart::new("numpadmultiply"), 0x6A, None),
    (KeyPart::new("numpadplus"), 0x6B, None),
    (KeyPart::new("numpadminus"), 0x6D, None),
    (KeyPart::new("numpaddivide"), 0x6F, None),
    (KeyPart::new("period"), 0xBE, None),
    (KeyPart::new("f1"), 0x70, None),
    (KeyPart::new("f2"), 0x71, None),
    (KeyPart::new("f3"), 0x72, None),
    (KeyPart::new("f4"), 0x73, None),
    (KeyPart::new("f5"), 0x74, None),
    (KeyPart::new("f6"), 0x75, None),
    (KeyPart::new("f7"), 0x76, None),
    (KeyPart::new("f8"), 0x77, None),
    (KeyPart::new("f9"), 0x78, None),
    (KeyPart::new("f10"), 0x79, None),
    (KeyPart::new("f11"), 0x7A, None),
    (KeyPart::new("f12"), 0x7B, None),
    (KeyPart::new("numlock"), 0x90, None),
    (KeyPart::new("scrolllock"), 0x91, None),
    (KeyPart::new("leftshift"), 0xA0, None),
    (KeyPart::new("rightshift"), 0xA1, None),
    (KeyPart::new("leftcontrol"), 0xA2, None),
    (KeyPart::new("rightcontrol"), 0xA3, None),
    (KeyPart::new("leftalt"), 0xA4, None),
    (KeyPart::new("rightalt"), 0xA5, None),
    (KeyPart::new("plus"), 0xBB, None),
];

/// Resolves a lowercase key name to its virtual key.
///
/// Single letters and digits resolve procedurally (`a` through `z`, `0`
/// through `9`); everything else looks up the named table. Returns `None`
/// for names outside the vocabulary.
#[must_use]
pub fn vk_from_name(name: &str) -> Option<KeyName> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_lowercase() {
            return Some(KeyName {
                vk: u16::try_from(c.to_ascii_uppercase()).ok()?,
                extended: None,
            });
        }
        if c.is_ascii_digit() {
            return Some(KeyName {
                vk: u16::try_from(c).ok()?,
                extended: None,
            });
        }
    }
    NAMED_KEYS
        .iter()
        .find(|(key_name, _, _)| key_name.as_str() == name)
        .map(|&(_, vk, extended)| KeyName { vk, extended })
}

/// Names a virtual key with its extended flag, the reverse of
/// [`vk_from_name`]. Returns `None` for keys outside the vocabulary.
#[must_use]
pub fn name_from_vk(vk: u16, extended: bool) -> Option<KeyPart> {
    const LETTERS: [KeyPart; 26] = [
        KeyPart::new("a"),
        KeyPart::new("b"),
        KeyPart::new("c"),
        KeyPart::new("d"),
        KeyPart::new("e"),
        KeyPart::new("f"),
        KeyPart::new("g"),
        KeyPart::new("h"),
        KeyPart::new("i"),
        KeyPart::new("j"),
        KeyPart::new("k"),
        KeyPart::new("l"),
        KeyPart::new("m"),
        KeyPart::new("n"),
        KeyPart::new("o"),
        KeyPart::new("p"),
        KeyPart::new("q"),
        KeyPart::new("r"),
        KeyPart::new("s"),
        KeyPart::new("t"),
        KeyPart::new("u"),
        KeyPart::new("v"),
        KeyPart::new("w"),
        KeyPart::new("x"),
        KeyPart::new("y"),
        KeyPart::new("z"),
    ];
    const DIGITS: [KeyPart; 10] = [
        KeyPart::new("0"),
        KeyPart::new("1"),
        KeyPart::new("2"),
        KeyPart::new("3"),
        KeyPart::new("4"),
        KeyPart::new("5"),
        KeyPart::new("6"),
        KeyPart::new("7"),
        KeyPart::new("8"),
        KeyPart::new("9"),
    ];
    if let Some(&(name, _, _)) = NAMED_KEYS.iter().find(|&&(_, key_vk, key_extended)| {
        key_vk == vk && key_extended.unwrap_or(extended) == extended
    }) {
        return Some(name);
    }
    match vk {
        0x41..=0x5A => offset_into(&LETTERS, vk, 0x41),
        0x30..=0x39 => offset_into(&DIGITS, vk, 0x30),
        _ => None,
    }
}

/// The name `vk` takes in `names`, the run of names that starts at `first`.
fn offset_into(names: &[KeyPart], vk: u16, first: u16) -> Option<KeyPart> {
    let index = vk.checked_sub(first)?;
    names.get(usize::from(index)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_digits_resolve_procedurally() {
        assert_eq!(
            vk_from_name("v"),
            Some(KeyName {
                vk: 0x56,
                extended: None
            })
        );
        assert_eq!(
            vk_from_name("7"),
            Some(KeyName {
                vk: 0x37,
                extended: None
            })
        );
        assert_eq!(name_from_vk(0x56, false).map(KeyPart::as_str), Some("v"));
        assert_eq!(name_from_vk(0x37, false).map(KeyPart::as_str), Some("7"));
    }

    #[test]
    fn extended_flag_distinguishes_key_twins() {
        assert_eq!(
            vk_from_name("insert"),
            Some(KeyName {
                vk: 0x2D,
                extended: Some(true)
            })
        );
        assert_eq!(
            vk_from_name("numpadinsert"),
            Some(KeyName {
                vk: 0x2D,
                extended: Some(false)
            })
        );
        assert_eq!(
            name_from_vk(0x2D, true).map(KeyPart::as_str),
            Some("insert")
        );
        assert_eq!(
            name_from_vk(0x2D, false).map(KeyPart::as_str),
            Some("numpadinsert")
        );
    }

    #[test]
    fn every_named_key_round_trips() {
        // Every named key is named back as itself, except numpad 0, which
        // is the same key as numpad Insert and is named that way.
        for &(part, vk, extended) in NAMED_KEYS {
            let name = part.as_str();
            assert_eq!(vk_from_name(name), Some(KeyName { vk, extended }));
            let expected = if name == "numpad0" {
                "numpadinsert"
            } else {
                name
            };
            assert_eq!(
                name_from_vk(vk, extended.unwrap_or(false)).map(KeyPart::as_str),
                Some(expected),
                "{name}"
            );
        }
    }

    #[test]
    fn numpad_digits_share_vks_with_navigation_cluster_twins() {
        // With Num Lock off, the physical numpad digit reports the same vk as
        // its navigation-cluster counterpart, non-extended — the M3 desktop
        // layout's review-cursor keys.
        let cases = [
            ("numpad7", "home", 0x24),
            ("numpad8", "uparrow", 0x26),
            ("numpad9", "pageup", 0x21),
            ("numpad4", "leftarrow", 0x25),
            ("numpad6", "rightarrow", 0x27),
            ("numpad1", "end", 0x23),
            ("numpad2", "downarrow", 0x28),
            ("numpad3", "pagedown", 0x22),
            ("numpad0", "insert", 0x2D),
        ];
        for (numpad_name, nav_name, vk) in cases {
            assert_eq!(
                vk_from_name(numpad_name),
                Some(KeyName {
                    vk,
                    extended: Some(false)
                }),
                "{numpad_name} should be the non-extended twin of {nav_name}"
            );
            assert_eq!(
                vk_from_name(nav_name),
                Some(KeyName {
                    vk,
                    extended: Some(true)
                })
            );
        }
    }

    #[test]
    fn numpad5_has_no_navigation_cluster_twin() {
        // Numpad 5 with Num Lock off reports VK_CLEAR, which has no
        // navigation-cluster counterpart, so it needs no required extended
        // flag.
        assert_eq!(
            vk_from_name("numpad5"),
            Some(KeyName {
                vk: 0x0C,
                extended: None
            })
        );
        assert_eq!(
            name_from_vk(0x0C, false).map(KeyPart::as_str),
            Some("numpad5")
        );
    }

    #[test]
    fn numpad_operator_keys_resolve() {
        assert_eq!(
            vk_from_name("numpadminus"),
            Some(KeyName {
                vk: 0x6D,
                extended: None
            })
        );
        assert_eq!(
            vk_from_name("numpadplus"),
            Some(KeyName {
                vk: 0x6B,
                extended: None
            })
        );
        assert_eq!(
            vk_from_name("numpaddivide"),
            Some(KeyName {
                vk: 0x6F,
                extended: None
            })
        );
        assert_eq!(
            vk_from_name("numpadmultiply"),
            Some(KeyName {
                vk: 0x6A,
                extended: None
            })
        );
    }

    #[test]
    fn period_resolves() {
        assert_eq!(
            vk_from_name("period"),
            Some(KeyName {
                vk: 0xBE,
                extended: None
            })
        );
        assert_eq!(
            name_from_vk(0xBE, false).map(KeyPart::as_str),
            Some("period")
        );
    }

    #[test]
    fn numpad_enter_and_delete_already_present() {
        // Pinned so a future refactor cannot silently drop these M3-required
        // names; both existed before M3 and are re-checked here alongside
        // the new additions.
        assert_eq!(
            vk_from_name("numpadenter"),
            Some(KeyName {
                vk: 0x0D,
                extended: Some(true)
            })
        );
        assert_eq!(
            vk_from_name("numpaddelete"),
            Some(KeyName {
                vk: 0x2E,
                extended: Some(false)
            })
        );
    }

    #[test]
    fn unknown_names_are_rejected() {
        assert_eq!(vk_from_name("hyperspace"), None);
        assert_eq!(vk_from_name("A"), None, "names are lowercase only");
    }
}
