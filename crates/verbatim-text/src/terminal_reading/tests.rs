//! The reading rules, one rule of `books/dev/src/explanation/design/terminal-model.md`, "Reading
//! rules", or one case of "Evidence", each: a stream written into the
//! simulated terminal, read as the outpost reads it at the times given,
//! with keys as they reach the program, and the speech, the lines withheld
//! and the timer asserted whole.

use verbatim_term_sim::conformance::{Stream, history, streams};
use verbatim_term_sim::{Flavor, Query, Terminal};

use super::{
    ColourRun, Difference, KEY_WINDOW_MS, Key, KeyKind, KeyTag, Reason, Settings, Speech, Step,
    TerminalReader, Unit, Withheld, changed_from,
};
use super::{LineState, RowState, Screen};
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
fn a_redrawn_row_speaks_the_word_that_changed() {
    let mut term = Term::new(20, 4, 10);
    // The blank lines between count in Core's flood policy, and say
    // nothing.
    assert_eq!(
        term.write("output\r\n\x1b[4;1Hstatus: busy", 100),
        says(vec![
            line(0, "output"),
            line(1, ""),
            line(2, ""),
            line(3, "status: busy")
        ])
    );
    assert_eq!(
        term.write("\x1b[4;1H\x1b[2Kstatus: done", 5000),
        says(vec![changed(3, "done")])
    );
}

#[test]
fn a_spinner_symbol_replaced_alone_is_silent() {
    let mut term = Term::new(20, 4, 10);
    term.write("\u{280b} Working...", 100);
    assert_eq!(
        term.write("\r\u{2819} Working...", 5000),
        step(Vec::new(), vec![withheld(0, Reason::Spinner)], None)
    );
}

#[test]
fn a_volatile_row_is_heard_at_its_first_change_and_once_it_settles() {
    let mut term = Term::new(20, 4, 10);
    term.write("Working 0s", 100);
    assert_eq!(
        term.write("\rWorking 1s", 1100),
        says(vec![changed(0, "1s")])
    );
    // Two changes within 2 seconds: volatile, held until quiet for 1.5
    // times the interval between its last two changes.
    assert_eq!(
        term.write("\rWorking 2s", 2100),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(3600))
    );
    assert_eq!(
        term.write("\rWorking 3s", 3100),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(4600))
    );
    assert_eq!(term.reader.timer(4600), says(vec![changed(0, "3s")]));
}

#[test]
fn a_row_changed_at_two_reads_in_a_row_after_waiting_for_speech_is_volatile() {
    let mut term = Term::new(20, 4, 10);
    term.write("50%", 100);
    assert_eq!(term.write("\r60%", 10_000), says(vec![changed(0, "60%")]));
    term.terminal.write(b"\r70%");
    assert_eq!(
        term.take(20_000, true, None),
        step(
            Vec::new(),
            vec![withheld(0, Reason::Volatile)],
            Some(35_000)
        )
    );
}

#[test]
fn a_returned_row_takes_its_own_line_state_among_equal_lingering_rows() {
    // Two rows below the caret both read "W 2s": the upper heard as "W 2s",
    // the lower last heard as "Q 9s", its change back to "W 2s" held as
    // volatile ("Volatile rows"). Both are erased and linger; only the
    // lower is drawn again, so the row coming back is the lower, the
    // nearest with its text ("Lingering"), with its own line state: its
    // held change is still due once the row has been still for the quiet
    // period, and is spoken then. Taking the upper row's state lost it.
    let mut term = Term::new(20, 6, 10);
    term.write("$\r\nW 1s\r\nW 1s\x1b[1;2H", 100);
    term.write("\x1b[3;1H\x1b[2KQ 9s\x1b[1;2H", 600);
    term.write("\x1b[2;1H\x1b[2KW 2s\x1b[3;1H\x1b[2KW 2s\x1b[1;2H", 1100);
    assert_eq!(term.write("\x1b[2;1H\x1b[J\x1b[1;2H", 1200), quiet(None));
    assert_eq!(
        term.write("\x1b[3;1HW 2s\x1b[1;2H", 1300),
        quiet(Some(2100))
    );
    assert_eq!(term.reader.timer(2100), says(vec![changed(2, "W 2s")]));
}

#[test]
fn a_row_that_only_lost_text_is_silent_until_it_is_drawn_again() {
    let mut term = Term::new(20, 4, 10);
    term.write("Loading 50%", 100);
    assert_eq!(
        term.write("\r\x1b[2KLoading", 5000),
        step(Vec::new(), vec![withheld(0, Reason::LostText)], None)
    );
    assert_eq!(term.write(" 51%", 10_000), says(vec![changed(0, " 51%")]));
}

#[test]
fn a_held_row_scrolled_above_the_screen_is_spoken_before_the_next_read_loses_it() {
    let mut term = Term::new(20, 3, 10);
    term.write("Working 0s", 100);
    term.write("\rWorking 1s", 1100);
    term.write("\rWorking 2s", 2100);
    // Output pushes it into the history, where no program redraws it.
    assert_eq!(
        term.write("\r\na\r\nb\r\nc", 2200),
        says(vec![
            line(1, "a"),
            line(2, "b"),
            line(3, "c"),
            changed(0, "2s")
        ])
    );
}

// "Keys and their window": keys.

#[test]
fn typing_the_terminal_shows_is_echoed() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    assert_eq!(term.write("l", 250), says(vec![echo(0, "l")]));
}

#[test]
fn typing_shown_after_300_milliseconds_is_output_not_echo() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    assert_eq!(
        term.write("l", 600),
        step(
            Vec::new(),
            vec![withheld(0, Reason::UnfinishedWord)],
            Some(1600)
        )
    );
    assert_eq!(term.reader.timer(1600), says(vec![growth(0, " l")]));
}

#[test]
fn typing_the_terminal_never_shows_is_never_spoken() {
    let mut term = Term::new(20, 3, 10);
    term.write("Password: ", 100);
    term.typed("s", 200);
    assert_eq!(term.read(250), quiet(None));
    term.key(KeyKind::Forget, 300);
    assert_eq!(term.write("\r\nok\r\n", 350), says(vec![line(1, "ok")]));
}

#[test]
fn a_line_changed_other_than_by_the_typing_speaks_what_it_shows() {
    let mut term = Term::new(20, 3, 10);
    term.write("Password: ", 100);
    term.typed("s", 200);
    assert_eq!(
        term.write("*", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "*".to_owned()
        }])
    );
}

/// Where a key moves the caret says what it lands on: the word at a word
/// start, the character after a one-character move or at the line start, and
/// the unit of a caret key Verbatim knows.
#[test]
fn a_key_says_what_the_caret_lands_on() {
    for (key, moved, unit, said) in [
        (KeyKind::Other, "\x1b[8G", Unit::Word, "hello"),
        (KeyKind::Other, "\x1b[D", Unit::Character, "o"),
        (KeyKind::Other, "\r", Unit::Character, "$"),
        (KeyKind::Caret(Unit::Word), "\x1b[5D", Unit::Word, "hello"),
    ] {
        let mut term = Term::new(20, 3, 10);
        term.write("$ echo hello", 100);
        term.key(key, 200);
        assert_eq!(
            term.write(moved, 250),
            says(vec![caret(0, unit, said)]),
            "{moved:?}"
        );
    }
}

#[test]
fn text_the_caret_line_gained_that_was_not_typed_is_spoken() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ec", 100);
    term.key(KeyKind::Forget, 200);
    assert_eq!(
        term.write("ho ", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "ho".to_owned()
        }])
    );
}

#[test]
fn text_the_caret_line_lost_next_to_the_caret_is_spoken() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(
        term.write("\x1b[5D\x1b[K", 250),
        says(vec![Speech::Lost {
            row: 0,
            text: "hello".to_owned()
        }])
    );
}

#[test]
fn delete_speaks_what_it_leaves_at_the_caret() {
    // Delete removes the character at the caret: what is said is the
    // character it leaves there, not what it removed ("The caret's line").
    let mut term = Term::new(20, 3, 10);
    term.write("ok\r\n$ echo hello\x1b[2;8H", 100);
    term.key(KeyKind::Delete, 200);
    assert_eq!(
        term.write("\x1b[P", 250),
        says(vec![caret(1, Unit::Character, "e")])
    );
}

#[test]
fn up_arrow_and_a_character_at_once_speak_the_recalled_line_with_it_once() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.key(KeyKind::Caret(Unit::Line), 200);
    term.typed("x", 210);
    // "Keys and their window": the recalled line's change, with the character in it,
    // once, and no echo of the character.
    assert_eq!(
        term.write("echo onex", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "echo onex".to_owned()
        }])
    );
}

