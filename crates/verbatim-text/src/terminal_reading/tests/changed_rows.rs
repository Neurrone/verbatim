//! Rows drawn again, volatile rows, and a line compared with what it said.

use super::{Term, changed, line, quiet, says, step, withheld};
use crate::terminal_reading::difference::{Difference, changed_from};
use crate::terminal_reading::line_state::{LineState, RowState};
use crate::terminal_reading::{Reason, Screen};
use crate::terminal_rows::Text;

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

// "The review anchor and following": the review cursor.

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
