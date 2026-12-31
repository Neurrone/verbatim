//! The edit source's reads over the scripted world: NVDA's line rule, its
//! word and character offsets with their fallbacks, the story read once
//! and never when protected, and its summary.

use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::IntegerMessage::{
    LineCount, LineFromChar, LineIndex, LineLength, TextLength,
};
use verbatim_windows_calls::api::msaa::numbers::state;

use super::EditText;
use super::offsets::{CodePoints, find_end_of_line, find_end_of_word, find_start_of_line};
use super::offsets::{find_start_of_word, slice};
use crate::platform::{CallError, Field, GoneBy, MsaaObject, Value};
use crate::scripted::{Apis, Edit, Scripted, el, scripted};
use crate::text::Miss;

const EDIT: WindowHandle = WindowHandle::of::<512>();

/// The edit's client object, held at its window's event ids.
const CLIENT: HeldIds = HeldIds {
    event: Some(
        MsaaIds {
            window: EDIT,
            object: objid::CLIENT,
            child: 0,
        }
        .event_ids(),
    ),
    held_child: 0,
};

/// Three lines, each break the control's `\r\n`, the caret on the second.
fn three() -> Edit<'static> {
    Edit {
        text: "one\r\ntwo\r\nend",
        lines: &[0, 5, 10],
        selection: (6, 6),
        object: el("edit"),
        protected: false,
    }
}

/// A platform over `edit`, with its client object.
fn over(edit: &Edit<'_>) -> (Scripted, MsaaObject<Apis>) {
    let mut platform = scripted();
    platform.world().object_ids(el("edit"), CLIENT);
    platform.world().edit(EDIT, edit);
    let object = platform.world().object_of(el("edit"));
    (platform, object)
}

/// A platform whose sends each test scripts, with the client object.
fn bare() -> (Scripted, MsaaObject<Apis>) {
    let mut platform = scripted();
    platform.world().object_ids(el("edit"), CLIENT);
    let object = platform.world().object_of(el("edit"));
    (platform, object)
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

/// A line ending in `\r\n` runs through its break, walked one send at a
/// time past the length `EM_LINELENGTH` gives, to the next line's start
/// (`edit.py` 640 to 643); the last line stops at the text's length.
#[test]
fn a_line_runs_through_its_break_to_the_next_lines_start() {
    let (mut platform, object) = over(&three());
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(6), Ok((5, 10)));
    let line = edit.range(5, 10).expect("the line's text");
    assert_eq!(text(&line), "two\r\n");
    assert_eq!(edit.line_offsets(11), Ok((10, 13)));
    // At the text's end, the line is widened past it (`edit.py` 637 to
    // 639), and its text clamped.
    assert_eq!(edit.line_offsets(13), Ok((10, 14)));
    assert_eq!(text(&edit.range(10, 14).expect("the line's text")), "end");
    assert!(platform.world().done());
}

/// The sends of a line ending in `\r\n`, by NVDA's line rule.
fn the_second_of_three(platform: &mut Scripted) {
    platform
        .world()
        .message(EDIT, LineFromChar, 6, 0, Ok(1))
        .message(EDIT, LineIndex, 1, 0, Ok(5))
        .message(EDIT, LineLength, 6, 0, Ok(3))
        .message(EDIT, TextLength, 0, 0, Ok(13))
        .message(EDIT, LineFromChar, 8, 0, Ok(1))
        .message(EDIT, LineFromChar, 9, 0, Ok(1))
        .message(EDIT, LineFromChar, 10, 0, Ok(2));
}

/// A line is read by itself, by `EM_GETLINE` into a buffer reaching the
/// next line's start, the two units its copy leaves out its `\r\n`, and
/// a slice inside it reads no whole text: `WM_GETTEXT` is not scripted.
#[test]
fn a_line_is_read_by_itself() {
    let (mut platform, object) = bare();
    the_second_of_three(&mut platform);
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (1, 5), Ok("two"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(6), Ok((5, 10)));
    assert_eq!(text(&edit.range(5, 10).expect("the line")), "two\r\n");
    assert_eq!(text(&edit.range(5, 6).expect("its first")), "t");
    assert!(platform.world().done());
}

