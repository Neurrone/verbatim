//! The oracle checked against readers whose faults are known, one test for
//! each kind of fault it finds: readers that miss, miscount or misplace, and
//! ones that withhold lines for reasons whose premise is false, are caught on
//! fixed streams, with exactly the violations their faults cause. A reader
//! that reports from the ground truth by text passes the fixed streams. That
//! the oracle accepts what is true elsewhere is shown by the terminal reading
//! rules, which pass it over the corpus, the random streams and every short
//! stream (`crates/verbatim-text/tests/terminal_oracle.rs`).

// Test code may panic, index, cast and compute freely.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod held;
mod lost_text;
mod readers;
mod rig;
mod volatile;

use verbatim_term_sim::Flavor;
use verbatim_term_sim::oracle::{Heard, Op, Reason, Size, Violation, stream};

use readers::{ClaimsEveryChange, CountsEveryRow, SameCoordinate, Scripted};
use rig::{
    false_reason, flood, footer, holds, line, missed, reprint, rewritten, says, scroll,
    truth_violations, violations,
};

#[test]
fn the_same_coordinate_reader_repeats_mismaps_and_moves_its_review_with_a_scroll() {
    let repeated = |row: usize, text: &str| Violation::Repeated {
        read: 2,
        row,
        text: text.to_owned(),
    };
    let mismapped = |row: usize, went: usize| Violation::Mismapped {
        read: 2,
        row,
        went,
        said: Some(row),
    };
    assert_eq!(
        violations(
            &scroll(),
            &mut SameCoordinate {
                previous: Vec::new()
            }
        ),
        [
            repeated(0, "c"),
            repeated(1, "d"),
            repeated(2, "e"),
            mismapped(2, 0),
            mismapped(3, 1),
            mismapped(4, 2),
            Violation::ReviewMoved {
                read: 2,
                went: 2,
                said: Some(4)
            },
        ]
    );
}

#[test]
fn the_same_coordinate_reader_misses_the_lines_a_flood_pushed_into_the_history() {
    assert_eq!(
        violations(
            &flood(),
            &mut SameCoordinate {
                previous: Vec::new()
            }
        ),
        [
            missed(1, 0, "a1"),
            missed(1, 1, "a2"),
            missed(1, 2, "a3"),
            missed(1, 3, "a4"),
            missed(1, 4, "a5"),
            missed(1, 5, "a6"),
            missed(2, 2, "b1"),
            missed(2, 3, "b2"),
            missed(2, 4, "b3"),
            missed(2, 5, "b4"),
        ]
    );
}

#[test]
fn a_summary_naming_a_wrapped_lines_second_row_or_a_row_past_the_read_is_caught() {
    let stream = stream(&[(Op::Write("wrapping-word"), false), (Op::Newline, true)]);
    let not_a_line = |read: usize, row: usize| Violation::NotALine { read, row };
    // The last read, after the quiet period, counts the line again.
    assert_eq!(
        violations(&stream, &mut CountsEveryRow),
        [
            not_a_line(0, 1),
            not_a_line(1, 1),
            not_a_line(1, 3),
            Violation::Repeated {
                read: 2,
                row: 0,
                text: "wrapping-word".to_owned()
            },
            not_a_line(2, 1),
            not_a_line(2, 3),
        ]
    );
}

#[test]
fn a_spinner_claimed_for_a_changed_word_or_a_counters_tick_is_caught_and_one_for_a_symbol_is_not() {
    assert_eq!(
        violations(
            &rewritten(&["- cat", "| cat", "| dog", "5 dog", "6 dog"]),
            &mut ClaimsEveryChange::new(Reason::Spinner)
        ),
        [
            false_reason(3, 0, "| dog", Reason::Spinner),
            false_reason(4, 0, "5 dog", Reason::Spinner),
            false_reason(5, 0, "6 dog", Reason::Spinner),
        ]
    );
}

#[test]
fn one_vanished_line_justifies_one_spinner_only() {
    let stream = stream(&[
        (Op::Write("- a"), true),
        (Op::MoveTo { row: 1, column: 1 }, false),
        (Op::Write("| a\r\n| a"), true),
    ]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "- a")]),
        holds(vec![], &[(0, Reason::Spinner), (1, Reason::Spinner)]),
    ]);
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(2, 1, "| a", Reason::Spinner)]
    );
}

#[test]
fn a_spinner_claimed_beside_its_unchanged_line_is_caught() {
    let stream = stream(&[(Op::Write("- a\r\n"), true), (Op::Write("| a"), true)]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "- a")]),
        holds(vec![], &[(1, Reason::Spinner)]),
    ]);
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(2, 1, "| a", Reason::Spinner)]
    );
}

#[test]
fn a_review_position_outside_the_document_is_caught() {
    // The review position is on a row of the read or of the history above
    // it, down to the document's first row: here "a", the one row above the
    // read.
    let reviewed = |review: isize| {
        let mut reader = Scripted::new(vec![
            Heard::default(),
            Heard {
                review: Some(review),
                ..says(vec![
                    line(0, "b"),
                    line(1, "c"),
                    line(2, "d"),
                    line(3, "e"),
                    line(4, "f"),
                ])
            },
        ]);
        violations(
            &stream(&[(Op::Write("a\r\nb\r\nc\r\nd\r\ne\r\nf"), true)]),
            &mut reader,
        )
    };
    assert_eq!(reviewed(-1), [missed(1, 0, "a")]);
    assert_eq!(
        reviewed(-2),
        [
            missed(1, 0, "a"),
            Violation::ReviewOutside { read: 1, row: -2 }
        ]
    );
    assert_eq!(
        reviewed(5),
        [
            missed(1, 0, "a"),
            Violation::ReviewOutside { read: 1, row: 5 }
        ]
    );
}

#[test]
fn the_ground_truth_reader_passes_the_fixed_streams() {
    let fixed = [
        ("scroll", scroll()),
        ("footer", footer()),
        ("flood", flood()),
        ("reprint", reprint()),
        ("rewritten", rewritten(&["- cat", "| cat", "| dog"])),
    ];
    let failures: Vec<(&str, Vec<Violation>)> = fixed
        .iter()
        .map(|(name, stream)| {
            (
                *name,
                truth_violations(stream, Flavor::ConsoleHost, Size::SMALL),
            )
        })
        .filter(|(_, violations)| !violations.is_empty())
        .collect();
    assert_eq!(failures, []);
}