#[test]
fn a_character_typed_after_up_arrow_and_shown_after_the_recalled_line_is_output() {
    // "Limits": the recalled line, a change other than the typing, drops
    // the held "x" ("Typing echo"), so the read that shows it speaks it as
    // text gained.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.key(KeyKind::Caret(Unit::Line), 200);
    term.typed("x", 210);
    assert_eq!(
        term.write("echo one", 220),
        says(vec![Speech::Gained {
            row: 0,
            text: "echo one".to_owned()
        }])
    );
    assert_eq!(
        term.write("x", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "x".to_owned()
        }])
    );
}

#[test]
fn up_arrow_alone_speaks_the_recalled_line_whole() {
    // A command typed and entered just before, inside the Up Arrow's
    // window, is not a character typed after it.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 120);
    term.key(KeyKind::Forget, 150);
    term.key(KeyKind::Caret(Unit::Line), 200);
    assert_eq!(
        term.write("echo one", 250),
        says(vec![caret(0, Unit::Line, "$ echo one")])
    );
}

#[test]
fn a_read_at_the_end_of_the_keys_window_is_theirs() {
    // "Keys and their window": a read taken 300 milliseconds after the key
    // is the key's; a millisecond later the caret move is the program's,
    // and never spoken.
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(
        term.write("\x1b[D", 500),
        says(vec![caret(0, Unit::Character, "o")])
    );
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(term.write("\x1b[D", 501), quiet(None));
}

#[test]
fn a_key_after_the_window_ended_opens_its_own() {
    // The line key's window ended: a character typed later is its own
    // window's, echoed, and not a character typed after the line key.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.key(KeyKind::Caret(Unit::Line), 200);
    assert_eq!(
        term.write("echo one", 250),
        says(vec![caret(0, Unit::Line, "$ echo one")])
    );
    term.typed("x", 1000);
    assert_eq!(term.write("x", 1050), says(vec![echo(0, "x")]));
}

#[test]
fn typing_held_when_the_focus_leaves_is_not_echoed_on_return() {
    // "The focus": the keys and their typing go with the focus, so the
    // character shown after it returns is output, its word held.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    term.reader.blur();
    term.reader.focus();
    assert_eq!(term.read(220), quiet(None));
    assert_eq!(
        term.write("l", 250),
        step(
            Vec::new(),
            vec![withheld(0, Reason::UnfinishedWord)],
            Some(1250)
        )
    );
}

#[test]
fn a_command_typed_and_reprinted_below_output_is_not_spoken_again() {
    // "Reprinted input": the shell prints output that arrived while the
    // user typed, then the typed line again at the caret, which is silent.
    let mut term = Term::new(20, 5, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    assert_eq!(term.write("l", 220), says(vec![echo(0, "l")]));
    term.typed("s", 300);
    assert_eq!(term.write("s", 320), says(vec![echo(0, "s")]));
    assert_eq!(
        term.write("\r\nbuild done\r\n$ ls", 2000),
        says(vec![line(1, "build done")])
    );
}

#[test]
fn a_password_prompts_reply_at_the_caret_is_not_taken_for_typing() {
    // "Typing echo": a character is echoed only when the line shows the
    // typing and nothing else after it. The prompt's reply begins with the
    // character held, which is not its echo: the reply is text gained, and
    // the typing is never spoken.
    let mut term = Term::new(30, 3, 10);
    term.write("Password: ", 100);
    term.typed("S", 200);
    assert_eq!(
        term.write("Sorry, try again", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "Sorry, try again".to_owned()
        }])
    );
}

#[test]
fn a_change_found_after_the_keys_window_is_output() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ abcdef", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(
        term.write("\r$ abcxyz", 600),
        says(vec![changed(0, "abcxyz")])
    );
}

// "The review anchor and following": the review cursor.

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

// "Rows the keys own": rows away from the caret that keys change.