/// A protected control's line is stars of its length, with neither
/// `EM_GETLINE` nor `WM_GETTEXT` sent.
#[test]
fn a_protected_line_is_stars() {
    let (mut platform, object) = bare();
    the_second_of_three(&mut platform);
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::I4(state::PROTECTED)));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(6), Ok((5, 10)));
    assert_eq!(text(&edit.range(5, 10).expect("the stars")), "*****");
    assert!(platform.world().done());
}

/// A line whose copy falls 3 units short of its next line's start, and a
/// line `EM_GETLINE` copies short by other than a `\r\n`'s 2 units, are
/// sliced from the whole text.
#[test]
fn a_line_with_another_break_or_a_short_copy_is_sliced_from_the_text() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 1, 0, Ok(0))
        .message(EDIT, LineIndex, 0, 0, Ok(0))
        .message(EDIT, LineLength, 1, 0, Ok(2))
        .message(EDIT, TextLength, 0, 0, Ok(7))
        .message(EDIT, LineFromChar, 2, 0, Ok(0))
        .message(EDIT, LineFromChar, 3, 0, Ok(0))
        .message(EDIT, LineFromChar, 4, 0, Ok(0))
        .message(EDIT, LineFromChar, 5, 0, Ok(1))
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (0, 5), Ok("ab"))
        .window_text(EDIT, 7, Ok("ab\r\r\ncd"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(1), Ok((0, 5)));
    assert_eq!(text(&edit.range(0, 5).expect("the line")), "ab\r\r\n");
    assert!(platform.world().done());
    let (mut platform, object) = bare();
    the_second_of_three(&mut platform);
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (1, 5), Ok("tw"))
        .window_text(EDIT, 13, Ok("one\r\ntwo\r\nend"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(6), Ok((5, 10)));
    assert_eq!(text(&edit.range(5, 10).expect("the line")), "two\r\n");
    assert!(platform.world().done());
}

/// A wrapped line whose `EM_LINELENGTH` falls 2 short of its walked end,
/// the length NVDA's walk distrusts (`edit.py` 640 to 643), is the
/// control's copy of the whole display line, not its counted units and an
/// assumed `\r\n`: NVDA's slice of `abcdefg` from the whole text.
#[test]
fn a_line_whose_length_lies_is_its_copy() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 3, 0, Ok(0))
        .message(EDIT, LineIndex, 0, 0, Ok(0))
        .message(EDIT, LineLength, 3, 0, Ok(5))
        .message(EDIT, TextLength, 0, 0, Ok(20))
        .message(EDIT, LineFromChar, 5, 0, Ok(0))
        .message(EDIT, LineFromChar, 6, 0, Ok(0))
        .message(EDIT, LineFromChar, 7, 0, Ok(1))
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (0, 7), Ok("abcdefg"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(3), Ok((0, 7)));
    assert_eq!(text(&edit.range(0, 7).expect("the line")), "abcdefg");
    assert!(platform.world().done());
}

/// An empty line ending in `\r\n` is widened past its length of 0 and
/// walked through its break (`edit.py` 636 to 643): `EM_GETLINE` copies
/// nothing, and its 2 units are the break, which Core says as blank.
#[test]
fn an_empty_line_is_its_break() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 5, 0, Ok(1))
        .message(EDIT, LineIndex, 1, 0, Ok(5))
        .message(EDIT, LineLength, 5, 0, Ok(0))
        .message(EDIT, TextLength, 0, 0, Ok(10))
        .message(EDIT, LineFromChar, 6, 0, Ok(1))
        .message(EDIT, LineFromChar, 7, 0, Ok(2))
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (1, 2), Ok(""));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(5), Ok((5, 7)));
    assert_eq!(text(&edit.range(5, 7).expect("the line")), "\r\n");
    assert!(platform.world().done());
}

