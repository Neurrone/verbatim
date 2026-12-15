//! A row that lost text, was blanked, or changed back.

use verbatim_term_sim::Flavor;
use verbatim_term_sim::conformance::Stream;
use verbatim_term_sim::oracle::{
    Heard, Limit, Op, Reason, Size, Spoken, Violation, observe, stream,
};

use crate::readers::{ClaimsEveryChange, SameCoordinate, Scripted};
use crate::rig::{false_reason, growth, holds, line, missed, redrawn, rewritten, says, violations};

#[test]
fn a_row_that_only_lost_text_is_accepted_and_one_that_gained_changed_or_lost_only_spaces_is_not() {
    let claims = |texts: &[&'static str]| {
        violations(
            &rewritten(texts),
            &mut ClaimsEveryChange::new(Reason::LostText),
        )
    };
    assert_eq!(claims(&["> foo", "  foo"]), []);
    assert_eq!(
        claims(&["foo", "> foo"]),
        [false_reason(2, 0, "> foo", Reason::LostText)]
    );
    assert_eq!(
        claims(&["abcd", "xy"]),
        [false_reason(2, 0, "xy", Reason::LostText)]
    );
    assert_eq!(
        claims(&["a b", "ab"]),
        [false_reason(2, 0, "ab", Reason::LostText)]
    );
}

/// "ok", then "hello" and a clear the console host pushes into the
/// history before a read, which finds the screen blank, then "cat".
fn hidden_by_a_blank_screen() -> Stream {
    stream(&[
        (Op::Write("ok"), true),
        (Op::Write("\r\nhello"), false),
        (Op::Clear, true),
        (Op::Write("cat"), true),
    ])
}

/// What a reader says of [`hidden_by_a_blank_screen`]: the blank screen
/// stated at its read, and `then` once text appears.
fn under_a_blank_screen(then: Heard) -> Scripted {
    Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "ok")]),
            Heard {
                limits: vec![Limit::BlankScreen],
                ..Heard::default()
            },
            then,
        ])
    }
}

#[test]
fn lines_a_blank_screen_hid_are_reported_once_text_appears() {
    // "hello" went into the history with the screen blank: under the limit
    // it is reported once the screen shows text again ("A read with no
    // text"), and missed when it is not.
    assert_eq!(
        violations(
            &hidden_by_a_blank_screen(),
            &mut under_a_blank_screen(says(vec![line(1, "hello"), line(2, "cat")]))
        ),
        []
    );
    assert_eq!(
        violations(
            &hidden_by_a_blank_screen(),
            &mut under_a_blank_screen(says(vec![line(2, "cat")]))
        ),
        [missed(3, 1, "hello")]
    );
}

#[test]
fn a_blank_screen_stated_where_the_screen_shows_text_is_caught() {
    let mut reader = Scripted::new(vec![
        Heard::default(),
        Heard {
            limits: vec![Limit::BlankScreen],
            ..says(vec![line(0, "ok")])
        },
    ]);
    assert_eq!(
        violations(&stream(&[(Op::Write("ok"), true)]), &mut reader),
        [Violation::FalseLimit {
            read: 1,
            limit: Limit::BlankScreen
        }]
    );
}

#[test]
fn text_written_back_is_accepted_and_text_never_erased_is_not() {
    // A wrapped line's last row erased and printed again as a line of its
    // own: text heard before, silent under the limit ("Limits").
    let written_back = stream(&[
        (Op::Write("wrapping-word"), true),
        (Op::EraseLine(2), true),
        (Op::Write("\r\nd"), true),
    ]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "wrapping-word")]),
        holds(vec![], &[(0, Reason::LostText)]),
        holds(vec![], &[(2, Reason::WrittenBack)]),
    ]);
    assert_eq!(violations(&written_back, &mut reader), []);
    // "d" never erased: the limit does not cover it.
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "cat")]),
        holds(vec![], &[(1, Reason::WrittenBack)]),
    ]);
    assert_eq!(
        violations(
            &stream(&[(Op::Write("cat"), true), (Op::Write("\r\nd"), true)]),
            &mut reader
        ),
        [false_reason(2, 1, "d", Reason::WrittenBack)]
    );
}

