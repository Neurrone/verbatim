//! A program's step answers read into what each step's gatherer reads,
//! with the text adapter's rules: a null string is empty, a null range is
//! no read, a register's failure is the step's, and a text read stops at
//! the unit with no next.

use std::cmp::Ordering;

use verbatim_protocol::peer::Time;
use verbatim_windows_calls::api::program::{
    CaretAnswer, MoveAnswer, ProgramFailure, StepRead, TextAnswer, UnitAnswer, VisibleAnswer,
};
use verbatim_windows_calls::failure::FailureCode;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::Unread;
use crate::execute::Raw;
use crate::execute::parse;
use crate::scripted::{Apis, el};

const BEGAN: Time = Time(500);
const FAILED: ProgramFailure = ProgramFailure::Uia(-5);

fn text(text: &str) -> Utf16 {
    Utf16::from(text)
}

/// What `read` reads, its ranges by name.
fn read(read: StepRead<ObjectId>) -> Result<Raw<ObjectId, ObjectId>, Unread> {
    parse::<Apis>(read, BEGAN)
}

fn caret(empty: bool) -> CaretAnswer<ObjectId> {
    CaretAnswer {
        has: Ok(true),
        range: Ok(Some(el("selection"))),
        caret: Ok(Some(el("caret"))),
        empty: Ok(empty),
        end: Ok(Some(el("end"))),
        from_top: Ok(0),
        before: Some(Ok(Some(text("ab\u{1F600}")))),
    }
}

/// A caret read: none without one, its end only for a selection that is
/// not empty, and the characters before it counted, a surrogate pair as
/// one.
#[test]
fn a_caret_is_read_with_its_selections_end_only_when_not_empty() {
    let none = read(StepRead::Caret(CaretAnswer {
        has: Ok(false),
        ..caret(true)
    }));
    assert!(matches!(none, Ok(Raw::Caret(None))), "{none:?}");
    let Ok(Raw::Caret(Some(empty))) = read(StepRead::Caret(caret(true))) else {
        panic!("an empty selection is a caret");
    };
    assert_eq!(
        (empty.caret, empty.char_offset, empty.ends),
        (el("caret"), Some(3), None)
    );
    let Ok(Raw::Caret(Some(selected))) = read(StepRead::Caret(caret(false))) else {
        panic!("a selection is a caret");
    };
    assert_eq!(selected.ends, Some((el("end"), true)));
}

/// A null range, or a register's failure, is no read of the step.
#[test]
fn a_null_range_or_failed_register_is_no_read() {
    let null = read(StepRead::Caret(CaretAnswer {
        caret: Ok(None),
        ..caret(true)
    }));
    assert!(matches!(null, Err(Unread::NullRange)), "{null:?}");
    let failed = read(StepRead::Caret(CaretAnswer {
        from_top: Err(FAILED),
        ..caret(false)
    }));
    assert!(matches!(failed, Err(Unread::Failed(FAILED))), "{failed:?}");
}

/// A range's text, a null one empty; a selection, when the program was
/// sent; a comparison by its sign.
#[test]
fn a_range_text_selection_and_comparison_are_read() {
    let range = read(StepRead::ReadRange(Ok(None)));
    assert!(
        matches!(&range, Ok(Raw::ReadRange(read)) if read.text.is_empty() && !read.truncated && read.characters == 0),
        "{range:?}"
    );
    let range = read(StepRead::ReadRange(Ok(Some(text("line")))));
    assert!(
        matches!(&range, Ok(Raw::ReadRange(read)) if read.text == "line" && !read.truncated && read.characters == 4),
        "{range:?}"
    );
    assert!(matches!(read(StepRead::Select), Ok(Raw::Select(BEGAN))));
    let orders = [-3, 0, 2].map(|order| {
        let Ok(Raw::ComparePoints(order)) = read(StepRead::ComparePoints(Ok(order))) else {
            panic!("a comparison of {order}");
        };
        order
    });
    assert_eq!(orders, [Ordering::Less, Ordering::Equal, Ordering::Greater]);
}

/// Two places that the provider refuses to compare are not of one text; one gone,
/// or a provider that said nothing in time, says nothing of the text.
#[test]
fn a_failed_comparison_is_of_two_texts_only_by_the_applications_code() {
    let read = |code: u32| {
        let code = FailureCode::try_from(code.cast_signed()).expect("a failure");
        read(StepRead::Uncompared(Ok(code)))
    };
    // `UIA_E_INVALIDOPERATION`, `UIA_E_ELEMENTNOTAVAILABLE` and `UIA_E_TIMEOUT`.
    assert!(matches!(read(0x8013_1509), Ok(Raw::OutsideText)));
    for code in [0x8004_0201, 0x8013_1505] {
        assert!(matches!(read(code), Err(Unread::Uncompared(_))));
    }
}

