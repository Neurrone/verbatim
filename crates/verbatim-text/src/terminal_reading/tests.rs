//! The reading rules, one rule of `books/dev/src/explanation/design/terminal-model.md`, "Reading
//! rules", or one case of "Evidence", each: a stream written into the
//! simulated terminal, read as the outpost reads it at the times given,
//! with keys as they reach the program, and the speech, the lines withheld
//! and the timer asserted whole.

mod changed_rows;
mod colours;
mod holds;
mod keys;
mod programs;
mod restored;
mod screens;

use verbatim_term_sim::{Flavor, Query, Terminal};

use super::{
    ColourRun, KEY_WINDOW_MS, Key, KeyKind, KeyTag, Reason, Settings, Speech, Step, TerminalReader,
    Unit, Withheld,
};
use crate::terminal_rows::{Anchor, Lost, Read, ReadStart, ReadText, Text, hash};

/// The start of a read of `snapshot` asked with `query`, as a reader that
/// keeps the memory's start answers it.
fn start_of(query: &Query, snapshot: &verbatim_term_sim::Snapshot) -> ReadStart {
    ReadStart::answered(
        query.start.is_some(),
        usize::try_from(query.above).expect("a few rows"),
        snapshot.from_start,
        snapshot.rows_above,
    )
}

/// A terminal read as the outpost reads it: each read starts where the last
/// said, a screen above it, a count read is taken when the reader asks,
/// and every read in a key's window takes the screen's colours.
struct Term {
    terminal: Terminal,
    reader: TerminalReader,
    query: Query,
    /// Whether the last read moved the review position to the caret.
    followed: bool,
    /// The place Core would keep for the review position: minted at the
    /// caret of each read that followed it, as Core mints it.
    review: Option<u64>,
    /// The keys' windows joined, from the first key's time to the last
    /// window's end: a read within it takes the screen's colours.
    colours_window: Option<(u64, u64)>,
    /// How many characters past the caret the next read finds it, as a
    /// read whose caret was read after the terminal wrote what its text
    /// does not show yet.
    caret_ahead: usize,
}

impl Term {
    /// A console host terminal of `width` by `height` with `history` rows,
    /// read once at time 0 before anything is written.
    fn new(width: usize, height: usize, history: usize) -> Self {
        Self::with(width, height, history, Settings::default())
    }

    fn with(width: usize, height: usize, history: usize, settings: Settings) -> Self {
        Self::of(Flavor::ConsoleHost, width, height, history, settings)
    }

    /// A terminal of `flavor`, read once at time 0 as `new` reads it.
    fn of(flavor: Flavor, width: usize, height: usize, history: usize, settings: Settings) -> Self {
        let mut term = Self {
            terminal: Terminal::new(flavor, width, height, history),
            reader: TerminalReader::new(settings),
            query: Query::default(),
            followed: false,
            review: None,
            colours_window: None,
            caret_ahead: 0,
        };
        let first = term.read(0);
        assert_eq!(first, quiet(None), "the first read speaks nothing");
        term
    }

    /// Writes `bytes` and reads at `at_ms`.
    fn write(&mut self, bytes: &str, at_ms: u64) -> Step {
        self.terminal.write(bytes.as_bytes());
        self.read(at_ms)
    }

    /// Writes `bytes` and reads at `at_ms` with the screen's colours, as a
    /// read in a key's window does.
    fn write_coloured(&mut self, bytes: &str, at_ms: u64) -> Step {
        self.terminal.write(bytes.as_bytes());
        let colours = self.colours();
        self.take(at_ms, false, Some(&colours))
    }