#[test]
fn a_redrawn_rows_speech_saying_what_changed_is_accepted() {
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "Working 1s")]),
        says(vec![redrawn(0, "2s")]),
    ]);
    assert_eq!(
        violations(&rewritten(&["Working 1s", "Working 2s"]), &mut reader),
        []
    );
}

#[test]
fn a_redrawn_rows_speech_of_one_letter_of_a_changed_word_is_caught() {
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "cat")]),
        says(vec![redrawn(0, "d")]),
    ]);
    assert_eq!(
        violations(&rewritten(&["cat", "dog"]), &mut reader),
        [missed(2, 0, "dog")]
    );
}

#[test]
fn a_redrawn_rows_speech_for_a_row_that_had_no_text_is_caught() {
    let mut reader = Scripted::new(vec![Heard::default(), says(vec![redrawn(0, "cat")])]);
    assert_eq!(
        violations(&stream(&[(Op::Write("cat"), true)]), &mut reader),
        [missed(1, 0, "cat")]
    );
}

#[test]
fn a_row_changed_back_and_spoken_again_is_not_repeated() {
    assert_eq!(
        violations(
            &rewritten(&["cat", "dog", "cat"]),
            &mut SameCoordinate {
                previous: Vec::new()
            }
        ),
        []
    );
}

#[test]
fn the_parts_of_a_line_split_in_two_only_lost_text() {
    // A row inserted below a wrapped line's first row, in Windows
    // Terminal, which does not carry the wrap onto it: "wrapping-wor" keeps
    // its place, "d" moves down a row, and the line they made is gone.
    let stream = stream(&[
        (Op::Write("wrapping-word"), true),
        (Op::InsertRows(1), true),
    ]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "wrapping-word")]),
        holds(vec![], &[(0, Reason::LostText), (2, Reason::LostText)]),
    ]);
    let mut terminal = Size::SMALL.terminal(Flavor::WindowsTerminal);
    assert_eq!(
        observe(&mut terminal, &stream, &mut reader).violations(),
        []
    );
}

#[test]
fn a_row_that_lost_text_while_its_old_text_is_shown_elsewhere_only_lost_text() {
    let stream = stream(&[
        (Op::Write("> foo\r\n> foo\r\n"), true),
        (Op::MoveTo { row: 1, column: 1 }, false),
        (Op::Write("  foo"), false),
        (Op::MoveTo { row: 3, column: 1 }, false),
        (Op::Write("> foo"), true),
    ]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "> foo"), line(1, "> foo")]),
        holds(vec![], &[(0, Reason::LostText)]),
    ]);
    assert_eq!(violations(&stream, &mut reader), []);
}

#[test]
fn a_line_that_lost_text_grows_from_its_shorter_text() {
    let stream = stream(&[
        (Op::Write("hello world!x"), true),
        (Op::CarriageReturn, false),
        (Op::EraseLine(0), true),
        (Op::Write("yz"), true),
    ]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "hello world!x")]),
        holds(vec![], &[(0, Reason::LostText)]),
        says(vec![growth(0, "yz")]),
    ]);
    assert_eq!(violations(&stream, &mut reader), []);
}

#[test]
fn a_line_that_lost_text_and_gained_it_back_is_judged_by_what_was_said_of_it() {
    // "abc def" loses " def", then gets it back with " gh" after it.
    let stream = stream(&[
        (Op::Write("abc def"), true),
        (Op::CarriageReturn, false),
        (Op::MoveColumns(3), false),
        (Op::EraseLine(0), true),
        (Op::Write(" def gh"), true),
    ]);
    let script = |regrown: Spoken| {
        Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "abc def")]),
            holds(vec![], &[(0, Reason::LostText)]),
            says(vec![regrown]),
        ])
    };
    assert_eq!(violations(&stream, &mut script(redrawn(0, " gh"))), []);
    assert_eq!(violations(&stream, &mut script(growth(0, " gh"))), []);
    // Only the text it got back.
    assert_eq!(
        violations(&stream, &mut script(redrawn(0, " def"))),
        [missed(3, 0, "abc def gh")]
    );
}