/// A line reaching past the 65,535 units `EM_GETLINE`'s buffer can hold
/// sends no `EM_GETLINE`, and is sliced from the whole text, NVDA's read.
#[test]
fn a_line_past_getlines_buffer_is_sliced_from_the_text() {
    let long = "x".repeat(70_000);
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 1, 0, Ok(0))
        .message(EDIT, LineIndex, 0, 0, Ok(0))
        .message(EDIT, LineLength, 1, 0, Ok(70_000))
        .message(EDIT, TextLength, 0, 0, Ok(70_000))
        .message(EDIT, LineFromChar, 70_000, 0, Ok(0))
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .window_text(EDIT, 70_000, Ok(long.as_str()));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(1), Ok((0, 70_000)));
    assert_eq!(
        edit.range(69_998, 70_000).map(|units| text(&units)),
        Ok("xx".to_owned())
    );
    assert!(platform.world().done());
}

/// A line whose copy is 1 short of its reach ends in a break of 1 unit, a
/// `\n` or a `\r` the control found in its text, which the copy cannot
/// tell apart: it is sliced from the whole text.
#[test]
fn a_one_unit_break_is_sliced_from_the_text() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 1, 0, Ok(0))
        .message(EDIT, LineIndex, 0, 0, Ok(0))
        .message(EDIT, LineLength, 1, 0, Ok(2))
        .message(EDIT, TextLength, 0, 0, Ok(5))
        .message(EDIT, LineFromChar, 2, 0, Ok(0))
        .message(EDIT, LineFromChar, 3, 0, Ok(1))
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (0, 3), Ok("ab"))
        .window_text(EDIT, 5, Ok("ab\rcd"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(1), Ok((0, 3)));
    assert_eq!(text(&edit.range(0, 3).expect("the line")), "ab\r");
    assert!(platform.world().done());
}

/// A line whose length ends at or before the offset is widened to the
/// character at it (`edit.py` 637 to 639), then walked.
#[test]
fn a_line_ending_before_its_offset_is_widened_to_it() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 4, 0, Ok(0))
        .message(EDIT, LineIndex, 0, 0, Ok(0))
        .message(EDIT, LineLength, 4, 0, Ok(2))
        .message(EDIT, TextLength, 0, 0, Ok(6))
        .message(EDIT, LineFromChar, 5, 0, Ok(1))
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (0, 5), Ok("abc"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(4), Ok((0, 5)));
    assert!(platform.world().done());
}

/// A control that answers line 0 from 0 to 0 with no lines and some text
/// has its line found in the whole text (`edit.py` 628 to 636).
#[test]
fn invalid_line_info_finds_the_line_in_the_text() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 4, 0, Ok(0))
        .message(EDIT, LineIndex, 0, 0, Ok(0))
        .message(EDIT, LineLength, 4, 0, Ok(0))
        .message(EDIT, LineCount, 0, 0, Ok(0))
        .message(EDIT, TextLength, 0, 0, Ok(5))
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .window_text(EDIT, 5, Ok("ab\ncd"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(4), Ok((3, 5)));
    assert!(platform.world().done());
}

/// A line the control names no start for (`EM_LINEINDEX`'s -1) is no
/// unit, where NVDA reads the -1 unsigned (`watchdog.py` 429 to 443), a
/// start past the text (`docs/parity/text.md`, "A classic edit control's
/// failed reads").
#[test]
fn a_line_with_no_start_is_no_unit() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 4, 0, Ok(2))
        .message(EDIT, LineIndex, 2, 0, Ok(-1));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(4), Err(Miss::NoLine));
    assert!(platform.world().done());
}

