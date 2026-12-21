//! The oracle checked against readers whose faults are known: deliberately flawed
//! readers, a silent one, ones that miscount or misplace, and ones that
//! withhold lines for reasons whose premise is false, are caught on fixed
//! streams, with exactly the violations their faults cause; readers whose
//! reasons are true pass; and a reader that reports from the ground truth
//! by text passes those streams, random streams, every short stream of the
//! tiny alphabet and the conformance corpus.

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

use proptest::prelude::*;
use verbatim_term_sim::conformance::{self, Half, Stream, history};
use verbatim_term_sim::oracle::{
    Heard, Op, Reason, Size, TINY_ALPHABET, Violation, every_stream, random_config, random_steps,
    stream,
};
use verbatim_term_sim::{Flavor, Query};

use readers::{ClaimsEveryChange, CountsEveryRow, SameCoordinate, Scripted, Silent, TextDiff};
use rig::{
    corpus_size, corpus_stream, false_reason, flood, footer, growth, holds, line, missed, reprint,
    rewritten, says, scroll, truth_violations, violations, violations_in,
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
fn the_text_diff_reader_misses_the_lines_a_flood_rotated_above_its_kept_start() {
    assert_eq!(
        violations(
            &flood(),
            &mut TextDiff {
                query: Query::default(),
                previous: Vec::new()
            }
        ),
        [
            missed(2, 2, "b1"),
            missed(2, 3, "b2"),
            missed(2, 4, "b3"),
            missed(2, 5, "b4"),
        ]
    );
}

#[test]
fn a_silent_reader_misses_plain_output() {
    assert_eq!(
        violations(&scroll(), &mut Silent),
        [
            missed(1, 0, "a"),
            missed(1, 1, "b"),
            missed(1, 2, "c"),
            missed(1, 3, "d"),
            missed(1, 4, "e"),
            missed(2, 5, "f"),
        ]
    );
}

#[test]
fn a_silent_reader_misses_inks_frames_and_the_line_streamed_over_them() {
    // The first frame is new; the frame redrawn on the same rows is not,
    // nor the frame drawn a row lower below the streamed line, which is
    // new; the frame drawn again after a read found it erased is new only
    // where its cost changed.
    assert_eq!(
        violations_in(&corpus_stream("ink"), corpus_size(), &mut Silent),
        [
            missed(1, 0, "------"),
            missed(1, 1, "> input"),
            missed(1, 2, "cost $1"),
            missed(3, 0, "streamed line"),
            missed(5, 3, "cost $2"),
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
fn a_spinner_claimed_for_a_changed_word_is_caught_and_one_for_a_symbol_is_not() {
    assert_eq!(
        violations(
            &rewritten(&["- cat", "| cat", "| dog"]),
            &mut ClaimsEveryChange::new(Reason::Spinner)
        ),
        [false_reason(3, 0, "| dog", Reason::Spinner)]
    );
}

#[test]
fn a_spinner_claimed_for_a_counters_tick_is_caught() {
    assert_eq!(
        violations(
            &rewritten(&["5s", "6s"]),
            &mut ClaimsEveryChange::new(Reason::Spinner)
        ),
        [false_reason(2, 0, "6s", Reason::Spinner)]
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
fn a_line_repeating_a_text_on_the_screen_may_be_reported_once() {
    let stream = stream(&[(Op::Write("ok\r\n"), true), (Op::Write("ok\r\n"), true)]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "ok")]),
        says(vec![line(1, "ok"), line(1, "ok")]),
    ]);
    assert_eq!(
        violations(&stream, &mut reader),
        [Violation::Repeated {
            read: 2,
            row: 1,
            text: "ok".to_owned()
        }]
    );
}

#[test]
fn a_line_starting_above_the_read_is_reported_from_the_reads_first_row() {
    let long = "x".repeat(70);
    let stream = Stream {
        about: "a line of 70 characters, longer than the screen".to_owned(),
        chunks: vec![long.clone().into()],
        at_ms: Vec::new(),
    };
    // The screen holds the line's last 58 characters.
    let mut reader = Scripted::new(vec![Heard::default(), says(vec![line(0, &long[12..])])]);
    assert_eq!(violations(&stream, &mut reader), []);
    assert_eq!(violations(&stream, &mut Silent), [missed(1, 0, &long)]);
}

#[test]
fn a_line_joined_to_a_row_of_spaces_above_it_is_not_new() {
    // The console host marks a row filled to its last column as wrapping,
    // spaces included, so the row of spaces joins the line below it.
    let stream = Stream {
        about: "a line, then a row of spaces written above it".to_owned(),
        chunks: vec!["\r\nab".into(), format!("\x1b[H{}", " ".repeat(12)).into()],
        at_ms: Vec::new(),
    };
    let mut reader = Scripted::new(vec![Heard::default(), says(vec![line(1, "ab")])]);
    assert_eq!(violations(&stream, &mut reader), []);
}

/// A line of 14 characters on the tiny terminal, which fills its buffer,
/// then `more`.
fn rotated(more: &str) -> Stream {
    Stream {
        about: format!("a line filling the tiny buffer, then {more:?}"),
        chunks: vec!["cdefgcdefgcdef".into(), more.into()],
        at_ms: Vec::new(),
    }
}

#[test]
fn a_line_whose_start_left_the_history_is_not_new() {
    let mut reader = Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "cdefgcdefgcdef")]),
        ])
    };
    assert_eq!(violations_in(&rotated("\r\n"), Size::TINY, &mut reader), []);
}