    /// The screen's colours as the read program gives them.
    fn colours(&self) -> Vec<Vec<ColourRun>> {
        self.terminal
            .colours()
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|run| ColourRun {
                        column: run.column,
                        length: run.length,
                        foreground: run.foreground,
                        background: run.background,
                    })
                    .collect()
            })
            .collect()
    }

    fn read(&mut self, at_ms: u64) -> Step {
        self.take(at_ms, false, None)
    }

    /// One read at `at_ms` without the screen's colours, even in a key's
    /// window, as the outpost takes one before Core's request for them
    /// comes.
    fn read_colourless(&mut self, at_ms: u64) -> Step {
        let window = self.colours_window.take();
        let step = self.take(at_ms, false, None);
        self.colours_window = window;
        step
    }

    /// One read at `at_ms`, read again as a count read when asked, with
    /// `colours`, or the screen's own when a key's window holds it.
    fn take(&mut self, at_ms: u64, waited: bool, colours: Option<&[Vec<ColourRun>]>) -> Step {
        let due = (colours.is_none()
            && self.colours_window.is_some_and(|(_, until)| at_ms <= until))
        .then(|| self.colours());
        let colours = colours.or(due.as_deref());
        let mut query = self.query;
        let mut taken = 0;
        loop {
            let snapshot = self.terminal.snapshot(&query).expect("a simulated read");
            taken += 1;
            let read = Read {
                text: ReadText::unpadded(&snapshot.text),
                start: start_of(&query, &snapshot),
                screen: snapshot.screen,
                at_document_start: snapshot.at_document_start,
                alternate: snapshot.alternate,
                first_row: snapshot.first_row,
                caret_rows_to_end: snapshot.caret_rows_to_end,
                caret_line: snapshot.caret_line,
                caret_column: snapshot.caret_column + std::mem::take(&mut self.caret_ahead),
                at_ms,
                above: usize::try_from(snapshot.above).expect("a few rows"),
            };
            let step = self.reader.read(&read, waited, colours);
            let screen_rows = u32::try_from(
                step.outcome
                    .as_ref()
                    .expect("every read has an outcome")
                    .height,
            )
            .expect("a small screen");
            if step.count_read {
                assert_eq!(taken, 1, "a count read is read at most once");
                query = Query {
                    count: true,
                    ..query
                };
                continue;
            }
            if step.history_block {
                assert_eq!(taken, 1, "a first read is read again at most once");
                query = Query {
                    start: None,
                    screen_rows,
                    count: false,
                    above: screen_rows,
                };
                continue;
            }
            self.query = Query {
                start: Some(snapshot.next_start),
                screen_rows,
                count: false,
                above: u32::try_from(self.reader.memory().above()).expect("a small screen"),
            };
            // Whether the review position followed is asserted beside where
            // it is ([`Term::review`]).
            self.followed = step.followed;
            if step.followed
                && let Some(caret) = self.reader.memory().caret()
            {
                self.put_review(caret.row, caret.column);
            }
            return Step {
                outcome: None,
                followed: false,
                ..step
            };
        }
    }

    fn key(&mut self, kind: KeyKind, at_ms: u64) -> Step {
        let until = at_ms + KEY_WINDOW_MS;
        self.colours_window = Some(match self.colours_window {
            Some((from, last)) if at_ms <= last => (from, last.max(until)),
            _ => (at_ms, until),
        });
        self.reader.key(Key {
            kind,
            at_ms,
            tag: KeyTag::default(),
        })
    }

    fn typed(&mut self, text: &str, at_ms: u64) -> Step {
        self.key(KeyKind::Typed(text.to_owned()), at_ms)
    }

    /// The row the review position is on.
    fn review(&self) -> Option<isize> {
        let place = self.review?;
        self.reader.memory().place(place).map(|anchor| anchor.row)
    }

    /// Puts the review position on row `row` of the last read at `column`,
    /// as a review command or a follow leaves it: a place in place of the
    /// last.
    fn put_review(&mut self, row: usize, column: usize) {
        let memory = self.reader.memory_mut();
        if let Some(old) = self.review.take() {
            memory.drop_place(old);
        }
        self.review = memory
            .anchor(row, column)
            .map(|anchor| memory.add_place(anchor));
    }
}

/// A step that says and withholds `speech` and `withheld`, with `timer`.
fn step(speech: Vec<Speech>, withheld: Vec<Withheld>, timer: Option<u64>) -> Step {
    Step {
        speech,
        withheld,
        timer,
        count_read: false,
        history_block: false,
        outcome: None,
        followed: false,
    }
}

fn says(speech: Vec<Speech>) -> Step {
    step(speech, Vec::new(), None)
}

fn quiet(timer: Option<u64>) -> Step {
    step(Vec::new(), Vec::new(), timer)
}

fn line(row: usize, text: &str) -> Speech {
    Speech::Line {
        row,
        text: Text::from(text),
    }
}

fn growth(row: usize, text: &str) -> Speech {
    Speech::Growth {
        row,
        text: text.to_owned(),
    }
}

fn changed(row: usize, text: &str) -> Speech {
    Speech::Changed {
        row,
        text: text.to_owned(),
    }
}

fn answer(row: usize, text: &str) -> Speech {
    Speech::Answer {
        row,
        text: text.to_owned(),
    }
}

fn echo(row: usize, text: &str) -> Speech {
    Speech::Echo {
        row,
        text: text.to_owned(),
    }
}

fn caret(row: usize, unit: Unit, text: &str) -> Speech {
    Speech::Caret {
        row,
        unit,
        text: text.to_owned(),
    }
}

fn withheld(row: usize, reason: Reason) -> Withheld {
    Withheld { row, reason }
}

// "New text": new output.