/// A line whose end is past what a `u32` counts is unreadable, never
/// wrapped.
#[test]
fn a_line_end_past_a_u32_is_unreadable() {
    let (mut platform, object) = bare();
    platform
        .world()
        .message(EDIT, LineFromChar, 4, 0, Ok(0))
        .message(EDIT, LineIndex, 0, 0, Ok(i64::from(i32::MAX)))
        .message(EDIT, LineLength, 4, 0, Ok(i64::from(u32::MAX)));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    let unreadable = CallError::Failed(AppFailure::Unreadable);
    assert_eq!(edit.line_offsets(4), Err(Miss::Call(unreadable)));
    assert!(platform.world().done());
}

/// A failed send fails the read, and nothing is sent after it; a window
/// gone is not there.
#[test]
fn a_failed_send_ends_the_read() {
    let (mut platform, object) = bare();
    platform.world().message(
        EDIT,
        LineFromChar,
        4,
        0,
        Err(CallError::Gone(GoneBy::Check)),
    );
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    let gone = edit.line_offsets(4);
    assert!(
        matches!(gone, Err(Miss::Call(CallError::Gone(_)))),
        "{gone:?}"
    );
    assert!(platform.world().done());
}

/// One line holding `text`, the caret at its start.
fn line_of(text: &'static str) -> Edit<'static> {
    Edit {
        text,
        lines: &[0],
        selection: (0, 0),
        object: el("edit"),
        protected: false,
    }
}

/// The word at each of `offsets` of the one line `text`, read with no
/// call past the line's read.
fn words_of(text: &'static str, offsets: &[u32]) -> Vec<(u32, u32)> {
    let (mut platform, object) = over(&line_of(text));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    let found = offsets
        .iter()
        .map(|&at| edit.word_offsets(at).expect("a word"))
        .collect();
    assert!(platform.world().done());
    found
}

/// Words are `verbatim-text`'s, by Dickson's ruling (`docs/parity/text.md`,
/// "Text is segmented by Unicode's rules"): Chinese by its dictionary,
/// where Uniscribe makes each character a word ((0, 1), (2, 3), (4, 5) and
/// (5, 6) here), and a full stop after a word a word of its own, where
/// Uniscribe keeps "tset. " whole ((0, 6) at 0 and 4).
#[test]
fn a_word_is_segmented_by_unicodes_rules() {
    assert_eq!(
        words_of(
            "\u{6211}\u{4EEC}\u{4ECA}\u{5929}\u{53BB}\u{5317}\u{4EAC}",
            &[0, 2, 4, 5]
        ),
        [(0, 2), (2, 4), (4, 5), (5, 7)]
    );
    assert_eq!(words_of("tset. has", &[0, 4, 6]), [(0, 4), (4, 6), (6, 9)]);
    // Two dashes are two words, where Uniscribe's is "-- " at 2.
    assert_eq!(words_of("a -- b", &[2, 3]), [(2, 3), (3, 5)]);
}

/// What a word spans around the segments is NVDA's: it takes the white
/// space after it, white space belongs to the word before it, leading
/// white space is a word, and a no-break space is read as a space
/// (`nvdaHelper/local/textUtils.cpp` 112 to 157, `textInfos/offsets.py`
/// 512 to 513).
#[test]
fn a_word_takes_the_white_space_after_it() {
    assert_eq!(
        words_of("the quick  fox", &[0, 3, 4, 9, 10, 11]),
        [(0, 4), (0, 4), (4, 11), (4, 11), (4, 11), (11, 14)]
    );
    assert_eq!(words_of("  one", &[0, 1, 2]), [(0, 2), (0, 2), (2, 5)]);
    assert_eq!(words_of("one\u{A0}two x", &[5, 8]), [(4, 8), (8, 9)]);
    // A contraction and numbers stay whole.
    assert_eq!(
        words_of("don't 3.14 1,000.5", &[2, 7, 12]),
        [(0, 6), (6, 11), (11, 18)]
    );
}

/// Past the line's end, where no segment is, a word is found by its
/// letters, marks and numbers, NVDA's fallback.
#[test]
fn a_word_past_the_line_is_found_by_its_characters() {
    assert_eq!(words_of("say hi", &[6]), [(6, 6)]);
}

/// A lone `\r` or `\n` is a word of its own (`edit.py` 610 to 612),
/// read from its line's read.
#[test]
fn a_line_break_is_a_word_of_its_own() {
    let (mut platform, object) = over(&three());
    let mut text = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(text.word_offsets(3), Ok((3, 4)));
    assert_eq!(text.word_offsets(4), Ok((4, 5)));
    assert!(platform.world().done());
}

/// A lone `\r` or `\n` is a word even where the control names no start
/// for its line, as NVDA reads the character before the line
/// (`edit.py` 610 to 612); any other character there is no unit.
#[test]
fn a_line_break_is_a_word_where_its_line_has_no_start() {
    let no_start = |platform: &mut crate::scripted::Scripted| {
        platform
            .world()
            .message(EDIT, LineFromChar, 1, 0, Ok(2))
            .message(EDIT, LineIndex, 2, 0, Ok(-1))
            .message(EDIT, LineFromChar, 2, 0, Ok(2))
            .message(EDIT, LineIndex, 2, 0, Ok(-1));
    };
    let (mut platform, object) = bare();
    no_start(&mut platform);
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .message(EDIT, TextLength, 0, 0, Ok(3))
        .window_text(EDIT, 3, Ok("a\nb"));
    let mut text = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(text.word_offsets(1), Ok((1, 2)));
    assert_eq!(text.word_offsets(2), Err(Miss::NoLine));
    assert!(platform.world().done());
}

/// The character at each of `offsets` of the one line `text`, read with
/// no call past the line's read.
fn characters_of(text: &'static str, offsets: &[u32]) -> Vec<(u32, u32)> {
    let (mut platform, object) = over(&line_of(text));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    let found = offsets
        .iter()
        .map(|&at| edit.character_offsets(at).expect("a character"))
        .collect();
    assert!(platform.world().done());
    found
}

/// A character is a grapheme cluster, by Dickson's ruling
/// (`docs/parity/text.md`, "Text is segmented by Unicode's rules"): a
/// letter with its combining accent and a surrogate pair are one each, as
/// Uniscribe also has them; a Hangul syllable spelled in jamo is one,
/// where Uniscribe has a character for each jamo.
#[test]
fn a_character_holds_its_combining_marks_and_surrogate_pair() {
    assert_eq!(
        characters_of("ae\u{301}\u{1F600}b", &[0, 1, 2, 3, 4, 5]),
        [(0, 1), (1, 3), (1, 3), (3, 5), (3, 5), (5, 6)]
    );
    assert_eq!(
        characters_of("\u{1100}\u{1161}\u{11A8}", &[0, 1, 2]),
        [(0, 3), (0, 3), (0, 3)]
    );
}

/// An emoji sequence is one character, where Uniscribe breaks it at each
/// emoji: a family joined by zero width joiners ((0, 2), (2, 3), (3, 5),
/// (5, 6) and (6, 8) by Uniscribe), a skin tone, and a flag.
#[test]
fn an_emoji_sequence_is_one_character() {
    assert_eq!(
        characters_of(
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}x",
            &[0, 2, 3, 7, 8]
        ),
        [(0, 8), (0, 8), (0, 8), (0, 8), (8, 9)]
    );
    assert_eq!(
        characters_of("\u{1F44D}\u{1F3FD}\u{1F1FA}\u{1F1F8}", &[0, 2, 4, 6]),
        [(0, 4), (0, 4), (4, 8), (4, 8)]
    );
}

