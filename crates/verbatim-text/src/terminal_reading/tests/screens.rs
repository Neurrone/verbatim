//! The alternate screen, and a resize.

use verbatim_term_sim::Flavor;

use super::{Term, caret, line, quiet, says};
use crate::terminal_reading::{Settings, TerminalReader, Unit};
use crate::terminal_rows::{Anchor, Read, ReadStart, ReadText, hash};

#[test]
fn the_alternate_screen_speaks_what_it_shows_and_closing_it_speaks_the_shells_screen() {
    // A pager fills the alternate screen: a new screen, spoken. Closing it
    // brings back the main screen, a new screen too: its visible rows are
    // spoken, the row above them history, unspoken, as NVDA speaks the
    // shell's screen when a pager closes (`nv-con-pager.txt`; "Screens").
    let mut term = Term::new(20, 3, 10);
    term.write("m1\r\nm2\r\nm3\r\n$ ", 100);
    assert_eq!(
        term.write("\x1b[?1049h\x1b[Hfile one\r\nfile two\r\n:", 200),
        says(vec![line(0, "file one"), line(1, "file two"), line(2, ":")])
    );
    assert_eq!(
        term.write("\x1b[?1049l", 300),
        says(vec![line(1, "m2"), line(2, "m3"), line(3, "$")])
    );
}

#[test]
fn windows_terminals_clear_leaving_a_shortened_copy_of_the_line_before_says_the_prompt() {
    // Windows Terminal's clear erases the screen and the history and leaves
    // the prompt, a shortened copy of the line the clear was typed on: the
    // document shrank, so the read's start is refused, no row of the last
    // read is kept, and a new screen pairs nothing, so the prompt is new
    // ("Screens"; NVDA's capture in `*_typing`).
    let mut term = Term::of(Flavor::WindowsTerminal, 20, 3, 10, Settings::default());
    term.write("a\r\nb\r\nready> one\r\nout\r\nready> cls", 100);
    assert_eq!(
        term.write("\x1b[H\x1b[2J\x1b[3Jready> ", 200),
        says(vec![line(0, "ready>")])
    );
}

// "Starting again": resizing.

/// A read of a screen of `lines`, `width` cells wide, with nothing above
/// it, the caret on `caret` at `column`.
/// A read's text set to `text`, as the screen and from the document's
/// start, its caret on the last row.
trait WithText {
    fn with_text(self, text: &str) -> Self;
}

impl WithText for Read {
    fn with_text(self, text: &str) -> Self {
        Read {
            text: ReadText::unpadded(text),
            screen: text.to_owned(),
            first_row: text.split("\r\n").next().unwrap_or_default().to_owned(),
            caret_rows_to_end: 1,
            ..self
        }
    }
}

pub(super) fn screen_read(
    lines: &[&str],
    width: usize,
    caret: usize,
    column: usize,
    at_ms: u64,
) -> Read {
    let padded: Vec<String> = lines.iter().map(|line| format!("{line:width$}")).collect();
    let text = padded.join("\r\n");
    Read {
        text: ReadText::unpadded(&text),
        screen: text,
        start: ReadStart::Kept,
        at_document_start: true,
        alternate: true,
        first_row: padded[0].clone(),
        caret_rows_to_end: u32::try_from(lines.len() - caret).expect("a small screen"),
        caret_line: padded[caret].clone(),
        caret_column: column,
        at_ms,
        above: 0,
    }
}

#[test]
fn a_resize_speaks_nothing_but_the_caret_line_when_it_changed() {
    let mut reader = TerminalReader::new(Settings::default());
    reader.read(&screen_read(&["abc", "$ x"], 10, 1, 3, 0), false, None);
    let mut quiet_step = reader.read(&screen_read(&["abc", "$ x"], 20, 1, 3, 100), false, None);
    quiet_step.outcome = None;
    assert_eq!(quiet_step, quiet(None));
    let mut spoken = reader.read(&screen_read(&["abc", "$ y"], 30, 1, 3, 200), false, None);
    spoken.outcome = None;
    assert_eq!(spoken, says(vec![caret(1, Unit::Line, "$ y")]));
}

#[test]
fn a_resize_moves_the_review_cursor_only_when_the_caret_left_its_column() {
    // A resize keeps no row, so the alignment cannot carry the last read's
    // caret: a caret at the same column along its line did not move, and
    // one at another column did ("The review anchor").
    let mut reader = TerminalReader::new(Settings::default());
    reader.read(&screen_read(&["abc", "$ x"], 10, 1, 3, 0), false, None);
    let kept = reader.read(&screen_read(&["abc", "$ x"], 20, 1, 3, 100), false, None);
    assert!(!kept.followed, "the caret kept its column");
    let moved = reader.read(&screen_read(&["abc", "$ x"], 30, 1, 1, 200), false, None);
    assert!(moved.followed, "the caret left its column");
}

#[test]
fn a_resize_keeps_the_review_cursors_character_within_its_line() {
    // The review cursor on "m", on a wrapped line's second row: the line
    // rewrapped onto one row keeps it on "m" ("Starting again").
    let read = |rows: [&str; 3], width: usize, at_ms: u64| {
        let lines: Vec<String> = rows
            .iter()
            .map(|line| {
                let cells = line.len().div_ceil(width).max(1) * width;
                format!("{line:cells$}")
            })
            .collect();
        Read {
            caret_line: lines[2].clone(),
            ..screen_read(&["x"], width, 0, 3, at_ms)
        }
        .with_text(&lines.join("\r\n"))
    };
    let mut reader = TerminalReader::new(Settings::default());
    reader.read(&read(["abcdefghijklmn", "zz", "$ x"], 10, 0), false, None);
    let anchor = reader.memory().anchor(1, 2).expect("the row is kept");
    let place = reader.memory_mut().add_place(anchor);
    reader.read(&read(["abcdefghijklmn", "zz", "$ x"], 20, 100), false, None);
    assert_eq!(
        reader.memory().place(place),
        Some(Anchor {
            row: 0,
            column: 12,
            line_hash: hash("abcdefghijklmn")
        })
    );
}

// "The focus": focus.