#[test]
fn new_output_is_spoken_line_by_line() {
    let mut term = Term::new(20, 5, 10);
    assert_eq!(
        term.write("one\r\ntwo\r\n", 100),
        says(vec![line(0, "one"), line(1, "two")])
    );
}

#[test]
fn a_line_seen_for_the_first_time_is_spoken_whole_at_once() {
    let mut term = Term::new(20, 5, 10);
    assert_eq!(term.write("ready>", 100), says(vec![line(0, "ready>")]));
}

#[test]
fn a_growing_line_speaks_its_gain_and_holds_its_unfinished_word() {
    let mut term = Term::new(30, 5, 10);
    term.write("abc def", 100);
    assert_eq!(
        term.write(" ghi jk", 200),
        step(
            vec![growth(0, " ghi ")],
            vec![withheld(0, Reason::UnfinishedWord)],
            Some(1200)
        )
    );
    // The line grows past the word and the cursor leaves it.
    assert_eq!(term.write("l\r\n", 300), says(vec![growth(0, "jkl")]));
}

#[test]
fn an_unfinished_word_is_spoken_after_the_quiet_period() {
    let mut term = Term::new(30, 5, 10);
    term.write("abc", 100);
    assert_eq!(
        term.write("de", 200),
        step(
            Vec::new(),
            vec![withheld(0, Reason::UnfinishedWord)],
            Some(1200)
        )
    );
    assert_eq!(term.reader.timer(1200), says(vec![growth(0, "de")]));
}

#[test]
fn kept_rows_are_silent_as_output_scrolls() {
    let mut term = Term::new(20, 3, 10);
    term.write("a\r\nb\r\nc", 100);
    assert_eq!(term.write("\r\nd", 200), says(vec![line(3, "d")]));
}

#[test]
fn a_lost_read_of_the_whole_document_leaves_only_the_screen_and_the_screen_above_held() {
    // Once a read of the whole document is handled, the memory and the
    // rules keep its screen and a screen above it, and the rows above only
    // as hashes in the remembered history ("The memory").
    let mut term = Term::new(20, 3, 10);
    term.write("a\r\nb\r\nc\r\nd", 100);
    let flood: String = (1..=20)
        .flat_map(|number| ["\r\n".to_owned(), number.to_string()])
        .collect();
    // Twenty lines through a buffer of thirteen: the read, the whole document,
    // the rows "8" to "20", which keep no row of the last read: the history
    // overflowed, and every line is new, for Core's flood policy.
    let mut expected = vec![Speech::LostRead(Lost::MoreThan)];
    expected.extend((8..=20).map(|number| line(number - 8, &number.to_string())));
    assert_eq!(term.write(&flood, 200), says(expected));
    let memory = term.reader.memory();
    let rows = memory.rows();
    assert_eq!(rows.len(), 13);
    assert_eq!(rows.first_kept(), 7);
    let kept: Vec<&str> = rows.kept().iter().map(|row| &*row.text).collect();
    assert_eq!(kept, ["15", "16", "17", "18", "19", "20"]);
    assert_eq!(term.reader.screen.rows.len(), 6);
    assert_eq!(term.reader.screen.skipped, 7);
}