#[test]
fn the_row_that_gained_the_marker_is_the_keys_answer() {
    let mut term = Term::new(20, 5, 10);
    term.write("> apple\r\n  banana\r\n$ ", 100);
    term.key(KeyKind::Other, 1000);
    assert_eq!(
        term.write("\x1b[1;1H  apple\x1b[2;1H> banana\x1b[3;3H", 1050),
        step(
            vec![answer(1, "> banana")],
            vec![withheld(0, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_key_moving_the_caret_to_another_line_that_also_gained_text_speaks_the_line() {
    // A menu whose cursor follows its marker: a key moves the marker and
    // the caret to the next entry, which gained the marker; the caret's new
    // line is spoken whatever changed on it, and the old entry only lost
    // text ("The caret's line").
    let mut term = Term::new(20, 5, 10);
    term.write("fruits:\r\n> apple\r\n  banana\x1b[2;1H", 100);
    term.key(KeyKind::Other, 1000);
    assert_eq!(
        term.write("\x1b[2;1H  apple\x1b[3;1H> banana\x1b[3;1H", 1050),
        step(
            vec![caret(2, Unit::Line, "> banana")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_row_that_changed_on_its_own_just_before_the_key_is_not_its_answer() {
    let mut term = Term::new(20, 5, 10);
    term.write("cpu 10%\r\n$ ", 100);
    term.write("\x1b[1;1Hcpu 20%\x1b[2;3H", 4000);
    term.key(KeyKind::Other, 4500);
    assert_eq!(
        term.write("\x1b[1;1Hcpu 30%\x1b[2;3H", 4550),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(5550))
    );
}

#[test]
fn two_quick_keys_in_one_window_each_say_the_row_that_gained_the_marker() {
    // "Keys and their window": each read is compared with the last read, so
    // a second key in the first's window says its own selection.
    let mut term = Term::new(20, 5, 10);
    term.write("> apple\r\n  banana\r\n  cherry\r\n$ ", 100);
    term.key(KeyKind::Other, 1000);
    assert_eq!(
        term.write("\x1b[1;1H  apple\x1b[2;1H> banana\x1b[4;3H", 1050),
        step(
            vec![answer(1, "> banana")],
            vec![withheld(0, Reason::LostText)],
            None
        )
    );
    term.key(KeyKind::Other, 1100);
    assert_eq!(
        term.write("\x1b[2;1H  banana\x1b[3;1H> cherry\x1b[4;3H", 1150),
        step(
            vec![answer(2, "> cherry")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_row_that_changed_on_its_own_before_the_first_of_the_keys_is_the_programs() {
    // "Keys and their window": the 2 seconds are counted before the first
    // of keys sharing a window. The meter changed 2.1 seconds before the
    // second key, but 1.9 before the first: its change is the program's.
    let mut term = Term::new(20, 5, 10);
    term.write("cpu 10%\r\n$ ", 100);
    term.write("\x1b[1;1Hcpu 20%\x1b[2;3H", 4000);
    term.key(KeyKind::Other, 5900);
    term.key(KeyKind::Other, 6100);
    assert_eq!(
        term.write("\x1b[1;1Hcpu 30%\x1b[2;3H", 6150),
        says(vec![changed(0, "30%")])
    );
}

#[test]
fn other_rows_a_key_changed_are_spoken_once_the_keys_pause() {
    let mut term = Term::new(20, 5, 10);
    term.write("line one\r\nline two\r\n\r\n1,1 Top\x1b[1;1H", 100);
    term.key(KeyKind::Caret(Unit::Line), 1000);
    assert_eq!(
        term.write("\x1b[4;1H2,1 Top\x1b[2;1H", 1050),
        step(
            vec![caret(1, Unit::Line, "line two")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(2000)
        )
    );
    assert_eq!(term.reader.timer(2000), says(vec![changed(3, "2,1 Top")]));
}

#[test]
fn the_first_key_after_the_focus_returns_waits_the_shortest_quiet_period() {
    // "Rows the keys own": the keys go with the focus, so the first key
    // after it returns has no interval before it, and a row it owns is
    // held for one second, however long ago the key before the focus left
    // was (Claude, 2026-11-27, pending Dickson).
    let mut term = Term::new(20, 5, 10);
    term.write("line one\r\nline two\r\n\r\n1,1 Top\x1b[1;1H", 100);
    term.key(KeyKind::Caret(Unit::Line), 1000);
    term.write("\x1b[4;1H2,1 Top\x1b[2;1H", 1050);
    term.reader.timer(2000);
    term.reader.blur();
    term.reader.focus();
    assert_eq!(term.read(2200), quiet(None));
    term.key(KeyKind::Caret(Unit::Line), 5000);
    assert_eq!(
        term.write("\x1b[4;1H3,1 Top\x1b[1;1H", 5050),
        step(
            vec![caret(0, Unit::Line, "line one")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(6000)
        )
    );
}

#[test]
fn rows_the_keys_own_wait_one_and_a_half_times_a_slow_keys_interval() {
    // "Rows the keys own": held until no key has been pressed for the quiet
    // period, 1.5 times the last two keys' interval when that is longer
    // than a second.
    let mut term = Term::new(20, 5, 10);
    term.write("line one\r\nline two\r\n\r\n1,1 Top\x1b[1;1H", 100);
    term.key(KeyKind::Caret(Unit::Line), 1000);
    term.write("\x1b[4;1H2,1 Top\x1b[2;1H", 1050);
    term.key(KeyKind::Caret(Unit::Line), 2200);
    assert_eq!(
        term.write("\x1b[4;1H1,1 Top\x1b[1;1H", 2250),
        step(
            vec![caret(0, Unit::Line, "line one")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(4000)
        )
    );
}

#[test]
fn filtering_a_list_says_the_echo_then_the_current_entry_and_the_count_when_typing_pauses() {
    let mut term = Term::new(20, 6, 10);
    // "e" keeps apple and cherry: cherry moves up into banana's row, a
    // kept row that moved, silent ("Rows the keys own"), with no history above the
    // screen to rotate.
    term.write("  apple\r\n> banana\r\n  cherry\r\n  3/3\r\n> ", 100);
    term.typed("e", 1000);
    assert_eq!(
        term.write(
            "\x1b[1;1H> apple\x1b[2;1H  cherry\x1b[K\x1b[3;1H\x1b[K\x1b[4;1H  2/3\x1b[5;3He",
            1050
        ),
        step(
            vec![echo(4, "e"), answer(0, "> apple")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(2000)
        )
    );
    assert_eq!(term.reader.timer(2000), says(vec![changed(3, "2/3")]));
}

#[test]
fn the_row_that_took_the_highlight_is_the_keys_answer() {
    let mut term = Term::new(20, 5, 10);
    term.write("fruits:\r\napple\r\nbanana\r\n$ ", 100);
    let plain = |length| ColourRun {
        column: 0,
        length,
        foreground: 0x00cc_cccc,
        background: 0,
    };
    let lit = |length| ColourRun {
        column: 0,
        length,
        foreground: 0,
        background: 0x00cc_cccc,
    };
    // The first key in the list: no earlier colours, so the row whose
    // colours differ from both its neighbours'.
    term.key(KeyKind::Other, 1000);
    let first = vec![
        vec![plain(20)],
        vec![lit(5), plain(15)],
        vec![plain(20)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(1050, false, Some(&first)),
        says(vec![answer(1, "apple")])
    );
    // The highlight moves: the row that took it.
    term.key(KeyKind::Other, 2000);
    let second = vec![
        vec![plain(20)],
        vec![plain(20)],
        vec![lit(6), plain(14)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(2050, false, Some(&second)),
        says(vec![answer(2, "banana")])
    );
}

#[test]
fn a_suggestion_is_spoken_when_it_appears_and_not_again_as_typing_follows_it() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    assert_eq!(
        term.write_coloured("c\x1b[90mho hi\x1b[0m\x1b[5D", 1050),
        says(vec![
            echo(0, "c"),
            Speech::Suggestion {
                row: 0,
                text: "ho hi".to_owned()
            }
        ])
    );
    term.typed("h", 2000);
    assert_eq!(term.write_coloured("h", 2050), says(vec![echo(0, "h")]));
}

#[test]
fn a_suggestion_followed_by_text_in_the_typings_colours_is_spoken() {
    // A suggestion need not reach the row's end: a clock in the typing's
    // colours after it ends the suggestion ("Suggestions").
    let mut term = Term::new(30, 3, 10);
    term.write("ok\r\n$ e\x1b[2;20H12:00\x1b[2;4H", 100);
    term.typed("c", 1000);
    assert_eq!(
        term.write_coloured("c\x1b[90mho hi\x1b[0m\x1b[2;5H", 1050),
        says(vec![
            echo(1, "c"),
            Speech::Suggestion {
                row: 1,
                text: "ho hi".to_owned()
            }
        ])
    );
}

// "Changed rows": a rewritten line compared once.

#[test]
fn a_lines_difference_gives_its_shared_ends_and_what_it_gained_or_lost() {
    // The shared start ends on a whole grapheme: "é" written as "e" and
    // a combining accent is not split.
    let accent = Difference::new("cafe\u{301} 1s", "cafe\u{301} 2s");
    assert_eq!(
        (
            changed_from("cafe\u{301} 1s", "cafe\u{301} 2s"),
            accent.start_chars(),
            accent.removed(),
            accent.inserted()
        ),
        ("2s", 6, "1", "2")
    );
    assert_eq!(changed_from("cafe\u{301}", "cafe\u{300}"), "e\u{300}");
    assert_eq!(changed_from("abc", "ab"), "");
    // The caret moved past more than the typing: what lies between the
    // typing and the caret is the text gained, and what follows the caret
    // is the old line's.
    let past = Difference::at_caret(("$ ", 2), ("$ a x", 4));
    assert_eq!(past.typed(2, 4, "a"), None);
    let blank = Difference::at_caret(("$ ", 2), ("$ a ", 4));
    assert_eq!(
        blank.typed(2, 4, "a"),
        Some(("a".to_owned(), " ".to_owned()))
    );
}

#[test]
fn a_trim_that_cuts_a_line_carries_its_history_to_its_first_row_kept() {
    // Three rows of one line and a row of its own; the first two go.
    let line = Text::from("abcdefgh");
    let row = |text: &str, start: usize, line: Option<LineState>| RowState {
        text: Text::from(text),
        line: line.map(Box::new),
        start,
        ..RowState::default()
    };
    let mut screen = Screen {
        rows: vec![
            row("abc", 0, Some(LineState::read(&line))),
            row("def", 0, None),
            row("gh", 0, None),
            row("x", 3, Some(LineState::read(&Text::from("x")))),
        ],
        ..Screen::default()
    };
    screen.trim(2);
    assert_eq!(screen.skipped, 2);
    assert_eq!(
        screen
            .rows
            .iter()
            .map(|row| (row.start, row.line.as_ref().map(|line| line.cut)))
            .collect::<Vec<_>>(),
        [(0, Some(6)), (1, Some(0))]
    );
    assert_eq!(screen.start(2), Some(2));
    assert_eq!(screen.start(3), Some(3));
    let marker = Difference::new("  banana", "> banana");
    assert_eq!(
        (marker.gained, marker.lost, marker.spinner()),
        (true, false, true)
    );
    let unmarked = Difference::new("> apple", "  apple");
    assert_eq!((unmarked.gained, unmarked.lost), (false, true));
    let grown = Difference::new("ab", "abc");
    assert_eq!((grown.gained, grown.lost), (false, false));
    let caret = Difference::at_caret(("$ echo hello", 12), ("$ echo", 7));
    assert_eq!(
        (caret.start_chars(), caret.removed(), caret.inserted()),
        (7, "hello", "")
    );
}

// "Screens": the alternate screen.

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

fn screen_read(lines: &[&str], width: usize, caret: usize, column: usize, at_ms: u64) -> Read {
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
    // command looks for it ("Starting again"; Dickson, 2026-10-26).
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

// "Evidence": programs.

#[test]
fn pi_streaming_above_its_status_row_speaks_the_streamed_line_only() {
    let mut term = Term::new(20, 6, 10);
    term.write(
        "transcript\r\n\u{280b} Working...\r\n> editor\r\nfooter",
        100,
    );
    assert_eq!(
        term.write(
            "\x1b[2;1H\x1b[Jstreamed\r\n\u{2819} Working...\r\n> editor\r\nfooter",
            200
        ),
        step(
            vec![line(1, "streamed")],
            vec![withheld(2, Reason::Spinner)],
            None
        )
    );
}

#[test]
fn an_ink_region_drawn_again_speaks_only_its_changed_cost() {
    let mut term = Term::new(20, 6, 10);
    term.write("------\r\n> input\r\ncost $1\r\n", 100);
    assert_eq!(
        term.write("\x1b[3A\x1b[J------\r\n> input\r\ncost $2\r\n", 5000),
        says(vec![changed(2, "2")])
    );
}

#[test]
fn several_progress_lines_are_each_heard_when_they_settle() {
    // docker pull's shape: progress rows below the command that started
    // them, which is kept, so the rows beside it pair as rewritten ("The
    // alignment").
    let mut term = Term::new(20, 4, 10);
    term.write("$ pull\r\na: 10%\r\nb: 10%", 100);
    term.write("\x1b[2;1Ha: 20%\x1b[3;1Hb: 20%", 1100);
    assert_eq!(
        term.write("\x1b[2;1Ha: 30%\x1b[3;1Hb: 30%", 2100),
        step(
            Vec::new(),
            vec![withheld(1, Reason::Volatile), withheld(2, Reason::Volatile)],
            Some(3600)
        )
    );
    assert_eq!(
        term.reader.timer(3600),
        says(vec![changed(1, "30%"), changed(2, "30%")])
    );
}

#[test]
fn with_output_unreported_the_review_position_stays_on_a_kept_row_through_a_flood() {
    // A flood under a footer, with "report new output" off, starts the
    // memory again from the read; the review position on the footer is
    // found again by its line, the read's last row ("Starting again").
    // Review following is off, so the output leaves it there.
    let settings = Settings {
        report_new_output: false,
        review_follows_caret: false,
    };
    let mut term = Term::with(10, 3, 6, settings);
    term.write(
        "\x1b[3;1Hfooter\x1b[1;2r\x1b[1;1Ha\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng\r\nh",
        100,
    );
    let footer = term.reader.memory().rows().len() - 1;
    term.put_review(footer, 2);
    term.write(
        "\r\nn\r\no\r\np\r\nq\r\nr\r\ns\r\nt\r\nu\r\nv\r\nw\r\nx\r\ny",
        200,
    );
    assert_eq!(footer, 8);
    let place = term.review.expect("a place");
    assert_eq!(
        term.reader.memory().place(place),
        Some(Anchor {
            row: 5,
            column: 2,
            line_hash: hash("footer")
        })
    );
}

#[test]
fn with_output_unreported_the_review_position_is_found_by_its_line_when_a_clear_refuses_the_start()
{
    // Windows Terminal's clear moves the screen into the history, so the
    // read's start is refused; with "report new output" off the memory
    // starts again from the read, and the review position is found again
    // by its line, which the read still shows ("Starting again"). Review
    // following is off, so the output leaves it there.
    let settings = Settings {
        report_new_output: false,
        review_follows_caret: false,
    };

    let mut term = Term::of(Flavor::WindowsTerminal, 10, 3, 20, settings);
    let lines = (1..=22)
        .map(|number| format!("line {number}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    term.write(&lines, 100);
    let screen_row = term.reader.memory().rows().len() - 2;
    term.put_review(screen_row, 2);
    assert_eq!(term.write("\x1b[H\x1b[2Jx", 200), quiet(None));
    let place = term.review.expect("a place");
    assert_eq!(
        term.reader.memory().place(place),
        Some(Anchor {
            row: 3,
            column: 2,
            line_hash: hash("line 21")
        })
    );
}

#[test]
fn a_volatile_rows_last_value_is_heard_once_it_settles_after_the_line_ends() {
    // "Volatile rows" and "Every time limit": steps under 2 seconds apart make the row
    // volatile; its last step, written with the line's end and the prompt
    // in one read, still waits for the quiet period and is then heard.
    let mut term = Term::new(30, 5, 10);
    term.write("Downloading 10%", 100);
    assert_eq!(
        term.write("\rDownloading 20%", 600),
        says(vec![changed(0, "20%")])
    );
    assert_eq!(
        term.write("\rDownloading 30%", 1100),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(2100))
    );
    assert_eq!(term.reader.timer(2100), says(vec![changed(0, "30%")]));
    assert_eq!(
        term.write("\rDownloading 100%", 2600),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(4850))
    );
    // The prompt, in the next read, is new output and is spoken at once;
    // the row still waits for its quiet period, 1.5 times the 1.5 seconds
    // between its last two changes.
    assert_eq!(
        term.write("\r\nready>", 2610),
        step(vec![line(1, "ready>")], Vec::new(), Some(4850))
    );
    assert_eq!(term.reader.timer(4850), says(vec![changed(0, "100%")]));
}

#[test]
fn a_cursor_the_program_moves_while_it_draws_and_parks_back_says_nothing() {
    // "Keys and their window": a key the program reads unshown scrolls rows down a
    // line; the program's cursor goes to the top as it resets the scroll
    // region, to the end of the row it writes, and back to where the key
    // found it. Read at each of those, only the new row is spoken. The
    // review cursor follows the caret to each place a read finds it, as it
    // follows any caret that moved, and so ends where the caret parked.
    let mut term = Term::new(20, 5, 10);
    term.write(
        "row 1\r\nrow 2\r\nrow 3\r\n\r\nstatus: ready\x1b[5;14H",
        100,
    );
    term.typed("n", 1000);
    assert_eq!(term.write("\x1b[1;4r\x1b[1T\x1b[r", 1010), quiet(None));
    assert_eq!((term.review(), term.followed), (Some(0), true));
    assert_eq!(term.write("row 0", 1020), says(vec![line(0, "row 0")]));
    assert_eq!(term.write("\x1b[5;14H", 1030), quiet(None));
    assert_eq!((term.review(), term.followed), (Some(4), true));
}

#[test]
fn typing_onto_a_second_row_and_escape_on_it() {
    // "Keys and their window": typing that wraps past the right margin is echoed as
    // typed, and Escape erasing the whole input says all it removed.
    let mut term = Term::new(20, 5, 10);
    term.write("$ ", 100);
    let mut at = 1000;
    for c in "echo aaaaaaaaaaaaa".chars() {
        term.typed(&c.to_string(), at);
        assert_eq!(
            term.write(&c.to_string(), at + 10),
            says(vec![echo(0, &c.to_string())]),
            "{c} at {at}"
        );
        at += 80;
    }
    for c in ["x", "y", "z"] {
        term.typed(c, at);
        assert_eq!(term.write(c, at + 10), says(vec![echo(0, c)]), "{c}");
        at += 80;
    }
    term.key(KeyKind::Forget, at);
    assert_eq!(
        term.write(&format!("\x1b[1;3H{}\x1b[1;3H", " ".repeat(21)), at + 10),
        says(vec![Speech::Lost {
            row: 0,
            text: "echo aaaaaaaaaaaaaxyz".to_owned()
        }])
    );
}

#[test]
fn a_caret_read_past_typing_its_line_does_not_show_yet_waits_for_the_line() {
    // "Typing echo": the caret and its line are read after the screen's
    // text, and the terminal wrote the character between: the read finds
    // the caret past it with the line as it was. The character is echoed
    // at the read that shows it (conhost_line_key_flood).
    let mut term = Term::new(20, 3, 10);
    term.write("ready> ", 100);
    term.typed(".", 1000);
    assert_eq!(term.write(".", 1002), says(vec![echo(0, ".")]));
    term.typed("\\", 1094);
    term.caret_ahead = 1;
    assert_eq!(term.read(1094), quiet(None));
    assert_eq!(term.write("\\", 1096), says(vec![echo(0, "\\")]));
}

#[test]
fn typing_past_the_right_margin_after_a_pause_is_echoed() {
    // "Typing echo": the caret held on the margin's last cell, its wrap
    // pending, is where the next character goes, kept with the last read's
    // caret, so a character typed after the keys' window closed is echoed
    // too.
    let mut term = Term::new(20, 5, 10);
    term.write("$ ", 100);
    let mut at = 1000;
    for c in "echo aaaaaaaaaaaaa".chars() {
        term.typed(&c.to_string(), at);
        assert_eq!(
            term.write(&c.to_string(), at + 10),
            says(vec![echo(0, &c.to_string())]),
            "{c} at {at}"
        );
        at += 80;
    }
    term.typed("x", at + 1000);
    assert_eq!(term.write("x", at + 1010), says(vec![echo(0, "x")]));
}

#[test]
fn a_typed_lines_wrap_shown_over_two_reads_says_nothing_for_the_empty_row() {
    // "The caret's line": the console host's provider shows the wrap in two
    // reads, the caret on the empty next row in both: the first's text
    // holds only the typed row, the second's the empty row too, which is
    // not new output (conhost_typing). The next character goes on that row.
    let typed_row = format!("$ {}", "a".repeat(18));
    let read = |document: &str, column: usize, at_ms: u64| Read {
        text: ReadText::unpadded(document),
        screen: format!("{document:40}\r\n{:20}", ""),
        first_row: typed_row.clone(),
        caret_rows_to_end: 1,
        caret_line: format!("{:20}", ""),
        ..screen_read(&[""], 20, 0, column, at_ms)
    };
    let colours = vec![
        vec![ColourRun {
            column: 0,
            length: 20,
            foreground: 0x00C0_C0C0,
            background: 0,
        }];
        3
    ];
    let take = |reader: &mut TerminalReader, read: &Read| Step {
        outcome: None,
        followed: false,
        ..reader.read(read, false, Some(&colours))
    };
    let mut reader = TerminalReader::new(Settings::default());
    let start = screen_read(&[&typed_row[..19], "", ""], 20, 0, 19, 100);
    assert_eq!(take(&mut reader, &start), quiet(None));
    let key = |text: &str, at_ms| Key {
        kind: KeyKind::Typed(text.to_owned()),
        at_ms,
        tag: KeyTag::default(),
    };
    reader.key(key("a", 1000));
    assert_eq!(
        take(&mut reader, &read(&typed_row, 0, 1002)),
        says(vec![Speech::Gained {
            row: 0,
            text: "a".to_owned()
        }])
    );
    let shown = format!("{typed_row:40}");
    assert_eq!(take(&mut reader, &read(&shown, 0, 1015)), quiet(None));
    reader.key(key("x", 1100));
    let typed = format!("{typed_row}x{:19}", "");
    assert_eq!(
        take(&mut reader, &read(&typed, 1, 1102)),
        says(vec![echo(0, "x")])
    );
}

#[test]
fn a_row_added_between_a_reads_text_and_its_caret_puts_the_caret_one_row_short() {
    // The limit "a read's text and its caret's count of rows to the
    // document's end are two calls" (terminal-model.md, "Limits"): a program
    // writes a line break between them, so the caret's rows are counted from
    // a document end one row lower than the text's. The caret lands on
    // "status: done", one row short of "footer gone", and that older row is
    // spoken as the caret's line before the new one (conhost_status_bar,
    // GitHub run 48433468310).
    let screen = |rows: &[&str], caret: usize, column: usize, at_ms: u64| Read {
        text: ReadText::unpadded(&rows.join("\r\n")),
        screen: rows
            .iter()
            .chain(std::iter::repeat(&""))
            .take(3)
            .map(|row| format!("{row:20}"))
            .collect::<Vec<_>>()
            .join("\r\n"),
        ..screen_read(rows, 20, caret, column, at_ms)
    };
    let mut reader = TerminalReader::new(Settings::default());
    reader.read(&screen(&["output", "status: done"], 0, 6, 100), false, None);
    reader.key(Key {
        kind: KeyKind::Typed("n".to_owned()),
        at_ms: 1000,
        tag: KeyTag::default(),
    });
    let torn = Read {
        caret_rows_to_end: 2,
        ..screen(&["output", "status: done", "footer gone"], 2, 11, 1002)
    };
    let step = reader.read(&torn, false, None);
    assert_eq!(
        step.outcome.as_ref().and_then(|outcome| outcome.caret),
        Some(1)
    );
    assert_eq!(
        Step {
            outcome: None,
            ..step
        },
        Step {
            followed: true,
            ..says(vec![
                caret(1, Unit::Line, "status: done"),
                line(2, "footer gone"),
            ])
        }
    );
}

#[test]
fn a_read_inside_a_programs_redraw_speaks_the_line_its_cursor_passes() {
    // A key the program reads unshown rewrites row 2, and a read lands
    // before the program parks its cursor back on the status row: within
    // the key's window the caret ended on another line that was already
    // there, which is spoken whatever changed on it; the cursor parked back
    // where the key found it did not move ("The caret's line").
    let mut term = Term::new(20, 4, 10);
    term.write("row 1\r\nrow 2\r\n\r\nstatus: ready\x1b[4;14H", 100);
    term.typed("n", 5000);
    assert_eq!(
        term.write("\x1b[2;1H\x1b[2Krow 2 changed", 5010),
        says(vec![caret(1, Unit::Line, "row 2 changed")])
    );
    assert_eq!(term.write("\x1b[4;14H", 5020), quiet(None));
}

#[test]
fn a_character_typed_during_a_redraw_leaves_the_park_back_silent() {
    // A second key the program reads unshown, typed while the first's
    // redraw has the cursor on row 2: a typed character keeps where the
    // keys started, so the cursor parked back there says nothing, as NVDA
    // says no caret line for a typed character ("The caret's line").
    let mut term = Term::new(20, 4, 10);
    term.write("row 1\r\nrow 2\r\n\r\nstatus: ready\x1b[4;14H", 100);
    term.typed("n", 5000);
    assert_eq!(
        term.write("\x1b[2;1H\x1b[2Krow 2 changed", 5010),
        says(vec![caret(1, Unit::Line, "row 2 changed")])
    );
    term.typed("n", 5015);
    assert_eq!(term.write("\x1b[4;14H", 5020), quiet(None));
}

#[test]
fn a_character_key_after_an_answered_character_key_in_its_window_says_its_own() {
    // "Keys and their window": Right 200 milliseconds after Left, inside
    // its window, both answered by reads of their own: each says the
    // character it lands on, as NVDA reads after each caret key.
    let mut term = Term::new(20, 3, 10);
    term.write("$ abc", 100);
    term.key(KeyKind::Caret(Unit::Character), 1000);
    assert_eq!(
        term.write("\x1b[D", 1010),
        says(vec![caret(0, Unit::Character, "c")])
    );
    term.key(KeyKind::Caret(Unit::Character), 1200);
    assert_eq!(
        term.write("\x1b[C", 1210),
        says(vec![caret(0, Unit::Character, "")])
    );
}

#[test]
fn a_word_key_after_an_answered_word_key_in_its_window_says_its_own() {
    // Control+Left then Control+Right inside one window, each answered by a
    // read of its own.
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Caret(Unit::Word), 1000);
    assert_eq!(
        term.write("\x1b[5D", 1010),
        says(vec![caret(0, Unit::Word, "hello")])
    );
    term.key(KeyKind::Caret(Unit::Word), 1200);
    assert_eq!(
        term.write("\x1b[5C", 1210),
        says(vec![caret(0, Unit::Word, "")])
    );
}

#[test]
fn a_line_key_after_an_answered_line_key_in_its_window_says_its_own_line() {
    // "Keys and their window": Up 156 milliseconds after the second Down,
    // inside its window, both answered by reads of their own: each says
    // the line it lands on, the marker following the caret, as NVDA does
    // (`windows_terminal_marker_list`, run 2 of 2026-11-27).
    let mut term = Term::new(20, 8, 10);
    term.write(
        "Pick a fruit:\r\n> apple\r\n  banana\r\n  cherry\x1b[2;3H",
        100,
    );
    term.key(KeyKind::Caret(Unit::Line), 1000);
    assert_eq!(
        term.write("\x1b[2;1H  apple\x1b[3;1H> banana\x1b[3;3H", 1010),
        step(
            vec![caret(2, Unit::Line, "> banana")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
    term.key(KeyKind::Caret(Unit::Line), 1305);
    assert_eq!(
        term.write("\x1b[3;1H  banana\x1b[4;1H> cherry\x1b[4;3H", 1310),
        step(
            vec![caret(3, Unit::Line, "> cherry")],
            vec![withheld(2, Reason::LostText)],
            None
        )
    );
    term.key(KeyKind::Caret(Unit::Line), 1461);
    assert_eq!(
        term.write("\x1b[4;1H  cherry\x1b[3;1H> banana\x1b[3;3H", 1476),
        step(
            vec![caret(2, Unit::Line, "> banana")],
            vec![withheld(3, Reason::LostText)],
            None
        )
    );
}

#[test]
fn line_keys_repeated_with_no_read_between_say_the_line_they_end_on() {
    // A held key repeating faster than the terminal is read: the one read
    // after both says the line the caret ended on, once.
    let mut term = Term::new(20, 8, 10);
    term.write(
        "Pick a fruit:\r\n> apple\r\n  banana\r\n  cherry\x1b[2;3H",
        100,
    );
    term.key(KeyKind::Caret(Unit::Line), 1000);
    term.key(KeyKind::Caret(Unit::Line), 1050);
    assert_eq!(
        term.write("\x1b[2;1H  apple\x1b[4;1H> cherry\x1b[4;3H", 1060),
        step(
            vec![caret(3, Unit::Line, "> cherry")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_scroll_up_in_a_region_with_the_cursor_parked_back_says_only_the_new_row() {
    // "Keys and their window": as the cursor parked back on the status row after the
    // program scrolled the rows above it up a line and wrote the new last
    // one, as conhost_full_screen's last key does.
    let mut term = Term::new(20, 5, 10);
    term.write(
        "row 1\r\nrow 2\r\nrow 3\r\nrow 4\r\nstatus: ready\x1b[5;14H",
        100,
    );
    // The key before, 270 milliseconds earlier and so in the same window,
    // scrolled them down a line and wrote the new first one.
    term.typed("n", 4730);
    assert_eq!(
        term.write("\x1b[1;4r\x1b[1T\x1b[r\x1b[1;1H\x1b[2Krow 0", 4740),
        says(vec![line(0, "row 0")])
    );
    assert_eq!(term.write("\x1b[5;14H", 4750), quiet(None));
    term.typed("n", 5000);
    assert_eq!(
        term.write("\x1b[1;4r\x1b[1S\x1b[r\x1b[4;1H\x1b[2Krow 5", 5010),
        says(vec![line(3, "row 5")])
    );
    assert_eq!(term.write("\x1b[5;14H", 5020), quiet(None));
}

#[test]
fn a_lost_read_taken_as_the_focus_arrives_says_nothing() {
    // Output written while the focus was elsewhere moves a full history
    // further than a read covers, so the focus's read is lost and read
    // whole; it speaks nothing, not even the lost read's mark ("The
    // focus"), and the reads after it find nothing new.
    let mut term = Term::new(20, 5, 10);
    let first = (1..=30)
        .map(|line| format!("f{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let _ = term.write(&first, 100);
    let _ = term.reader.blur();
    let away = (31..=300)
        .map(|line| format!("f{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    term.terminal.write(away.as_bytes());
    let _ = term.reader.focus();
    assert_eq!(term.read(5100), quiet(None));
    assert_eq!(term.read(5200), quiet(None));
}

#[test]
fn the_rows_above_a_first_reads_screen_are_history_at_the_next_read() {
    // A terminal first read with output already in its history is read
    // again with the screen above its screen, its history block; the next
    // read starts a screen above it, finds those rows as they were, and
    // they are history, not output ("The read", "Positions").
    let mut term = Term::new(20, 5, 100);
    let lines = (1..=40)
        .map(|line| format!("line {line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    term.terminal.write(lines.as_bytes());
    term.reader = TerminalReader::new(Settings::default());
    term.query = Query::default();
    assert_eq!(term.read(1000), quiet(None));
    assert_eq!(term.read(1100), quiet(None));
}

#[test]
fn a_flood_past_a_first_reads_screen_and_its_history_is_a_lost_read() {
    // A first read of a terminal whose history is full, as when the focus
    // returns to a Windows Terminal tab while a build streams, holds the
    // screen above its screen. More than two screens of output before the
    // next read move the buffer under those rows, so positions are not
    // trusted and nothing of the first read is found: a lost read, whose
    // rows went by past a full history, the first of them above the read
    // ("A lost read").
    let mut term = Term::of(Flavor::WindowsTerminal, 12, 5, 6, Settings::default());
    let lines = (1..=20)
        .map(|line| format!("p{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    term.terminal.write(lines.as_bytes());
    term.reader = TerminalReader::new(Settings::default());
    term.query = Query::default();
    assert_eq!(term.read(1000), quiet(None));
    let mut flood = (1..=22)
        .map(|line| format!("n{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    flood.push_str("PS C:> ");
    let mut expected = vec![Speech::LostRead(Lost::MoreThan)];
    expected.extend((14..=22).map(|number| line(number - 14, &format!("n{number}"))));
    expected.push(line(9, "PS C:>"));
    assert_eq!(term.write(&flood, 2000), says(expected));
}

#[test]
fn a_flood_larger_than_the_buffer_from_a_fresh_screen_says_more_than_went_by() {
    // A fresh console host, then one write of more lines than its buffer
    // holds before the next read: nothing of the screen is kept and no
    // screen is aside, so the read is lost, and every line of the whole
    // document is new after the lost read's mark, more than went by ("A
    // lost read", "Screens").
    let mut term = Term::new(20, 5, 10);
    assert_eq!(term.write("$ run\r\n", 100), says(vec![line(0, "$ run")]));
    let flood = (1..=20)
        .map(|line| format!("n{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let mut expected = vec![Speech::LostRead(Lost::MoreThan)];
    expected.extend((7..=20).map(|number| line(number - 7, &format!("n{number}"))));
    expected.push(line(14, "$"));
    assert_eq!(term.write(&(flood + "$ "), 200), says(expected));
}

#[test]
fn a_pager_closing_over_its_history_speaks_the_shells_visible_screen() {
    // The pager's reads keep its rows as it scrolls, so the shell's screen
    // stays aside; closing it finds that screen back at its places, a new
    // screen, so only its visible rows are spoken, with no skip ("The
    // aside screen", "Screens"; NVDA speaks the shell's screen when a
    // pager closes, `nv-con-pager.txt`).
    let mut term = Term::new(20, 3, 20);
    let history = (1..=8)
        .map(|line| format!("h{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let _ = term.write(&(history + "$ "), 100);
    assert_eq!(
        term.write("\x1b[?1049h\x1b[Hp1\r\np2\r\n:", 200),
        says(vec![line(0, "p1"), line(1, "p2"), line(2, ":")])
    );
    assert_eq!(
        term.write("\r\x1b[Kp3\r\n:", 300),
        says(vec![line(1, "p3")])
    );
    assert_eq!(
        term.write("\x1b[?1049l", 400),
        says(vec![line(6, "h7"), line(7, "h8"), line(8, "$")])
    );
}

#[test]
fn enter_onto_a_line_already_there_says_nothing_so_a_clear_homing_the_caret_first_is_silent() {
    // "The caret's line": Enter's answer is only new output, never the
    // caret's line, as NVDA turns off its new-line announcement in
    // terminals (Dickson, 2026-10-25). Windows Terminal's `cls` from Windows
    // PowerShell homes the caret onto the screen's first row in one write
    // and erases in the next: a read between them finds the caret on a line
    // that was already there, with no text changed, and says nothing. The
    // erase then leaves the prompt on that row, which only lost text while
    // the caret moved forward over the prompt both reads show: it is not
    // that line, so the read keeps nothing, a new screen, and the prompt is
    // said ("The alignment"; Dickson, 2026-10-25).
    let mut term = Term::of(Flavor::WindowsTerminal, 30, 5, 20, Settings::default());
    assert_eq!(
        term.write("ready> .\\secret.ps1\r\nsecret\r\nready> cls", 100),
        says(vec![
            line(0, "ready> .\\secret.ps1"),
            line(1, "secret"),
            line(2, "ready> cls")
        ])
    );
    term.key(KeyKind::Enter, 1000);
    assert_eq!(term.write("\x1b[H", 1010), quiet(None));
    assert_eq!(
        term.write("\x1b[2J\x1b[3Jready> ", 1020),
        says(vec![line(0, "ready>")])
    );
}

#[test]
fn escape_restoring_a_menu_completed_word_says_what_it_removed() {
    // PSReadLine's MenuComplete: Control+Space after "Get-Ch" completes the
    // word and draws a menu below; Escape restores "Get-Ch" and erases the
    // menu. The caret moved back, so the line is that line, and what it
    // lost is said ("The caret's line").
    let mut term = Term::new(40, 5, 10);
    term.write("PS> Get-Ch", 100);
    term.key(KeyKind::Other, 1000);
    let _ = term.write_coloured("ildItem\r\nGet-ChildItem  Get-Choice\x1b[1;18H", 1050);
    term.key(KeyKind::Forget, 3000);
    assert_eq!(
        term.write_coloured("\x1b[2;1H\x1b[K\x1b[1;11H\x1b[K", 3050),
        says(vec![Speech::Lost {
            row: 0,
            text: "ildItem".to_owned()
        }])
    );
}

// "Colours": every read in the keys' window has the colours but one the
// outpost took before Core's request for them came, which echoes the
// typing and leaves the suggestion, text after the caret that was not
// typed and the emphasis to the next read with colours.

#[test]
fn a_colourless_read_in_a_keys_window_echoes_and_leaves_the_suggestion_to_the_next_read_with_colours()
 {
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho hi\x1b[0m\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    let colours = term.colours();
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![Speech::Suggestion {
            row: 0,
            text: "ho hi".to_owned()
        }])
    );
}

#[test]
fn text_held_for_colours_is_judged_by_the_colours_of_its_last_place_in_the_line() {
    // The held text also stands earlier in the line, in the typing's
    // colours: the suggestion is the one after the caret.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ho e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho\x1b[0m\x1b[2D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    let colours = term.colours();
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![Speech::Suggestion {
            row: 0,
            text: "ho".to_owned()
        }])
    );
}

#[test]
fn text_after_the_caret_held_for_colours_is_gained_when_the_window_ends_without_them() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"cho hi\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    assert_eq!(
        term.reader.timer(1300),
        says(vec![Speech::Gained {
            row: 0,
            text: "ho hi".to_owned()
        }])
    );
}

#[test]
fn text_held_for_colours_and_gone_at_the_next_read_with_them_is_dropped() {
    // "Colours": the read with colours settles the hold, though the caret's
    // line says nothing; the suggestion it held is no longer shown.
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho hi\x1b[0m\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    assert_eq!(
        term.write_coloured("\x1b[K", 1060),
        step(Vec::new(), vec![withheld(0, Reason::LostText)], None)
    );
    assert_eq!(term.reader.timer(1300), quiet(None));
}

#[test]
fn text_held_for_colours_and_still_shown_in_the_typings_colours_is_gained() {
    // "Colours": Enter leaves the caret's line unanswered, and the read
    // with colours finds the held text in the typing's colours.
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"cho hi\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    term.key(KeyKind::Enter, 1100);
    assert_eq!(
        term.write_coloured("\r\n", 1150),
        says(vec![Speech::Gained {
            row: 0,
            text: "ho hi".to_owned()
        }])
    );
    assert_eq!(term.reader.timer(1400), quiet(None));
}

#[test]
fn text_held_for_colours_and_still_shown_in_other_colours_is_a_suggestion() {
    // "Colours": Enter leaves the caret's line unanswered, and the read
    // with colours finds the held text in other colours, a suggestion
    // ("Suggestions"), spoken as an answer to the keys before the output.
    let mut term = Term::new(20, 4, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho hi\x1b[0m\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    term.key(KeyKind::Enter, 1100);
    assert_eq!(
        term.write_coloured("\r\nok\r\n$ ", 1150),
        says(vec![
            Speech::Suggestion {
                row: 0,
                text: "ho hi".to_owned()
            },
            line(1, "ok"),
            line(2, "$")
        ])
    );
    assert_eq!(term.reader.timer(1400), quiet(None));
}

#[test]
fn a_suggestion_typed_along_in_a_colourless_read_is_carried_and_not_spoken_again() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    assert_eq!(
        term.write_coloured("c\x1b[90mho hi\x1b[0m\x1b[5D", 1050),
        says(vec![
            echo(0, "c"),
            Speech::Suggestion {
                row: 0,
                text: "ho hi".to_owned()
            }
        ])
    );
    term.typed("h", 2000);
    term.terminal.write(b"h");
    assert_eq!(term.read_colourless(2050), says(vec![echo(0, "h")]));
    let colours = term.colours();
    assert_eq!(term.take(2100, false, Some(&colours)), quiet(None));
}

#[test]
fn a_colourless_read_in_a_keys_window_leaves_the_emphasis_to_the_next_read_with_colours() {
    let mut term = Term::new(20, 5, 10);
    term.write("fruits:\r\napple\r\nbanana\r\n$ ", 100);
    let plain = |length| ColourRun {
        column: 0,
        length,
        foreground: 0x00cc_cccc,
        background: 0,
    };
    let lit = |length| ColourRun {
        column: 0,
        length,
        foreground: 0,
        background: 0x00cc_cccc,
    };
    term.key(KeyKind::Other, 1000);
    assert_eq!(term.read_colourless(1050), quiet(None));
    let colours = vec![
        vec![plain(20)],
        vec![lit(5), plain(15)],
        vec![plain(20)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![answer(1, "apple")])
    );
}

#[test]
fn a_rows_emphasis_drawn_after_the_keys_first_read_with_colours_is_their_answer() {
    let mut term = Term::new(20, 5, 10);
    term.write("fruits:\r\napple\r\nbanana\r\n$ ", 100);
    let plain = |length| ColourRun {
        column: 0,
        length,
        foreground: 0x00cc_cccc,
        background: 0,
    };
    let lit = |length| ColourRun {
        column: 0,
        length,
        foreground: 0,
        background: 0x00cc_cccc,
    };
    let unlit = vec![vec![plain(20)]; 4];
    term.key(KeyKind::Other, 1000);
    // A read with colours before the program drew the key's answer.
    assert_eq!(term.take(1010, false, Some(&unlit)), quiet(None));
    let colours = vec![
        vec![plain(20)],
        vec![lit(5), plain(15)],
        vec![plain(20)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![answer(1, "apple")])
    );
}

// Each line's hold, released or dropped: the cases neither the transcripts
// nor the oracle pin.

#[test]
fn a_line_that_lost_its_unfinished_word_holds_nothing() {
    // "Growing lines": a line that lost text no longer holds its unfinished
    // word, so no quiet period waits for it.
    let mut term = Term::new(30, 5, 10);
    term.write("abc", 100);
    term.write("de", 200);
    assert_eq!(
        term.write("\x1b[2D\x1b[K", 300),
        step(Vec::new(), vec![withheld(0, Reason::LostText)], None)
    );
}

#[test]
fn a_volatile_caret_line_answered_by_a_key_stays_volatile() {
    // "Volatile rows": a key's answer on a volatile line ends its settling
    // but not its volatility, so its next change, 3.9 seconds after the
    // last, is held at once, until 1.5 times that interval has passed.
    let mut term = Term::new(20, 3, 10);
    term.write("1 $ ", 100);
    // Each rewrite puts the caret back after the prompt.
    assert_eq!(
        term.write("\r2\x1b[1;5H", 1100),
        says(vec![changed(0, "2 $")])
    );
    assert_eq!(
        term.write("\r3\x1b[1;5H", 2100),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(3600))
    );
    term.typed("l", 2200);
    assert_eq!(term.write("l", 2250), says(vec![echo(0, "l")]));
    assert_eq!(
        term.write("\r4\x1b[1;6H", 6000),
        step(
            Vec::new(),
            vec![withheld(0, Reason::Volatile)],
            Some(11_850)
        )
    );
}

#[test]
fn a_volatile_rows_held_word_spoken_as_the_caret_leaves_keeps_it_volatile() {
    // "Growing lines" and "Volatile rows": a volatile row that grows holds
    // its unfinished word, and stays volatile once the caret leaving speaks
    // the word, so its next change, 3 seconds after the last, is held.
    let mut term = Term::new(20, 4, 10);
    term.write("W 0", 100);
    assert_eq!(term.write("\rW 1", 1100), says(vec![changed(0, "1")]));
    assert_eq!(
        term.write("\rW 2", 1600),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(2600))
    );
    assert_eq!(
        term.write("\rW 1", 2000),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(3000))
    );
    assert_eq!(
        term.write(" x", 2100),
        step(
            Vec::new(),
            vec![withheld(0, Reason::UnfinishedWord)],
            Some(3100)
        )
    );
    // A prompt below it, kept, so that the row's rewrite pairs as one.
    assert_eq!(
        term.write("\r\n$ ", 2200),
        says(vec![growth(0, " x"), line(1, "$")])
    );
    assert_eq!(
        term.write("\x1b[1;1HW 2 x\x1b[2;3H", 5000),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(9500))
    );
}

#[test]
fn a_volatile_row_a_key_changed_stays_volatile_until_its_hold_is_released() {
    // "Rows the keys own" and "Volatile rows": the keys' hold replaces the
    // row's settling but not its volatility.
    let mut term = Term::new(20, 5, 10);
    term.write("cpu 10%\r\n$ ", 100);
    assert_eq!(
        term.write("\x1b[1;1Hcpu 20%\x1b[2;3H", 1600),
        says(vec![changed(0, "20%")])
    );
    assert_eq!(
        term.write("\x1b[1;1Hcpu 30%\x1b[2;3H", 3100),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(5350))
    );
    term.key(KeyKind::Other, 5300);
    assert_eq!(
        term.write("\x1b[1;1Hcpu 40%\x1b[2;3H", 5320),
        step(
            Vec::new(),
            vec![withheld(0, Reason::HeldForKeys)],
            Some(6300)
        )
    );
    assert_eq!(
        term.write("\x1b[1;1Hcpu 50%\x1b[2;3H", 5700),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(9600))
    );
}

#[test]
fn a_held_row_a_full_history_rotates_out_is_spoken_as_held_before_the_output() {
    // A held line the rotation carried above the read's start is spoken as
    // it was last read, by the changed-word rule against what it last said,
    // before the read's output.
    let mut term = Term::new(20, 3, 2);
    term.write("h0\r\nh1\r\nW 0\r\nx\r\ny", 100);
    assert_eq!(
        term.write("\x1b[1;1HW 1\x1b[3;2H", 1100),
        says(vec![changed(2, "1")])
    );
    assert_eq!(
        term.write("\x1b[1;1HW 2\x1b[3;2H", 1600),
        step(Vec::new(), vec![withheld(2, Reason::Volatile)], Some(2600))
    );
    assert_eq!(
        term.write("\r\nl1\r\nl2\r\nl3", 1700),
        says(vec![
            Speech::Held {
                text: "2".to_owned()
            },
            line(2, "l1"),
            line(3, "l2"),
            line(4, "l3")
        ])
    );
}

#[test]
fn a_held_word_is_dropped_unspoken_when_the_focus_leaves() {
    // "The focus": output written while the focus is elsewhere is never
    // heard, a held word included.
    let mut term = Term::new(30, 5, 10);
    term.write("abc", 100);
    term.write("de", 200);
    assert_eq!(term.reader.blur(), quiet(None));
    assert_eq!(term.reader.timer(1200), quiet(None));
}

#[test]
fn turning_report_new_output_off_drops_a_held_word_unspoken() {
    let mut term = Term::new(30, 5, 10);
    term.write("abc", 100);
    term.write("de", 200);
    let off = Settings {
        report_new_output: false,
        ..Settings::default()
    };
    assert_eq!(term.reader.set_settings(off), quiet(None));
    assert_eq!(term.reader.timer(1200), quiet(None));
}

#[test]
fn with_output_off_text_held_for_colours_is_dropped_at_the_next_read() {
    // "Colours" with "report new output" off: text after the caret held for
    // colours is settled by the next read, which reports nothing.
    let settings = Settings {
        report_new_output: false,
        ..Settings::default()
    };
    let mut term = Term::with(20, 3, 10, settings);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"cho hi\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    assert_eq!(term.read(1400), quiet(None));
}

// The reader restored from its serialized form, as Core's flight recorder
// dumps and replays it ("Where it runs").

/// The steps of a session of typing at a prompt, output, a redrawn row and
/// a recalled line, in which after `restore_after` inputs the reader is
/// serialized and restored and the rest are given to the restored reader.
fn session(restore_after: Option<usize>) -> Vec<Step> {
    let mut term = Term::new(20, 5, 10);
    let mut steps = Vec::new();
    let inputs: [&dyn Fn(&mut Term) -> Step; 10] = [
        &|term| term.write("$ ", 100),
        &|term| term.typed("l", 1000),
        &|term| term.write_coloured("l", 1050),
        &|term| term.typed("s", 1200),
        &|term| term.write_coloured("s", 1250),
        &|term| term.key(KeyKind::Enter, 2000),
        &|term| term.write("\r\none\r\nprogress 10%\r\n", 2050),
        &|term| term.write("\x1b[Aprogress 20%\r\n$ ", 5000),
        &|term| term.key(KeyKind::Caret(Unit::Line), 6000),
        &|term| term.write_coloured("ls", 6050),
    ];
    for (taken, input) in inputs.iter().enumerate() {
        steps.push(input(&mut term));
        if restore_after == Some(taken + 1) {
            let json = serde_json::to_string(&term.reader).expect("the reader serializes");
            let restored: TerminalReader =
                serde_json::from_str(&json).expect("the reader deserializes");
            assert_eq!(restored, term.reader, "the restored reader is the reader");
            term.reader = restored;
        }
    }
    steps
}

#[test]
fn a_reader_serialized_mid_session_and_restored_gives_the_same_steps() {
    let whole = session(None);
    for restore_after in 1..whole.len() {
        assert_eq!(
            session(Some(restore_after)),
            whole,
            "restored after {restore_after} inputs"
        );
    }
}

// A read identical to the last, which the outpost could leave unsent
// (decision 1 of the plan for moving the reader into Core).

/// One read of `terminal` at `at_ms` as the outpost takes it, given to
/// `reader`, read again at once as a count read or with its history block
/// when the rules ask, and the query of the next read.
fn corpus_read(
    terminal: &Terminal,
    reader: &mut TerminalReader,
    query: &mut Query,
    at_ms: u64,
) -> Step {
    let mut taken = 0;
    loop {
        let snapshot = terminal.snapshot(query).expect("a simulated read");
        taken += 1;
        let read = Read {
            text: ReadText::unpadded(&snapshot.text),
            start: start_of(query, &snapshot),
            screen: snapshot.screen,
            at_document_start: snapshot.at_document_start,
            alternate: snapshot.alternate,
            first_row: snapshot.first_row,
            caret_rows_to_end: snapshot.caret_rows_to_end,
            caret_line: snapshot.caret_line,
            caret_column: snapshot.caret_column,
            at_ms,
            above: usize::try_from(snapshot.above).expect("a few rows"),
        };
        let step = reader.read(&read, false, None);
        let height = step.outcome.as_ref().map_or(0, |outcome| outcome.height);
        let screen_rows = u32::try_from(height).expect("a small screen");
        if step.count_read || step.history_block {
            assert_eq!(taken, 1, "a read is taken again at most once");
            *query = if step.count_read {
                Query {
                    count: true,
                    ..*query
                }
            } else {
                Query {
                    start: None,
                    screen_rows,
                    count: false,
                    above: screen_rows,
                }
            };
            continue;
        }
        let blank = step.outcome.as_ref().is_some_and(|outcome| outcome.blank);
        *query = Query {
            start: if blank {
                query.start
            } else {
                Some(snapshot.next_start)
            },
            screen_rows,
            count: false,
            above: u32::try_from(reader.memory().above()).expect("a small screen"),
        };
        return step;
    }
}

/// What the rules say over a corpus stream in `flavor`, read as the oracle
/// reads it, a read after each chunk and one after the quiet period, with
/// the quiet-period timer run when it comes due, as Core runs it; and, with
/// `twice`, each read followed by another with nothing written between, at
/// the time of the read after it: the read the outpost would take next,
/// identical to the last but for its time. A read taken again says and
/// withholds nothing.
fn corpus_speech((name, stream): (&str, &Stream), flavor: Flavor, twice: bool) -> Vec<Speech> {
    const QUIET_MS: u64 = 10_000;
    let mut terminal = Terminal::new(flavor, 120, 30, history(flavor));
    let mut reader = TerminalReader::new(Settings::default());
    let mut query = Query::default();
    let mut speech = Vec::new();
    let mut due: Option<u64> = None;
    // The timer, run at each time it came due before `at_ms`.
    let timers = |reader: &mut TerminalReader,
                  due: &mut Option<u64>,
                  speech: &mut Vec<Speech>,
                  at_ms: u64| {
        while let Some(at) = due.filter(|at| *at <= at_ms) {
            let step = reader.timer(at);
            speech.extend(step.speech);
            *due = step.timer;
        }
    };
    let time = |chunk: usize| {
        stream
            .at_ms
            .get(chunk)
            .copied()
            .unwrap_or(u64::try_from(chunk).expect("a few chunks") * 10)
    };
    let last = time(stream.chunks.len().saturating_sub(1)) + QUIET_MS;
    for chunk in 0..=stream.chunks.len() {
        if let Some(bytes) = stream.chunks.get(chunk) {
            terminal.write(bytes.as_bytes());
        }
        let at_ms = if chunk < stream.chunks.len() {
            time(chunk)
        } else {
            last
        };
        timers(&mut reader, &mut due, &mut speech, at_ms);
        let step = corpus_read(&terminal, &mut reader, &mut query, at_ms);
        speech.extend(step.speech);
        due = step.timer;
        if twice {
            let next_ms = if chunk + 1 < stream.chunks.len() {
                time(chunk + 1)
            } else {
                last
            };
            timers(&mut reader, &mut due, &mut speech, next_ms);
            let again = corpus_read(&terminal, &mut reader, &mut query, next_ms);
            due = again.timer;
            assert_eq!(
                (again.speech, again.withheld),
                (Vec::new(), Vec::new()),
                "{name} in {flavor:?}: the read after chunk {chunk} taken again at {next_ms} says nothing"
            );
        }
    }
    speech
}

#[test]
fn every_corpus_stream_with_each_read_given_twice_says_what_it_says_with_each_read_once() {
    let corpus = streams();
    assert!(!corpus.is_empty(), "the corpus has no streams");
    for (name, stream) in &corpus {
        for flavor in [Flavor::ConsoleHost, Flavor::WindowsTerminal] {
            assert_eq!(
                corpus_speech((name, stream), flavor, true),
                corpus_speech((name, stream), flavor, false),
                "{name} in {flavor:?}"
            );
        }
    }
}
