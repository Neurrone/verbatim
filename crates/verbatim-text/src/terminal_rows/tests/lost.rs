//! Reads that lost what came between: floods, refused starts, and the screens
//! set aside.

use verbatim_term_sim::Flavor;

use super::{NEW, Watch, kept, kept_row};
use crate::terminal_rows::{
    Anchor, Lost, NewRow, Read, ReadStart, ReadText, Switch, TerminalMemory, hash,
};

#[test]
fn a_lost_read_whose_rows_moved_above_it_is_all_new() {
    // Ten lines into a full history move it further than the read covers,
    // so the read keeps nothing of the last read and is lost: every row of
    // it is new, and more went by than it shows ("A lost read").
    let mut watch = Watch::console(10, 3, 20);
    let lines = (1..=30)
        .map(|line| format!("{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    watch.write(&lines);
    let more = (31..=40)
        .map(|line| format!("{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let outcome = watch.write(&more);
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(outcome.lost, Some(Lost::MoreThan));
    assert_eq!(outcome.rows, [NEW, NEW, NEW, NEW, NEW, kept(22)]);
}

#[test]
fn a_lost_read_whose_rows_fit_twice_aligns_only_its_screen() {
    // Alternating lines moved by an odd number of rows: the rows above the
    // last read's screen no longer read the same, and the last read's rows
    // fit at more than one place, so the read is lost: only its visible
    // screen is aligned, and what went by has no count ("A lost read").
    let mut watch = Watch::console(10, 3, 6);
    watch.write("a\r\nb\r\na\r\nb\r\na\r\nb\r\na\r\nb\r\na\r\nb\r\n");
    let outcome = watch.write("a\r\nb\r\na\r\n");
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(outcome.lost, Some(Lost::Uncounted));
    let mut rows = vec![NewRow::Shown; 3];
    rows.extend([kept(3), kept(4), NEW]);
    assert_eq!(outcome.rows, rows);
}

#[test]
fn a_lost_reads_anchor_on_a_kept_row_follows_it_and_any_other_keeps_its_place() {
    // The lost read above, its last read's rows three rows further up: the
    // mark on a row the visible screen's alignment kept follows that row,
    // and the mark on a row it did not keep stays at its place, three rows
    // up, with its own line, by which it is found ("A lost read"; Claude,
    // 2026-11-27; "Moving by command": Claude, 2026-11-28).
    let mut watch = Watch::console(10, 3, 6);
    watch.write("a\r\nb\r\na\r\nb\r\na\r\nb\r\na\r\nb\r\na\r\nb\r\n");
    let anchor = |row: isize, text: &str| Anchor {
        row,
        column: 0,
        line_hash: hash(text),
    };
    assert_eq!(watch.memory.add_mark(3), Some(anchor(3, "b")));
    assert_eq!(watch.memory.add_mark(5), Some(anchor(5, "b")));
    let outcome = watch.write("a\r\nb\r\na\r\n");
    assert_eq!(outcome.lost, Some(Lost::Uncounted));
    assert_eq!(outcome.old[3], kept_row(3));
    assert_eq!(watch.texts(), ["a", "b", "a", "b", "a", ""]);
    assert_eq!(watch.memory.marks(), [anchor(3, "b"), anchor(2, "b")]);
}

/// A read of `rows`, each padded to 10 cells, its screen the last
/// `screen` of them and its caret at the end of the last.
fn read_of(rows: &[&str], screen: usize, at_document_start: bool, at_ms: u64) -> Read {
    let padded: Vec<String> = rows.iter().map(|row| format!("{row:10}")).collect();
    let last = padded.last().cloned().unwrap_or_default();
    Read {
        text: ReadText::unpadded(&padded.join("\r\n")),
        screen: padded[padded.len() - screen..].join("\r\n"),
        at_document_start,
        alternate: rows.len() == screen && at_document_start,
        first_row: if at_document_start {
            padded[0].clone()
        } else {
            String::new()
        },
        caret_rows_to_end: 1,
        caret_line: last,
        caret_column: rows.last().map_or(0, |row| row.len()),
        at_ms,
        ..Read::default()
    }
}

/// A memory that read a shell's screen at the document's start, "h1",
/// "h2" and "$ pi", and then a new screen whose start was refused, so that
/// the shell's screen is aside ("The aside screen").
fn with_the_shell_aside() -> TerminalMemory {
    let mut memory = TerminalMemory::new();
    assert!(
        memory
            .read(&read_of(&["h1", "h2", "$ pi"], 3, true, 0), true)
            .first
    );
    let opened = memory.read(
        &Read {
            start: ReadStart::Refused,
            ..read_of(&["q1", "q2", "q3"], 3, true, 100)
        },
        true,
    );
    assert_eq!(opened.switch, Switch::New);
    memory
}

/// `count` numbered lines of `word`, each ended with a line break.
pub(super) fn numbered(word: &str, count: usize) -> String {
    (1..=count)
        .map(|line| format!("{word}{line}\r\n"))
        .collect::<Vec<_>>()
        .concat()
}

#[test]
fn a_flood_larger_than_the_buffer_from_a_fresh_screen_is_a_lost_read() {
    // A fresh console host's screen starts at the document's start; one
    // write of more lines than the buffer holds before the next read keeps
    // nothing of it, and with no screen set aside the read is lost, the
    // last read's rows nowhere in it: more than the buffer went by ("Screens", "A lost read").
    let mut watch = Watch::console(10, 3, 6);
    watch.write("$ run\r\n");
    let outcome = watch.write(&(numbered("n", 20) + "$ "));
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(outcome.switch, Switch::None);
    assert_eq!(outcome.lost, Some(Lost::MoreThan));
    assert_eq!(outcome.rows, [NEW; 9]);
}

#[test]
fn a_flood_larger_than_the_history_after_windows_terminals_clear_is_a_lost_read() {
    // Windows Terminal's clear empties the history and is a new screen,
    // setting the screen before it aside; the typing on the cleared screen
    // keeps it there, its screen at the document's start. A write of more
    // than the history then keeps nothing of the prompt's screen, and the
    // aside screen's rows left with the clear, so the read is lost ("The
    // aside screen", "A lost read"). The flood's last line repeats a row of
    // the aside screen, but nearer the document's end than that row was, so
    // it is not found there.
    let mut watch = Watch::new(Flavor::WindowsTerminal, 10, 3, 6);
    watch.write("a\r\nb\r\nn20\r\nc\r\n$ clear");
    let cleared = watch.write("\x1b[H\x1b[2J\x1b[3J$ ");
    assert_eq!(cleared.switch, Switch::New);
    watch.write("run\r\n");
    let outcome = watch.write(&(numbered("n", 20) + "$ "));
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(outcome.switch, Switch::None);
    assert_eq!(outcome.lost, Some(Lost::MoreThan));
}

#[test]
fn a_pager_closing_over_more_than_two_screens_of_history_is_a_new_screen() {
    // The pager's own reads keep its rows as it scrolls, its screen at the
    // document's start, so the shell's screen stays aside; closing it keeps
    // nothing of the pager's screen, and the shell's rows are found at
    // their places, so it is a new screen: its visible rows new, the rows
    // above them history ("The aside screen", "Screens").
    let mut watch = Watch::console(10, 3, 20);
    watch.write(&(numbered("h", 8) + "$ less"));
    let opened = watch.write("\x1b[?1049h\x1b[Hp1\r\np2\r\n:");
    assert_eq!(opened.switch, Switch::New);
    let scrolled = watch.write("\r\x1b[Kp3\r\n:");
    assert_eq!(scrolled.switch, Switch::None);
    let closed = watch.write("\x1b[?1049l");
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(closed.switch, Switch::New);
    assert_eq!(closed.lost, None);
    let mut rows = vec![NewRow::Shown; 6];
    rows.extend([NEW; 3]);
    assert_eq!(closed.rows, rows);
}

#[test]
fn a_full_screen_program_closing_over_a_full_buffer_and_two_new_lines_is_a_new_screen() {
    // With the buffer full, the shell's two lines after the program closed
    // move its rows up two places: the aside screen's rows are found higher
    // than their places, so it is a new screen ("The aside screen").
    let mut watch = Watch::console(10, 3, 6);
    watch.write(&(numbered("h", 12) + "$ vim"));
    watch.write("\x1b[?1049h\x1b[Hv1\r\n~\r\n:");
    watch.write("\x1b[1;1Hv2");
    let closed = watch.write("\x1b[?1049l\r\nout\r\n$ ");
    assert_eq!(closed.switch, Switch::New);
    assert_eq!(closed.lost, None);
    let texts = watch.texts();
    assert_eq!(texts[texts.len() - 3..], ["$ vim", "out", "$"]);
}

#[test]
fn the_aside_screen_is_looked_for_only_in_the_read() {
    // A read that keeps nothing and does not hold the aside screen is lost,
    // though the aside screen's rows lie above it: its rows are new, more
    // than went by (Claude, 2026-11-27; "The aside screen", "A lost read").
    let mut memory = with_the_shell_aside();
    let far = memory.read(
        &Read {
            start: ReadStart::Kept,
            above: 3,
            ..read_of(&["o1", "o2", "o3", "o4", "o5", "o6", "o7"], 3, false, 200)
        },
        true,
    );
    assert_eq!(far.switch, Switch::None);
    assert_eq!(far.lost, Some(Lost::MoreThan));
    assert_eq!(far.rows, [NEW; 7]);
}

#[test]
fn a_read_keeping_something_with_its_screen_below_the_documents_start_drops_the_aside_screen() {
    // Back on a screen with history, a read that keeps something of the
    // last read drops the aside screen, so a later lost read that holds the
    // aside screen's rows is counted, not taken for that screen back ("The
    // aside screen").
    let mut memory = with_the_shell_aside();
    let kept_some = memory.read(
        &Read {
            start: ReadStart::Kept,
            ..read_of(&["q1", "q2", "q3", "r1"], 3, true, 200)
        },
        true,
    );
    assert_eq!(kept_some.switch, Switch::None);
    let far = memory.read(
        &Read {
            start: ReadStart::Kept,
            above: 3,
            ..read_of(
                &["h1", "h2", "$ pi", "s1", "s2", "s3", "s4", "s5", "s6"],
                3,
                false,
                300,
            )
        },
        true,
    );
    assert_eq!(far.switch, Switch::None);
    assert_eq!(far.lost, Some(Lost::MoreThan));
}

#[test]
fn a_page_that_keeps_no_row_sets_the_page_before_it_aside() {
    // A limit ("Limits"): a page that keeps no row of the page before it,
    // its status row included, with the caret off its line so that pairs
    // nothing either, is a new screen and sets that page aside in place of
    // the shell's screen, so the shell's screen coming back over its
    // history is not recognised: the read is lost, and counted as more than
    // went by.
    let mut watch = Watch::console(10, 3, 20);
    watch.write(&(numbered("h", 8) + "$ less"));
    watch.write("\x1b[?1049h\x1b[Hp1\r\np2\r\n:");
    let paged = watch.write("\x1b[H\x1b[2Jq1\r\nq2\r\n=\x1b[H");
    assert_eq!(paged.switch, Switch::New);
    let closed = watch.write("\x1b[?1049l");
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(closed.switch, Switch::None);
    assert_eq!(closed.lost, Some(Lost::MoreThan));
}

#[test]
fn a_history_printed_again_longer_is_found_lower_with_its_screen() {
    // A program erases the screen and the history and prints them again
    // with two lines added at the top, as Pi's regular mode does on
    // Control+O. The kept start still lies above the new screen, so it is
    // accepted, but the rows there are other text: found by text, the
    // screen's rows went two rows lower, and the history block's rows are
    // found at that one shift too, kept and silent; the rows above where
    // the last read's first row went are history ("The alignment").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng");
    let outcome = watch.write("\x1b[2J\x1b[3J\x1b[Hx\r\ny\r\na\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng");
    assert_eq!(watch.taken, 1, "one read");
    assert!(outcome.by_text, "found by text");
    assert!(outcome.rewritten, "rows found lower than their places");
    assert_eq!(watch.texts(), ["y", "a", "b", "c", "d", "e", "f", "g"]);
    assert_eq!(
        outcome.rows,
        [
            NewRow::Shown,
            NewRow::Shown,
            kept(1),
            kept(2),
            kept(3),
            kept(4),
            kept(5),
            kept(6)
        ]
    );
}

#[test]
fn the_history_blocks_text_printed_lower_while_the_screen_went_up_is_new() {
    // The history block's lines printed again in a full history: the
    // screen's row went up two rows with the buffer, and the history block's
    // text is printed again lower, which is new output, not the history
    // block moved down, though it would keep more rows ("The alignment").
    let mut watch = Watch::console(10, 3, 3);
    watch.write("h1\r\nh2\r\nh3\r\ns1\r\n\r\n");
    let outcome = watch.write("h1\r\nh2\r\nh3");
    assert_eq!(watch.taken, 1, "one read");
    assert!(outcome.by_text, "found by text");
    assert!(!outcome.rewritten, "no row found lower");
    assert_eq!(watch.texts(), ["h3", "s1", "", "h1", "h2", "h3"]);
    assert_eq!(outcome.rows, [kept(2), kept(3), kept(4), NEW, NEW, NEW]);
}

#[test]
fn a_stream_through_a_full_history_takes_no_vote_on_the_screens_shift() {
    // A stream through a full history moves every row up, so each read is
    // found by text and no row of the history block has its text lower
    // than its place: the vote on the screen rows' shift is never taken
    // ("The alignment"; `books/dev/src/reference/performance.md`, "The terminal memory's
    // cost, estimated").
    let mut watch = Watch::console(10, 3, 3);
    watch.write("s1\r\ns2\r\ns3\r\ns4\r\ns5\r\ns6\r\ns7");
    crate::terminal_rows::matching::VOTES.with(|votes| votes.set(0));
    for line in 8..=13 {
        let outcome = watch.write(&format!("\r\ns{line}"));
        assert!(outcome.by_text, "found by text");
    }
    assert_eq!(
        crate::terminal_rows::matching::VOTES.with(std::cell::Cell::get),
        0
    );
}

#[test]
fn more_than_a_screen_of_output_after_windows_terminals_clear_is_a_lost_read_all_new() {
    // `clear; dir` typed as one line: the clear erases the screen and the
    // history and the output that follows fills more than a screen before
    // the next read, the document shorter than before. The read's start is
    // refused and it keeps nothing, its screen does not start at the
    // document's start and no screen is aside, so it is lost and read again
    // as a count read, which holds nothing of the last read either: after a
    // start that shrank every row is new, counted as about, with the rows
    // above the read, none here ("Screens", "A lost read").
    let mut watch = Watch::new(Flavor::WindowsTerminal, 10, 3, 20);
    watch.write("p1\r\np2\r\np3\r\np4\r\np5\r\np6\r\n$ clear");
    let outcome = watch.write("\x1b[H\x1b[2J\x1b[3Jo1\r\no2\r\no3\r\no4\r\no5\r\n$ ");
    assert_eq!(watch.taken, 2, "a count read");
    assert_eq!(outcome.switch, Switch::None);
    assert_eq!(outcome.lost, Some(Lost::About { above: 0 }));
    assert_eq!(watch.texts(), ["o1", "o2", "o3", "o4", "o5", "$"]);
    assert_eq!(outcome.rows, [NEW; 6]);
}