/// What is visible, and whether it begins at the text's start; a move,
/// with how far it went and the characters before it.
#[test]
fn a_visible_span_and_a_move_are_read() {
    let Ok(Raw::Visible(visible)) = read(StepRead::Visible(VisibleAnswer {
        start: Ok(Some(el("start"))),
        end: Ok(Some(el("end"))),
        from_top: Ok(4),
        text: Ok(Some(text("shown"))),
    })) else {
        panic!("a visible span");
    };
    assert_eq!(
        (
            visible.start,
            visible.end,
            visible.at_text_start,
            visible.text
        ),
        (el("start"), el("end"), false, "shown".to_owned())
    );
    let Ok(Raw::Move(moved)) = read(StepRead::Move(MoveAnswer {
        from: Ok(Some(el("from"))),
        to: Ok(Some(el("to"))),
        moved: Ok(-2),
        before: Some(Ok(None)),
    })) else {
        panic!("a move");
    };
    assert_eq!(
        (moved.from, moved.to, moved.moved, moved.char_offset),
        (el("from"), el("to"), -2, Some(0))
    );
}

/// A unit read whose registers are named `name`, with text `said`.
fn unit(name: &'static str, said: &str) -> UnitAnswer<ObjectId> {
    UnitAnswer {
        start: Ok(Some(el(name))),
        range: Ok(Some(el(name))),
        text: Ok(Some(text(said))),
        before: None,
    }
}

/// A text read of a first unit and two after it, their found and ended
/// registers as given.
fn units(found: [bool; 2], ended: [bool; 2]) -> TextAnswer<ObjectId> {
    TextAnswer {
        moved: Ok(1),
        first: unit("first", "one "),
        rest: vec![unit("second", "two "), unit("third", "three")],
        found: found.map(Ok).to_vec(),
        ended: ended.map(Ok).to_vec(),
        span: None,
        end: Ok(Some(el("end"))),
        before: None,
    }
}

/// Each unit's text, and whether it is the text's last.
fn read_units(answer: TextAnswer<ObjectId>) -> Result<Vec<(String, bool)>, Unread> {
    let Raw::ReadText(read) = read(StepRead::ReadText(answer))? else {
        panic!("a text read is read as one");
    };
    Ok(read
        .units
        .into_iter()
        .map(|unit| (unit.text, unit.last))
        .collect())
}

/// Units are read on until one has no next, which marks the one before it
/// the last; a unit not found after one with a next is no read.
#[test]
fn a_text_read_takes_units_until_one_has_no_next() {
    let all = |pairs: &[(&str, bool)]| -> Vec<(String, bool)> {
        pairs
            .iter()
            .map(|(text, last)| ((*text).to_owned(), *last))
            .collect()
    };
    assert_eq!(
        read_units(units([true, true], [false, false])).unwrap(),
        all(&[("one ", false), ("two ", false), ("three", false)])
    );
    assert_eq!(
        read_units(units([true, true], [false, true])).unwrap(),
        all(&[("one ", false), ("two ", true)])
    );
    assert!(matches!(
        read_units(units([true, false], [false, false])),
        Err(Unread::UnitMissing)
    ));
}

/// A text read stops once 32 KiB are read, as the calls do, and does not say
/// that the last unit read is the text's.
#[test]
fn a_text_read_stops_once_enough_is_read() {
    let counts = [1, 0].map(|less| {
        let long = "a".repeat(32 * 1024 - less);
        let read = read_units(TextAnswer {
            first: unit("first", &long),
            ..units([true, true], [false, true])
        });
        read.unwrap()
            .iter()
            .map(|(_, last)| *last)
            .collect::<Vec<_>>()
    });
    assert_eq!(counts, [vec![false, false], vec![false]]);
}

/// A span whose end could not move as far as asked is the text's last.
#[test]
fn a_span_cut_short_is_the_texts_last() {
    let span = |went| TextAnswer {
        rest: Vec::new(),
        found: Vec::new(),
        ended: Vec::new(),
        span: Some((Ok(went), 3)),
        ..units([true, true], [false, false])
    };
    assert_eq!(read_units(span(2)).unwrap(), [("one ".to_owned(), true)]);
    assert_eq!(read_units(span(3)).unwrap(), [("one ".to_owned(), false)]);
}
