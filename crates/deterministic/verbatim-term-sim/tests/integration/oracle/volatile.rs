//! What a volatile hold must be true of and what resolves it, and a held or
//! growing row followed as the history grows and rotates.

use verbatim_term_sim::conformance::Stream;
use verbatim_term_sim::oracle::{Heard, Op, Reason, Spoken, Violation, stream};

use crate::oracle::readers::{HoldsEveryLine, Scripted};
use crate::oracle::rig::{
    false_reason, flood, growth, holds, line, redrawn, rewritten, says, violations,
};

/// A row changing once, then held as volatile twice, the first hold
/// resolved by the second's text replacing it; at the quiet read the
/// reader says `settled`.
fn volatile(settled: Heard) -> Vec<Heard> {
    vec![
        Heard::default(),
        says(vec![line(0, "50%")]),
        says(vec![redrawn(0, "60%")]),
        holds(vec![], &[(0, Reason::Volatile)]),
        holds(vec![], &[(0, Reason::Volatile)]),
        settled,
    ]
}

#[test]
fn a_volatile_hold_never_resolved_or_resolved_only_by_naming_the_row_is_caught() {
    let stream = rewritten(&["50%", "60%", "70%", "80%"]);
    let unresolved = [false_reason(4, 0, "80%", Reason::Volatile)];
    assert_eq!(
        violations(&stream, &mut Scripted::new(volatile(Heard::default()))),
        unresolved
    );
    assert_eq!(
        violations(
            &stream,
            &mut Scripted::new(volatile(says(vec![redrawn(0, "%")])))
        ),
        unresolved
    );
}

#[test]
fn a_volatile_row_whose_text_had_not_changed_before_is_caught() {
    // Held at its first change, and replaced and spoken at the next.
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "50%")]),
        holds(vec![], &[(0, Reason::Volatile)]),
        says(vec![redrawn(0, "70%")]),
    ]);
    assert_eq!(
        violations(&rewritten(&["50%", "60%", "70%"]), &mut reader),
        [false_reason(2, 0, "60%", Reason::Volatile)]
    );
    // The row changed before, but was blank at the last read, so its text
    // did not change now.
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "50%")]),
        says(vec![redrawn(0, "60%")]),
        Heard::default(),
        holds(vec![], &[(0, Reason::Volatile)]),
    ]);
    assert_eq!(
        violations(&rewritten(&["50%", "60%", "", "70%"]), &mut reader),
        [false_reason(4, 0, "70%", Reason::Volatile)]
    );
}

/// `lines` lines of "a" and then `then`, which fills the buffer's rows
/// and ends with a newline and "b" that rotates the history by one row.
fn rotated_after(lines: u8, then: &[&[(Op, bool)]]) -> Stream {
    let mut steps = vec![(Op::Flood { lines, word: "a" }, true)];
    steps.extend(then.iter().flat_map(|step| step.iter().copied()));
    stream(&steps)
}

#[test]
fn a_volatile_row_moved_up_by_the_rotation_to_where_another_row_changed_is_caught() {
    // "50%" above "x" changes to "60%"; then "x" changes to "y" as a
    // newline rotates the history, which moves "y" up to the row "60%"
    // had, while "60%" moves up too: the one line that vanished, "x", never
    // changed before.
    let stream = rotated_after(
        9,
        &[
            &[
                (Op::Write("50%"), false),
                (Op::Newline, false),
                (Op::Write("x"), true),
            ],
            &[
                (Op::MoveRows(-1), false),
                (Op::CarriageReturn, false),
                (Op::EraseLine(2), false),
                (Op::Write("60%"), true),
            ],
            &[
                (Op::MoveRows(1), false),
                (Op::CarriageReturn, false),
                (Op::EraseLine(2), false),
                (Op::Write("y"), false),
                (Op::Newline, false),
                (Op::Write("b"), true),
            ],
        ],
    );
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![Spoken::Summary { rows: 0..9 }]),
            says(vec![line(9, "50%"), line(10, "x")]),
            says(vec![redrawn(9, "60%")]),
            holds(vec![line(10, "b")], &[(9, Reason::Volatile)]),
            says(vec![redrawn(9, "y")]),
        ])
    };
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(4, 9, "y", Reason::Volatile)]
    );
}

#[test]
fn a_volatile_row_whose_place_another_row_changed_as_the_history_grows_is_caught() {
    // "50%" above "x" changes to "60%"; then "x" changes to "y" as a
    // newline grows the history, which brings "y" to the place on the
    // screen "60%" had: the one line that vanished, "x", never changed
    // before.
    let stream = stream(&[
        (Op::Write("a\r\nb\r\nc\r\n50%\r\nx"), true),
        (Op::MoveRows(-1), false),
        (Op::CarriageReturn, false),
        (Op::EraseLine(2), false),
        (Op::Write("60%"), true),
        (Op::MoveRows(1), false),
        (Op::CarriageReturn, false),
        (Op::EraseLine(2), false),
        (Op::Write("y"), false),
        (Op::Newline, false),
        (Op::Write("e"), true),
    ]);
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![
                line(0, "a"),
                line(1, "b"),
                line(2, "c"),
                line(3, "50%"),
                line(4, "x"),
            ]),
            says(vec![redrawn(3, "60%")]),
            holds(vec![line(5, "e")], &[(4, Reason::Volatile)]),
            says(vec![redrawn(4, "y")]),
        ])
    };
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(3, 4, "y", Reason::Volatile)]
    );
}

