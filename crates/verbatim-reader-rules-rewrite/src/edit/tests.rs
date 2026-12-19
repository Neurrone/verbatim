//! The edit source's reads over the scripted world: NVDA's line rule, its
//! word and character offsets with their fallbacks, the story read once
//! and never when protected, and its summary.

use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::BreakUnit;
use verbatim_windows_calls::api::msaa::IntegerMessage::{
    LineCount, LineFromChar, LineIndex, LineLength, TextLength,
};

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
            object: -4,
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

/// A line is read by itself, by `EM_GETLINE` into a buffer of the length
/// `EM_LINELENGTH` gave, its two units past that length its `\r\n`, and
/// a slice inside it reads no whole text: `WM_GETTEXT` is not scripted.
#[test]
fn a_line_is_read_by_itself() {
    let (mut platform, object) = bare();
    the_second_of_three(&mut platform);
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::I4(0)))
        .edit_line(EDIT, (1, 3), Ok("two"));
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
        .field(el("edit"), Field::State, Ok(Value::I4(0x2000_0000)));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(6), Ok((5, 10)));
    assert_eq!(text(&edit.range(5, 10).expect("the stars")), "*****");
    assert!(platform.world().done());
}

/// A line whose break is not `\r\n`, as `EM_FMTLINES`' soft break of
/// `\r\r\n`, and a line `EM_GETLINE` copies short of its length, are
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
        .edit_line(EDIT, (1, 3), Ok("tw"))
        .window_text(EDIT, 13, Ok("one\r\ntwo\r\nend"));
    let mut edit = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(edit.line_offsets(6), Ok((5, 10)));
    assert_eq!(text(&edit.range(5, 10).expect("the line")), "two\r\n");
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
        .field(el("edit"), Field::State, Ok(Value::I4(0)));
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
/// start past the text (`docs/parity/text.md`, "A classic edit's failed
/// reads").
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

/// A word is Uniscribe's over the line with "xx" after it, its end kept
/// within the line, and a no-break space read as a space
/// (`textInfos/offsets.py` 502 to 532, `wordSegStrategy.py` 196 to 223).
#[test]
fn a_word_is_uniscribes_over_the_line() {
    let edit = Edit {
        text: "one\u{A0}two x",
        lines: &[0],
        selection: (5, 5),
        object: el("edit"),
        protected: false,
    };
    let (mut platform, object) = over(&edit);
    platform
        .world()
        .breaks("one two xxx", BreakUnit::Word, 5, Some((4, 8)))
        .breaks("one two xxx", BreakUnit::Word, 8, Some((8, 11)));
    let mut text = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(text.word_offsets(5), Ok((4, 8)));
    assert_eq!(text.word_offsets(8), Ok((8, 9)));
    assert!(platform.world().done());
}

/// When Uniscribe fails, a word is found by its letters, marks and
/// numbers, and the white space after it.
#[test]
fn a_word_uniscribe_fails_on_is_found_by_its_characters() {
    let edit = Edit {
        text: "say hi, there",
        lines: &[0],
        selection: (5, 5),
        object: el("edit"),
        protected: false,
    };
    let (mut platform, object) = over(&edit);
    platform
        .world()
        .breaks("say hi, therexx", BreakUnit::Word, 5, None);
    let mut text = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(text.word_offsets(5), Ok((4, 6)));
    assert!(platform.world().done());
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

/// A character is Uniscribe's over the line, with no "xx"; when Uniscribe
/// fails, the code point at the offset, a surrogate pair whole.
#[test]
fn a_character_is_uniscribes_else_its_code_point() {
    let edit = Edit {
        text: "a\u{1F600}b",
        lines: &[0],
        selection: (1, 1),
        object: el("edit"),
        protected: false,
    };
    let (mut platform, object) = over(&edit);
    platform
        .world()
        .breaks("a\u{1F600}b", BreakUnit::Character, 0, Some((0, 1)))
        .breaks("a\u{1F600}b", BreakUnit::Character, 2, None);
    let mut text = EditText::new(&mut platform, &object, EDIT);
    assert_eq!(text.character_offsets(0), Ok((0, 1)));
    assert_eq!(text.character_offsets(2), Ok((1, 3)));
    assert!(platform.world().done());
}

/// A protected control's text is stars of its length: `WM_GETTEXT` is
/// never sent (`edit.py` 469 to 471), and the states are read once.
#[test]
fn a_protected_text_is_stars_with_no_text_read() {
    let (mut platform, object) = bare();
    platform
        .world()
        .field(el("edit"), Field::State, Ok(Value::I4(0x2000_0000)))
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
}
