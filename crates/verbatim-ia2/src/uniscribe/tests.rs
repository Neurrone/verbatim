//! Uniscribe's spans against NVDA's own helper's.

use super::*;

/// Asserts the word and character spans at every offset of `text`, up
/// to one past its end, as NVDA's own helper gives them for the same
/// text: each table here was taken from `calculateWordOffsets` and
/// `calculateCharacterOffsets` in the `nvdaHelperLocal.dll` of the
/// pinned NVDA build (732d1ce2), called on this machine's Uniscribe.
fn assert_spans(text: &str, words: &[(usize, usize)], characters: &[(usize, usize)]) {
    let text: Vec<u16> = text.encode_utf16().collect();
    let found: Vec<_> = (0..=text.len())
        .map(|at| word(&text, at).expect("Uniscribe breaks the text"))
        .collect();
    assert_eq!(found, words, "words");
    let found: Vec<_> = (0..=text.len())
        .map(|at| character(&text, at).expect("Uniscribe breaks the text"))
        .collect();
    assert_eq!(found, characters, "characters");
}

/// One character span per code unit, and one past the end.
fn singles(length: usize) -> Vec<(usize, usize)> {
    (0..=length).map(|at| (at, at + 1)).collect()
}

/// `span` at each of `count` offsets.
fn times(span: (usize, usize), count: usize) -> Vec<(usize, usize)> {
    vec![span; count]
}

#[test]
fn a_word_takes_the_white_space_after_it() {
    let words = [times((0, 4), 4), times((4, 9), 5), times((9, 14), 5)].concat();
    assert_spans(
        "one two  three",
        &[words, vec![(14, 15)]].concat(),
        &singles(14),
    );
    // A tab and an ideographic space are white space too.
    assert_spans(
        "a\tb\u{3000}c",
        &[(0, 2), (0, 2), (2, 4), (2, 4), (4, 5), (5, 6)],
        &singles(5),
    );
}

#[test]
fn a_run_of_one_punctuation_mark_is_one_word() {
    assert_spans("*", &[(0, 1), (1, 2)], &singles(1));
    assert_spans("**", &[(0, 2), (0, 2), (2, 3)], &singles(2));
    assert_spans(
        "****",
        &[(0, 4), (0, 4), (0, 4), (0, 4), (4, 5)],
        &singles(4),
    );
    assert_spans("...", &[(0, 3), (0, 3), (0, 3), (3, 4)], &singles(3));
    assert_spans(
        "\u{25cf}\u{25cf}\u{25cf}",
        &[(0, 3), (0, 3), (0, 3), (3, 4)],
        &singles(3),
    );
    assert_spans(
        "a -- b",
        &[(0, 2), (0, 2), (2, 5), (2, 5), (2, 5), (5, 6), (6, 7)],
        &singles(6),
    );
    // With the two letters NVDA's word segmentation appends: the stars
    // and the letters are one word, two dashes and the letters two.
    assert_spans(
        "****xx",
        &[times((0, 6), 6), vec![(6, 7)]].concat(),
        &singles(6),
    );
    assert_spans(
        "--xx",
        &[(0, 2), (0, 2), (2, 4), (2, 4), (4, 5)],
        &singles(4),
    );
}

#[test]
fn an_apostrophe_and_a_full_stop_stay_in_their_word() {
    assert_spans(
        "don't stop",
        &[times((0, 6), 6), times((6, 10), 4), vec![(10, 11)]].concat(),
        &singles(10),
    );
    assert_spans(
        "tset. has",
        &[times((0, 6), 6), times((6, 9), 3), vec![(9, 10)]].concat(),
        &singles(9),
    );
}

#[test]
fn white_space_before_punctuation_is_the_word_befores() {
    // NVDA's #1656: Uniscribe puts no word stop at punctuation after
    // white space, and the corrections end the word before after the
    // white space.
    assert_spans(
        "the end .",
        &[times((0, 4), 4), times((4, 8), 4), vec![(8, 9), (9, 10)]].concat(),
        &singles(9),
    );
    assert_spans(
        "x  .y",
        &[(0, 3), (0, 3), (0, 3), (3, 5), (3, 5), (5, 6)],
        &singles(5),
    );
}

#[test]
fn a_line_break_is_white_space_after_a_word() {
    assert_spans(
        "  one two\r\nxx",
        &[
            times((0, 2), 2),
            times((2, 6), 4),
            times((6, 11), 5),
            times((11, 13), 2),
            vec![(13, 14)],
        ]
        .concat(),
        &singles(13),
    );
}

#[test]
fn a_character_is_from_one_character_stop_to_the_next() {
    // A surrogate pair and a letter with its accent are one character
    // each; a carriage return and its line feed are two.
    assert_spans(
        "a\u{1F600}e\u{301}\r\n",
        &[
            (0, 1),
            (1, 3),
            (1, 3),
            (3, 7),
            (3, 7),
            (3, 7),
            (3, 7),
            (7, 8),
        ],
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
fn thai_is_broken_by_its_dictionary() {
    // "สวัสดี", "ชาว" and "โลก", with the two letters NVDA appends.
    assert_spans(
        "\u{e2a}\u{e27}\u{e31}\u{e2a}\u{e14}\u{e35}\u{e0a}\u{e32}\u{e27}\u{e42}\u{e25}\u{e01}xx",
        &[
            times((0, 6), 6),
            times((6, 9), 3),
            times((9, 14), 5),
            vec![(14, 15)],
        ]
        .concat(),
        &[
            vec![(0, 1), (1, 3), (1, 3), (3, 4), (4, 6), (4, 6)],
            (6..=14).map(|at| (at, at + 1)).collect(),
        ]
        .concat(),
    );
}

#[test]
fn breaks_answers_the_unit_asked_in_u32s() {
    let text: Vec<u16> = "one two  three".encode_utf16().collect();
    assert_eq!(breaks(&text, BreakUnit::Word, 5), Ok((4, 9)));
    assert_eq!(breaks(&text, BreakUnit::Character, 5), Ok((5, 6)));
    assert_eq!(breaks(&text, BreakUnit::Word, 14), Ok((14, 15)));
}