/// At a line's end, a carriage return and its line feed are one
/// character, where Uniscribe has two; past the line's end, the one code
/// unit at the offset, as NVDA's helper answers there
/// (`nvdaHelper/local/textUtils.cpp` 89 to 93).
#[test]
fn a_line_break_is_one_character() {
    let (mut platform, object) = over(&three());
    let mut text = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(text.character_offsets(2), Ok((2, 3)));
    assert_eq!(text.character_offsets(3), Ok((3, 5)));
    assert_eq!(text.character_offsets(4), Ok((3, 5)));
    assert!(platform.world().done());
    assert_eq!(characters_of("ab", &[2]), [(2, 3)]);
}

/// A protected control's text is stars of its length: `WM_GETTEXT` is
/// never sent (`edit.py` 469 to 471), and the states are read once.
#[test]
fn a_protected_text_is_stars_with_no_text_read() {
    let (mut platform, object) = bare();
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::I4(state::PROTECTED)))
        .message(EDIT, TextLength, 0, 0, Ok(4));
    let mut text = EditText::new(&mut platform, &object, EDIT);
    let stars = text.range(1, 3).expect("the stars");
    assert_eq!(String::from_utf16_lossy(&stars), "**");
    assert!(platform.world().done());
}

/// States that are not a number are unreadable, where NVDA reads none.
#[test]
fn states_that_are_not_a_number_are_unreadable() {
    let (mut platform, object) = bare();
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::Text("busy".into())));
    let mut text = EditText::new(&mut platform, &object, EDIT);
    let unreadable = CallError::Failed(AppFailure::Unreadable);
    assert_eq!(text.range(0, 1), Err(unreadable));
    assert!(platform.world().done());
}