#[test]
fn a_line_whose_start_left_the_history_grows_from_what_is_left() {
    let script = |grown: Heard| Scripted {
        whole: true,
        ..Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "cdefgcdefgcdef")]),
            grown,
        ])
    };
    assert_eq!(
        violations_in(
            &rotated("ghij"),
            Size::TINY,
            &mut script(says(vec![growth(0, "ghij")]))
        ),
        []
    );
    assert_eq!(
        violations_in(&rotated("ghij"), Size::TINY, &mut script(Heard::default())),
        [missed(2, 0, "gcdefgcdefghij")]
    );
}

#[test]
fn a_review_position_is_not_judged_where_the_history_was_erased() {
    // Erasing the history looks like the alternate screen opening, where
    // the review position goes to the caret ("Screens").
    let lines = "a\r\nb\r\nc\r\nd\r\ne\r\nf";
    let reviewed = |second: Op| {
        let mut reader = Scripted::new(vec![
            Heard::default(),
            Heard {
                review: Some(1),
                ..says(vec![
                    line(0, "b"),
                    line(1, "c"),
                    line(2, "d"),
                    line(3, "e"),
                    line(4, "f"),
                ])
            },
            Heard {
                review: Some(4),
                ..Heard::default()
            },
            Heard {
                review: Some(4),
                ..Heard::default()
            },
        ]);
        violations(
            &stream(&[(Op::Write(lines), true), (second, true)]),
            &mut reader,
        )
    };
    assert_eq!(reviewed(Op::ClearHistory), [missed(1, 0, "a")]);
    assert_eq!(
        reviewed(Op::Write("")),
        [
            missed(1, 0, "a"),
            Violation::ReviewMoved {
                read: 2,
                went: 1,
                said: Some(4)
            }
        ]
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

#[test]
fn the_ground_truth_reader_passes_every_stream_of_four_tiny_operations() {
    let streams = every_stream(&TINY_ALPHABET, 4);
    let failures: Vec<(String, Flavor, Vec<Violation>)> = streams
        .iter()
        .flat_map(|stream| {
            [Flavor::ConsoleHost, Flavor::WindowsTerminal].map(|flavor| {
                (
                    stream.about.clone(),
                    flavor,
                    truth_violations(stream, flavor, Size::TINY),
                )
            })
        })
        .filter(|(_, _, violations)| !violations.is_empty())
        .collect();
    assert_eq!(failures, []);
}

/// The ground truth reader has no violation over `half` of the corpus in
/// `flavor`. Each half in each flavor is a test of its own, so that none
/// is long.
fn truth_passes_the_corpus(flavor: Flavor, half: Half) {
    let corpus = conformance::half(half);
    assert!(!corpus.is_empty(), "the corpus has no streams");
    let size = Size {
        width: 120,
        height: 30,
        history: history(flavor),
    };
    let failures: Vec<(String, Vec<Violation>)> = corpus
        .iter()
        .map(|(name, stream)| (name.clone(), truth_violations(stream, flavor, size)))
        .filter(|(_, violations)| !violations.is_empty())
        .collect();
    assert_eq!(failures, []);
}

#[test]
fn the_ground_truth_reader_passes_the_corpus_s_odd_streams_in_the_console_host() {
    truth_passes_the_corpus(Flavor::ConsoleHost, Half::Odd);
}

#[test]
fn the_ground_truth_reader_passes_the_corpus_s_even_streams_in_the_console_host() {
    truth_passes_the_corpus(Flavor::ConsoleHost, Half::Even);
}

#[test]
fn the_ground_truth_reader_passes_the_corpus_s_odd_streams_in_windows_terminal() {
    truth_passes_the_corpus(Flavor::WindowsTerminal, Half::Odd);
}

#[test]
fn the_ground_truth_reader_passes_the_corpus_s_even_streams_in_windows_terminal() {
    truth_passes_the_corpus(Flavor::WindowsTerminal, Half::Even);
}

/// Random streams, from the oracle's fixed configuration: run by a
/// `TestRunner` built from it rather than by the `proptest!` macro, which
/// the determinism rule leaves out of the crates on a reducer's path.
#[test]
fn the_ground_truth_reader_passes_random_streams() {
    let mut runner = proptest::test_runner::TestRunner::new(random_config());
    let result = runner.run(
        &(random_steps(), any::<bool>()),
        |(steps, windows_terminal)| {
            let flavor = if windows_terminal {
                Flavor::WindowsTerminal
            } else {
                Flavor::ConsoleHost
            };
            prop_assert_eq!(truth_violations(&stream(&steps), flavor, Size::SMALL), []);
            Ok(())
        },
    );
    if let Err(failure) = result {
        panic!("{failure}");
    }
}