#[test]
fn the_input_reprinted_below_a_completion_list_is_silent() {
    let mut term = Term::new(30, 6, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    term.typed("s", 210);
    assert_eq!(term.write("ls", 250), says(vec![echo(0, "ls")]));
    term.key(KeyKind::Forget, 1000);
    assert_eq!(
        term.write("\r\nlsof  lsblk\r\n$ ls", 1050),
        says(vec![line(1, "lsof  lsblk")])
    );
}

#[test]
fn trailing_spaces_are_padding_and_never_spoken() {
    let mut term = Term::new(20, 5, 10);
    assert_eq!(term.write("a b   \r\n", 100), says(vec![line(0, "a b")]));
}

#[test]
fn a_blank_new_line_above_a_kept_line_counts_as_new_output() {
    // Each line is judged by its own rows' kinds alone: the rows below the
    // erased first line, the status line kept among them, do not make
    // that blank line old.
    let mut term = Term::new(20, 4, 10);
    term.write("top\r\n\x1b[4;1Hstatus", 100);
    assert_eq!(
        term.write("\x1b[1;1H\x1b[2K\x1b[3;1Hb", 1000),
        says(vec![line(0, ""), line(2, "b")])
    );
}

// "Changed rows": redrawn rows.

#[test]
fn the_review_cursor_follows_the_caret_whatever_moved_it() {
    let mut term = Term::new(20, 5, 10);
    term.write("a\r\nb\r\nc", 100);
    assert_eq!(
        (term.review(), term.followed),
        (Some(2), true),
        "the program's output moved the caret"
    );
    term.key(KeyKind::Caret(Unit::Line), 1000);
    assert_eq!(
        term.write("\x1b[A", 1050),
        says(vec![caret(1, Unit::Line, "b")])
    );
    assert_eq!((term.review(), term.followed), (Some(1), true));
}

#[test]
fn with_review_following_off_only_the_user_moves_the_review_cursor() {
    let settings = Settings {
        review_follows_caret: false,
        ..Settings::default()
    };
    let mut term = Term::with(20, 5, 10, settings);
    term.write("a\r\nb", 100);
    assert!(!term.followed, "output does not move it");
    term.put_review(0, 0);
    term.write("\r\nc", 200);
    term.key(KeyKind::Caret(Unit::Line), 1000);
    term.write("\x1b[A", 1050);
    assert_eq!((term.review(), term.followed), (Some(0), false));
}

#[test]
fn the_focus_arriving_alone_does_not_move_the_review_cursor() {
    // The first read after the focus follows only a caret that moved, as
    // any read does; where the review cursor starts after the focus is
    // Core's, the caret at the first review command.
    let mut term = Term::new(20, 5, 10);
    term.write("a\r\nb\r\nc", 100);
    term.put_review(0, 0);
    term.reader.focus();
    assert_eq!(term.read(300), quiet(None));
    assert_eq!((term.review(), term.followed), (Some(0), false));
}

// "Changed rows": a rewritten line compared once.

#[test]
fn output_written_in_the_background_is_not_heard_on_return() {
    let mut term = Term::new(20, 6, 10);
    term.write("a\r\n", 100);
    term.reader.blur();
    assert_eq!(term.write("b\r\n", 200), quiet(None));
    term.reader.focus();
    assert_eq!(term.write("c\r\n", 400), quiet(None));
    assert_eq!(term.write("d\r\n", 500), says(vec![line(3, "d")]));
}

// "Report new output".

#[test]
fn with_report_new_output_off_output_is_silent_and_keys_are_answered() {
    let settings = Settings {
        report_new_output: false,
        ..Settings::default()
    };
    let mut term = Term::with(20, 4, 10, settings);
    assert_eq!(term.write("output\r\n$ ", 100), quiet(None));
    term.typed("l", 200);
    assert_eq!(term.write("l", 250), says(vec![echo(1, "l")]));
}

#[test]
fn with_output_off_a_flood_through_a_full_history_keeps_marks_at_their_places() {
    // Ten lines rotate a full history of twenty past the last screen, a
    // lost read; with nothing reported the memory
    // starts again from the read, and each command mark keeps its place,
    // counted from the read's end, to be found by its line's text when a
    // command looks for it ("Starting again").
    let settings = Settings {
        report_new_output: false,
        ..Settings::default()
    };
    let mut term = Term::with(20, 3, 20, settings);
    // The memory keeps only the screen and a screen above it, so each mark
    // is set on its line while the line is on the screen.
    let row_of = |term: &Term, text: &str| {
        let rows = term.reader.memory().rows();
        rows.first_kept()
            + rows
                .kept()
                .iter()
                .position(|row| &*row.text == text)
                .expect("the line is kept")
    };
    assert_eq!(term.write("f1\r\nf2\r\nf3\r\nf4\r\nf5", 50), quiet(None));
    let f5 = row_of(&term, "f5");
    term.reader.memory_mut().add_mark(f5);
    let filler: String = (6..=20)
        .flat_map(|number| ["\r\nf".to_owned(), number.to_string()])
        .collect();
    assert_eq!(
        term.write(&format!("{filler}\r\n$ one\r\n$ two\r\n$ three"), 100),
        quiet(None)
    );
    let two = row_of(&term, "$ two");
    term.reader.memory_mut().add_mark(two);
    let before: Vec<Anchor> = term.reader.memory().marks().to_vec();
    let total = term.reader.memory().rows().len();
    let flood: String = (1..=10)
        .flat_map(|number| ["\r\n".to_owned(), number.to_string()])
        .collect();
    assert_eq!(term.write(&flood, 200), quiet(None));
    // The read starts a screen above the last screen's top, and neither
    // "f5" nor "$ two" is in it: each mark is as far from the read's end
    // as it was from the last read's.
    let shift = isize::try_from(term.reader.memory().rows().len()).unwrap()
        - isize::try_from(total).unwrap();
    let kept: Vec<Anchor> = before
        .iter()
        .map(|mark| Anchor {
            row: mark.row + shift,
            ..*mark
        })
        .collect();
    assert_eq!(term.reader.memory().marks(), kept);
    assert_eq!(
        kept.iter().map(|mark| mark.line_hash).collect::<Vec<_>>(),
        [hash("f5"), hash("$ two")]
    );
}
