//! A held row followed as the history grows and rotates, and a line printed
//! again after its text left the buffer.

use verbatim_term_sim::conformance::Stream;
use verbatim_term_sim::oracle::{Heard, Op, Reason, Spoken, Violation, stream};

use crate::readers::{HoldsEveryLine, Scripted};
use crate::rig::{false_reason, flood, growth, holds, line, redrawn, rewritten, says, violations};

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
fn a_volatile_row_held_until_it_settles_is_accepted() {
    assert_eq!(
        violations(
            &rewritten(&["50%", "60%", "70%", "80%"]),
            &mut Scripted::new(volatile(says(vec![redrawn(0, "80%")])))
        ),
        []
    );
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

#[test]
fn a_held_row_whose_text_leaves_the_buffer_is_resolved() {
    // The flood fills the buffer from no history, so one consistent
    // explanation writes it over the held row, whose text is replaced while
    // unreported (principle 5).
    let stream = stream(&[
        (Op::Write("50%"), true),
        (Op::CarriageReturn, false),
        (Op::Write("60%"), true),
        (Op::CarriageReturn, false),
        (Op::Write("70%"), true),
        (Op::Newline, false),
        (
            Op::Flood {
                lines: 12,
                word: "b",
            },
            true,
        ),
    ]);
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "50%")]),
            says(vec![redrawn(0, "60%")]),
            holds(vec![], &[(0, Reason::Volatile)]),
            says(vec![Spoken::Summary { rows: 0..10 }]),
        ])
    };
    assert_eq!(violations(&stream, &mut reader), []);
}

#[test]
fn a_volatile_row_held_and_said_at_the_same_read_needs_no_later_report() {
    // As a reader says a held row at once when it has scrolled above the
    // screen.
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "50%")]),
        says(vec![redrawn(0, "60%")]),
        holds(vec![redrawn(0, "70%")], &[(0, Reason::Volatile)]),
    ]);
    assert_eq!(
        violations(&rewritten(&["50%", "60%", "70%"]), &mut reader),
        []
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
fn a_volatile_row_rewritten_as_the_full_history_rotates_is_followed_up() {
    // "50%" changes to "60%", then to "70%" just before a newline rotates
    // the history, which moves the row up from row 10 to row 9.
    let stream = rotated_after(
        10,
        &[
            &[(Op::Write("50%"), true)],
            &[
                (Op::CarriageReturn, false),
                (Op::EraseLine(2), false),
                (Op::Write("60%"), true),
            ],
            &[
                (Op::CarriageReturn, false),
                (Op::EraseLine(2), false),
                (Op::Write("70%"), false),
                (Op::Newline, false),
                (Op::Write("b"), true),
            ],
        ],
    );
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![Spoken::Summary { rows: 0..10 }]),
            says(vec![line(10, "50%")]),
            says(vec![redrawn(10, "60%")]),
            holds(vec![line(10, "b")], &[(9, Reason::Volatile)]),
            says(vec![redrawn(9, "70%")]),
        ])
    };
    assert_eq!(violations(&stream, &mut reader), []);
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
fn a_volatile_row_rewritten_as_the_history_grows_is_followed() {
    // "50%" on the screen's last row changes to "60%", then to "70%" just
    // before a newline grows the history, which moves the screen down a
    // row while the row keeps its coordinate.
    let stream = stream(&[
        (Op::Write("a\r\nb\r\nc\r\nd\r\n50%"), true),
        (Op::CarriageReturn, false),
        (Op::EraseLine(2), false),
        (Op::Write("60%"), true),
        (Op::CarriageReturn, false),
        (Op::EraseLine(2), false),
        (Op::Write("70%"), false),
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
                line(3, "d"),
                line(4, "50%"),
            ]),
            says(vec![redrawn(4, "60%")]),
            holds(vec![line(5, "e")], &[(4, Reason::Volatile)]),
            says(vec![redrawn(4, "70%")]),
        ])
    };
    assert_eq!(violations(&stream, &mut reader), []);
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
fn a_volatile_row_moved_with_its_neighbours_or_alone_is_accepted() {
    // "1s" between "a" and ">" changes to "2s"; then a row inserted above
    // it pushes it and ">" down a row, "b" is written in the new row and
    // "2s" changes to "3s". Any pairing of the screen's rows is a
    // consistent explanation (principle 5), so "3s" is the row of "2s"
    // changed again however the rows around it moved.
    let changed = [
        (Op::Write("a\r\n1s\r\n>"), true),
        (Op::MoveTo { row: 2, column: 1 }, false),
        (Op::Rewrite("2s"), true),
    ];
    let mut moved = changed.to_vec();
    moved.extend([
        (Op::InsertRows(1), false),
        (Op::Write("b"), false),
        (Op::MoveTo { row: 3, column: 1 }, false),
        (Op::Rewrite("3s"), true),
    ]);
    // "b" written over "2s", and "3s" over ">": by text, "2s" vanished,
    // and one pairing makes "3s" its row.
    let mut alone = changed.to_vec();
    alone.extend([
        (Op::Rewrite("b"), false),
        (Op::MoveTo { row: 3, column: 1 }, false),
        (Op::Rewrite("3s"), true),
    ]);
    let script = || {
        Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "a"), line(1, "1s"), line(2, ">")]),
            says(vec![redrawn(1, "2s")]),
            holds(
                vec![line(1, "b"), redrawn(2, "3s")],
                &[(2, Reason::Volatile)],
            ),
        ])
    };
    assert_eq!(violations(&stream(&moved), &mut script()), []);
    assert_eq!(violations(&stream(&alone), &mut script()), []);
}

