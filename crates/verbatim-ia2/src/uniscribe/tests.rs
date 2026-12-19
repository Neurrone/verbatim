//! Uniscribe's character spans against NVDA's own helper's.

use super::*;

/// Asserts the character span at every offset of `text`, up to one past
/// its end, as NVDA's own helper gives it for the same text: each table
/// here was taken from `calculateCharacterOffsets` in the
/// `nvdaHelperLocal.dll` of the pinned NVDA build (732d1ce2), called on
/// this machine's Uniscribe.
fn assert_characters(text: &str, characters: &[(usize, usize)]) {
    let text: Vec<u16> = text.encode_utf16().collect();
    let found: Vec<_> = (0..=text.len())
        .map(|at| character(&text, at).expect("Uniscribe breaks the text"))
        .collect();
    assert_eq!(found, characters, "characters");
}

/// One character span per code unit, and one past the end.
fn singles(length: usize) -> Vec<(usize, usize)> {
    (0..=length).map(|at| (at, at + 1)).collect()
}

#[test]
fn white_space_and_punctuation_are_a_character_each() {
    assert_characters("one two  three", &singles(14));
    assert_characters("a\tb\u{3000}c", &singles(5));
    assert_characters("a -- b", &singles(6));
    assert_characters("tset. has", &singles(9));
}

#[test]
fn a_character_is_from_one_character_stop_to_the_next() {
    // A surrogate pair and a letter with its accent are one character
    // each; a carriage return and its line feed are two.
    assert_characters(
        "a\u{1F600}e\u{301}\r\n",
        &[
            (0, 1),
            (1, 3),
            (1, 3),
            (3, 5),
            (3, 5),
            (5, 6),
            (6, 7),
            (7, 8),
        ],
    );
}

#[test]
fn a_thai_vowel_sign_joins_its_consonant() {
    // "สวัสดี", "ชาว" and "โลก", with the two letters NVDA appends.
    assert_characters(
        "\u{e2a}\u{e27}\u{e31}\u{e2a}\u{e14}\u{e35}\u{e0a}\u{e32}\u{e27}\u{e42}\u{e25}\u{e01}xx",
        &[
            vec![(0, 1), (1, 3), (1, 3), (3, 4), (4, 6), (4, 6)],
            (6..=14).map(|at| (at, at + 1)).collect(),
        ]
        .concat(),
    );
}

#[test]
fn character_breaks_answers_in_u32s() {
    let text: Vec<u16> = "one two  three".encode_utf16().collect();
    assert_eq!(character_breaks(&text, 5), Ok((5, 6)));
    assert_eq!(character_breaks(&text, 14), Ok((14, 15)));
}