/// Slices clamp to the text, a reversed one is empty, and a range ending
/// or starting inside a surrogate pair holds it whole, as NVDA's
/// `WideStringOffsetConverter` gives it.
#[test]
fn slices_clamp_to_the_text_and_keep_surrogate_pairs_whole() {
    let units: Vec<u16> = "a\u{1F600}b".encode_utf16().collect();
    let cut = |start, end| String::from_utf16_lossy(slice(&units, start, end));
    assert_eq!(cut(0, 99), "a\u{1F600}b");
    assert_eq!(cut(3, 99), "b");
    assert_eq!(cut(9, 12), "");
    assert_eq!(cut(3, 1), "");
    assert_eq!(cut(0, 2), "a\u{1F600}");
    assert_eq!(cut(2, 3), "\u{1F600}");
}

/// NVDA's word finders over a string: back over white space and then
/// letters, and on over letters or one other character and then white
/// space (`textInfos/offsets.py` 144 to 188).
#[test]
fn the_word_finders_follow_nvdas() {
    let units: Vec<u16> = "ab, cd\u{1C}e".encode_utf16().collect();
    let text = CodePoints::of(&units);
    assert_eq!(
        (find_start_of_word(&text, 1), find_end_of_word(&text, 1)),
        (0, 2)
    );
    assert_eq!(
        (find_start_of_word(&text, 2), find_end_of_word(&text, 2)),
        (2, 4)
    );
    assert_eq!(
        (find_start_of_word(&text, 3), find_end_of_word(&text, 3)),
        (2, 4)
    );
    // An information separator is white space, as Python's `isspace` says.
    assert_eq!(find_end_of_word(&text, 4), 7);
    assert_eq!(find_end_of_word(&text, 99), 100);
}

/// NVDA's line finders over a string: a `\r\n` is one break, whose `\n`
/// belongs to the line it ends (`textInfos/offsets.py` 89 to 141).
#[test]
fn the_line_finders_follow_nvdas() {
    let units: Vec<u16> = "ab\r\ncd".encode_utf16().collect();
    let text = CodePoints::of(&units);
    let line = |at| (find_start_of_line(&text, at), find_end_of_line(&text, at));
    assert_eq!(line(2), (0, 4));
    assert_eq!(line(3), (0, 4));
    assert_eq!(line(4), (4, 6));
    assert_eq!(line(99), (4, 6));
    // A lone `\r` ends a line as well, but on it NVDA looks for no other and
    // answers the text's end.
    let units: Vec<u16> = "ab\rcd".encode_utf16().collect();
    let text = CodePoints::of(&units);
    let line = |at| (find_start_of_line(&text, at), find_end_of_line(&text, at));
    assert_eq!([line(0), line(2), line(3)], [(0, 3), (0, 5), (3, 5)]);
}