#[test]
fn a_row_that_lost_text_as_the_full_history_rotates_is_followed_up() {
    // "> foo" loses its marker just before a newline rotates the history,
    // which moves it up from row 9 to row 8, where "y" was; its old text
    // is still on the screen as often, so no line vanished.
    let stream = rotated_after(
        7,
        &[
            &[
                (Op::Write("> foo"), false),
                (Op::Newline, false),
                (Op::Write("y"), false),
                (Op::Newline, false),
                (Op::Write("> foo"), false),
                (Op::Newline, false),
                (Op::Write("x"), true),
            ],
            &[
                (Op::MoveRows(-1), false),
                (Op::CarriageReturn, false),
                (Op::EraseLine(2), false),
                (Op::Write("  foo"), false),
                (Op::MoveRows(1), false),
                (Op::Newline, false),
                (Op::Write("> foo"), true),
            ],
        ],
    );
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![Spoken::Summary { rows: 0..7 }]),
            says(vec![
                line(7, "> foo"),
                line(8, "y"),
                line(9, "> foo"),
                line(10, "x"),
            ]),
            holds(vec![], &[(8, Reason::LostText)]),
        ])
    };
    assert_eq!(violations(&stream, &mut reader), []);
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
fn a_line_carried_through_the_full_historys_rotation_grows_from_what_was_said_of_it() {
    // "hel" grows to "hello wor", its last word held, as "hello wor" is
    // written whole on the row above; a newline then rotates the history,
    // moving both up a row, and the growth that completes the held line is
    // judged against what was said of that line, not of the line that
    // moved into its place.
    let stream = rotated_after(
        9,
        &[
            &[(Op::Newline, false), (Op::Write("hel"), true)],
            &[
                (Op::Write("lo wor"), false),
                (Op::MoveRows(-1), false),
                (Op::CarriageReturn, false),
                (Op::Write("hello wor"), true),
            ],
            &[
                (Op::MoveRows(1), false),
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
            says(vec![line(10, "hel")]),
            holds(
                vec![line(9, "hello wor"), growth(10, "lo ")],
                &[(10, Reason::UnfinishedWord)],
            ),
            says(vec![line(10, "b"), growth(9, "wor")]),
        ])
    };
    assert_eq!(violations(&stream, &mut reader), []);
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
fn a_line_printed_again_after_its_text_left_the_full_history_may_be_reported() {
    // "dog" leaves the small terminal's full buffer of eleven rows as the
    // flood rotates it, and is printed again on the last row.
    let stream = stream(&[
        (Op::Write("dog"), false),
        (Op::Newline, true),
        (
            Op::Flood {
                lines: 10,
                word: "cat",
            },
            false,
        ),
        (Op::Write("dog"), true),
    ]);
    let mut again = cats(0, 10);
    again.push(line(10, "dog"));
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "dog")]),
            says(again),
        ])
    };
    assert_eq!(violations(&stream, &mut reader), []);
}

#[test]
fn a_line_printed_again_after_its_text_was_erased_with_the_history_may_be_reported() {
    // Clearing the screen pushes "ok" into the history, which is then
    // erased, and "ok" is printed again on the cleared screen.
    let stream = stream(&[
        (Op::Write("ok"), false),
        (Op::Clear, true),
        (Op::ClearHistory, false),
        (Op::Write("ok"), true),
    ]);
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "ok")]),
            says(vec![line(0, "ok")]),
        ])
    };
    assert_eq!(violations(&stream, &mut reader), []);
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