#[test]
fn lost_text_claimed_for_a_row_the_rotation_moved_up_to_where_a_longer_row_was_is_caught() {
    // "x" below "> foo" changes to "foo" as a newline rotates the history,
    // which moves "foo" up to the row "> foo" had: its own row did not
    // lose text.
    let stream = rotated_after(
        9,
        &[
            &[
                (Op::Write("> foo"), false),
                (Op::Newline, false),
                (Op::Write("x"), true),
            ],
            &[
                (Op::CarriageReturn, false),
                (Op::EraseLine(2), false),
                (Op::Write("foo"), false),
                (Op::Newline, false),
                (Op::Write("b"), true),
            ],
        ],
    );
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![Spoken::Summary { rows: 0..9 }]),
            says(vec![line(9, "> foo"), line(10, "x")]),
            holds(vec![line(10, "b")], &[(9, Reason::LostText)]),
        ])
    };
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(3, 9, "foo", Reason::LostText)]
    );
}

#[test]
fn growth_judged_against_a_line_the_rotation_moved_into_its_place_is_caught() {
    // "hel" grows to "hello wor", its last word held, as "hello wor" is
    // written whole on the row below; a newline then rotates the history,
    // moving the whole line up to the held line's place. Growth said of
    // the whole line says nothing new, so the hold is never resolved.
    let stream = rotated_after(
        9,
        &[
            &[(Op::Write("hel"), true)],
            &[
                (Op::Write("lo wor"), false),
                (Op::Newline, false),
                (Op::Write("hello wor"), true),
            ],
            &[(Op::Newline, false), (Op::Write("b"), true)],
        ],
    );
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![Spoken::Summary { rows: 0..9 }]),
            says(vec![line(9, "hel")]),
            holds(
                vec![growth(9, "lo "), line(10, "hello wor")],
                &[(9, Reason::UnfinishedWord)],
            ),
            says(vec![line(10, "b"), growth(9, "wor")]),
        ])
    };
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(3, 9, "hello wor", Reason::UnfinishedWord)]
    );
}

/// The lines of a flood of `count` lines of "cat" at rows from `from`, each
/// spoken.
fn cats(from: usize, count: usize) -> Vec<Spoken> {
    (1..=count)
        .map(|number| line(from + number - 1, &format!("cat{number}")))
        .collect()
}

#[test]
fn a_held_line_spoken_as_last_read_after_it_left_the_full_history_is_resolved() {
    // "abc" grows from "ab" with its word held, and the flood rotates it
    // out of the small terminal's full buffer before the next read, which
    // replaces its text: what is said of it as last read must still be
    // text a read showed.
    let stream = stream(&[
        (Op::Write("ab"), true),
        (Op::Write("c"), true),
        (Op::Newline, false),
        (
            Op::Flood {
                lines: 10,
                word: "cat",
            },
            true,
        ),
    ]);
    let script = |held: &str| {
        let mut flood = vec![Spoken::Held {
            text: held.to_owned(),
        }];
        flood.extend(cats(0, 10));
        Scripted {
            whole: true,
            ..Scripted::new(vec![
                Heard::default(),
                says(vec![line(0, "ab")]),
                holds(vec![], &[(0, Reason::UnfinishedWord)]),
                says(flood),
            ])
        }
    };
    assert_eq!(violations(&stream, &mut script("c")), []);
    assert_eq!(
        violations(&stream, &mut script("xyz")),
        [Violation::Unheld {
            read: 3,
            said: "xyz".to_owned()
        }]
    );
}

#[test]
fn a_held_line_spoken_without_its_change_does_not_resolve_its_hold() {
    // "70%" held as volatile, its change from "60%" the "7"; six lines push
    // it into the history, where its text stays, and the reader says only
    // "%" of it, which does not report the held line.
    let stream = stream(&[
        (Op::Write("50%"), true),
        (Op::CarriageReturn, false),
        (Op::Write("60%"), true),
        (Op::CarriageReturn, false),
        (Op::Write("70%"), true),
        (Op::Newline, false),
        (
            Op::Flood {
                lines: 6,
                word: "b",
            },
            true,
        ),
    ]);
    let script = |held: &str| {
        let mut flood = vec![Spoken::Held {
            text: held.to_owned(),
        }];
        flood.extend((1..=6).map(|number| line(number, &format!("b{number}"))));
        Scripted {
            whole: true,
            ..Scripted::new(vec![
                Heard::default(),
                says(vec![line(0, "50%")]),
                says(vec![redrawn(0, "60%")]),
                holds(vec![], &[(0, Reason::Volatile)]),
                says(flood),
            ])
        }
    };
    assert_eq!(violations(&stream, &mut script("70%")), []);
    assert_eq!(
        violations(&stream, &mut script("%")),
        [false_reason(3, 0, "70%", Reason::Volatile)]
    );
}

#[test]
fn the_reader_holding_every_line_of_a_flood_as_volatile_is_caught() {
    let mut expected: Vec<Violation> = (1..=10)
        .map(|line| false_reason(1, line - 1, &format!("a{line}"), Reason::Volatile))
        .collect();
    expected.extend(
        (1..=8).map(|line| false_reason(2, line + 1, &format!("b{line}"), Reason::Volatile)),
    );
    assert_eq!(violations(&flood(), &mut HoldsEveryLine), expected);
}
