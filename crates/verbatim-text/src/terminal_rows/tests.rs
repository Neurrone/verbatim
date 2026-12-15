//! The memory and the alignment, one case of `books/dev/src/explanation/design/terminal-model.md`,
//! "The read", "The alignment", "Lingering", "Screens" and "Starting
//! again", each: a stream written into the simulated terminal, read as the
//! outpost reads it, and what the memory made of the read asserted whole.

mod lost;
mod marks;
mod screens;
mod text;

use verbatim_term_sim::{Flavor, Query, Terminal};

use super::{Lost, NewRow, OldRow, Outcome, Read, ReadStart, ReadText, Switch, TerminalMemory};

/// A terminal watched as the outpost watches it: each read starts where
/// the last said, a screen above it, with the height the memory found, and
/// is read again at once as a count read when the memory asks.
struct Watch {
    terminal: Terminal,
    memory: TerminalMemory,
    query: Query,
    at_ms: u64,
    /// How many snapshots the last read took.
    taken: usize,
}

/// Milliseconds between two reads.
const STEP_MS: u64 = 100;

impl Watch {
    /// A terminal of `flavor`, read once before anything is written.
    fn new(flavor: Flavor, width: usize, height: usize, history: usize) -> Self {
        let mut watch = Self {
            terminal: Terminal::new(flavor, width, height, history),
            memory: TerminalMemory::new(),
            query: Query::default(),
            at_ms: 0,
            taken: 0,
        };
        let first = watch.read();
        assert!(first.first, "the first read is the memory's first");
        watch
    }

    fn console(width: usize, height: usize, history: usize) -> Self {
        Self::new(Flavor::ConsoleHost, width, height, history)
    }

    /// Writes `bytes` and reads.
    fn write(&mut self, bytes: &str) -> Outcome {
        self.terminal.write(bytes.as_bytes());
        self.read()
    }

    /// Reads, reading again as a count read when the memory asks.
    fn read(&mut self) -> Outcome {
        self.at_ms += STEP_MS;
        let mut query = self.query;
        self.taken = 0;
        loop {
            let snapshot = self.terminal.snapshot(&query).expect("a simulated read");
            self.taken += 1;
            let read = Read {
                text: ReadText::unpadded(&snapshot.text),
                screen: snapshot.screen,
                start: ReadStart::answered(
                    query.start.is_some(),
                    usize::try_from(query.above).expect("a few rows"),
                    snapshot.from_start,
                    snapshot.rows_above,
                ),
                at_document_start: snapshot.at_document_start,
                alternate: snapshot.alternate,
                first_row: snapshot.first_row,
                caret_rows_to_end: snapshot.caret_rows_to_end,
                caret_line: snapshot.caret_line,
                caret_column: snapshot.caret_column,
                at_ms: self.at_ms,
                above: usize::try_from(snapshot.above).expect("a few rows"),
            };
            let outcome = self.memory.read(&read, true);
            let screen_rows = u32::try_from(outcome.height).expect("a small screen");
            if outcome.count_read {
                assert_eq!(self.taken, 1, "a count read is read at most once");
                query = Query {
                    count: true,
                    ..query
                };
                continue;
            }
            self.query = Query {
                start: Some(snapshot.next_start),
                screen_rows,
                count: false,
                above: u32::try_from(self.memory.above()).expect("a small screen"),
            };
            return outcome;
        }
    }

    /// The texts of the memory's rows.
    fn texts(&self) -> Vec<&str> {
        self.memory
            .rows()
            .kept()
            .iter()
            .map(|row| &*row.text)
            .collect()
    }
}

fn kept_row(to: usize) -> OldRow {
    OldRow::Kept(to)
}

fn kept(from: usize) -> NewRow {
    NewRow::Kept { from, moved: false }
}

fn moved(from: usize) -> NewRow {
    NewRow::Kept { from, moved: true }
}

const NEW: NewRow = NewRow::New;
const GONE: OldRow = OldRow::Gone { lingering: false };

#[test]
fn plain_output_is_new() {
    let mut watch = Watch::console(10, 5, 10);
    let outcome = watch.write("one\r\ntwo\r\n");
    assert_eq!(watch.texts(), ["one", "two", ""]);
    assert_eq!(outcome.rows, [NEW, NEW, NEW]);
    assert_eq!(outcome.old, [GONE]);
    assert_eq!(outcome.rotation, 0);
}

#[test]
fn a_scroll_keeps_the_rows_where_they_are() {
    let mut watch = Watch::console(10, 3, 10);
    watch.write("a\r\nb\r\nc");
    let outcome = watch.write("\r\nd\r\ne");
    assert_eq!(watch.texts(), ["a", "b", "c", "d", "e"]);
    assert_eq!(outcome.rows, [kept(0), kept(1), kept(2), NEW, NEW]);
    assert_eq!(outcome.rotation, 0);
}

#[test]
fn rotation_is_how_far_the_rows_moved_up() {
    // Five rows fill a buffer of five; the read after starts at the third,
    // less the block of the two rows above it, which after two more rows
    // holds the third's text: the block left the buffer.
    let mut watch = Watch::console(10, 3, 2);
    watch.write("1\r\n2\r\n3\r\n4\r\n5");
    let outcome = watch.write("\r\n6\r\n7");
    assert_eq!(watch.texts(), ["3", "4", "5", "6", "7"]);
    assert_eq!(outcome.rows, [kept(2), kept(3), kept(4), NEW, NEW]);
    assert_eq!(
        outcome.old,
        [
            OldRow::Left,
            OldRow::Left,
            OldRow::Kept(0),
            OldRow::Kept(1),
            OldRow::Kept(2)
        ]
    );
    assert_eq!(outcome.rotation, 2);
}

#[test]
fn a_footer_at_its_coordinate_is_kept_while_the_history_rotates() {
    // Output scrolls in a region above a footer on the last row, into a
    // full history: the transcript moves up with the rotation, and the
    // footer, which stays at its coordinate, is kept as moved against it.
    let mut watch = Watch::console(10, 3, 1);
    watch.write("\x1b[3;1Hfooter\x1b[1;2r\x1b[1;1Ha\r\nb\r\nc");
    let outcome = watch.write("\r\nd");
    assert_eq!(watch.texts(), ["b", "c", "d", "footer"]);
    assert_eq!(outcome.rows, [kept(1), kept(2), NEW, moved(3)]);
    assert_eq!(outcome.rotation, 1);
}

#[test]
fn a_footer_redrawn_in_place_is_rewritten() {
    let mut watch = Watch::console(20, 4, 10);
    watch.write("output\r\n\x1b[4;1Hstatus: busy\x1b[2;1H");
    let outcome = watch.write("\x1b[4;1H\x1b[2Kstatus: done\x1b[2;1H");
    assert_eq!(watch.texts(), ["output", "", "", "status: done"]);
    assert_eq!(
        outcome.rows,
        [
            kept(0),
            kept(1),
            kept(2),
            NewRow::Rewritten {
                from: 3,
                moved: false,
                alone: false,
            }
        ]
    );
}

#[test]
fn a_status_row_moved_down_a_row_pairs_with_its_old_self() {
    // Pi's regular mode: a streamed line written where the status row was,
    // and the rows below drawn again a row lower, the spinner changed: the
    // status row is paired with its old self between the kept rows
    // ("The alignment").
    let mut watch = Watch::console(20, 6, 10);
    watch.write("transcript\r\n\u{280b} Working...\r\n> editor\r\nfooter");
    let outcome =
        watch.write("\x1b[2;1H\x1b[Jstreamed\r\n\u{2819} Working...\r\n> editor\r\nfooter");
    assert_eq!(
        watch.texts(),
        [
            "transcript",
            "streamed",
            "\u{2819} Working...",
            "> editor",
            "footer"
        ]
    );
    assert_eq!(
        outcome.rows,
        [
            kept(0),
            NEW,
            NewRow::Rewritten {
                from: 1,
                moved: true,
                alone: false,
            },
            moved(2),
            moved(3)
        ]
    );
}

#[test]
fn an_ink_region_erased_and_drawn_again_at_once_is_kept() {
    let mut watch = Watch::console(20, 6, 10);
    watch.write("------\r\n> input\r\ncost $1\r\n");
    let outcome = watch.write("\x1b[3A\x1b[J------\r\n> input\r\ncost $1\r\n");
    assert_eq!(outcome.rows, [kept(0), kept(1), kept(2), kept(3)]);
}

#[test]
fn an_ink_region_caught_erased_lingers_and_is_taken_back() {
    // The region below a line of finished output, caught erased by a read
    // and drawn again by the next: its rows, at and below the caret, linger
    // and come back.
    let mut watch = Watch::console(20, 6, 10);
    watch.write("done\r\n------\r\n> input\r\ncost $1\r\n");
    let erased = watch.write("\x1b[3A\x1b[J");
    assert_eq!(
        erased.old,
        [
            kept_row(0),
            OldRow::Gone { lingering: true },
            OldRow::Gone { lingering: true },
            OldRow::Gone { lingering: true },
            GONE,
        ]
    );
    let back = watch.write("------\r\n> input\r\ncost $2\r\n");
    assert_eq!(watch.texts(), ["done", "------", "> input", "cost $2", ""]);
    assert_eq!(
        back.rows,
        [
            kept(0),
            NewRow::Returned { moved: false },
            NewRow::Returned { moved: false },
            NEW,
            NEW,
        ]
    );
}

#[test]
fn a_read_whose_screen_shows_no_text_changes_nothing_and_the_screen_comes_back() {
    // Ink's region erased whole, so the screen shows no text: the read
    // changes nothing, and the region drawn again is aligned with the
    // memory as it was, the cost rewritten ("A read with no text").
    let mut watch = Watch::console(20, 6, 10);
    watch.write("------\r\n> input\r\ncost $1\r\n");
    let erased = watch.write("\x1b[3A\x1b[J");
    assert!(erased.blank, "the screen shows no text");
    assert_eq!(watch.texts(), ["------", "> input", "cost $1", ""]);
    let back = watch.write("------\r\n> input\r\ncost $2\r\n");
    assert_eq!(watch.texts(), ["------", "> input", "cost $2", ""]);
    assert_eq!(
        back.rows,
        [
            kept(0),
            kept(1),
            NewRow::Rewritten {
                from: 2,
                moved: false,
                alone: false,
            },
            kept(3),
        ]
    );
}

#[test]
fn blank_lines_printed_to_clear_the_screen_change_nothing_and_output_after_them_is_new() {
    // A script that clears by printing a screen of blank lines: that read
    // shows no text and changes nothing, so the output after it is aligned
    // with the memory before the blank lines ("A read with no text").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("a\r\nb\r\nc\r\nd");
    let cleared = watch.write("\r\n\r\n\r\n");
    assert!(cleared.blank, "the screen shows no text");
    let outcome = watch.write("e");
    assert_eq!(watch.texts(), ["b", "c", "d", "", "", "e"]);
    assert_eq!(outcome.rows, [kept(1), kept(2), kept(3), NEW, NEW, NEW]);
}

#[test]
fn a_repeated_row_is_kept_in_place_rather_than_paired_with_a_copy() {
    // The rule could be kept as the new last row too; that moves it, in a
    // second block, so the copy in place is kept ("The alignment").
    let mut watch = Watch::console(10, 5, 10);
    watch.write("x\r\n----");
    let outcome = watch.write("\r\n----");
    assert_eq!(watch.texts(), ["x", "----", "----"]);
    assert_eq!(outcome.rows, [kept(0), kept(1), NEW]);
}

#[test]
fn a_row_moved_past_others_is_kept_where_its_text_went() {
    // A list drawn again with its first entry last: the longest common
    // subsequence keeps the entries that did not cross it, and the entry
    // whose text is on no other row is kept where that text went.
    let mut watch = Watch::console(10, 5, 10);
    watch.write("x\r\na\r\nb\r\nc");
    let outcome = watch.write("\x1b[2;1Hb\x1b[K\r\nc\x1b[K\r\na\x1b[K");
    assert_eq!(watch.texts(), ["x", "b", "c", "a"]);
    assert_eq!(outcome.rows, [kept(0), moved(2), moved(3), moved(1)]);
    assert_eq!(
        outcome.old,
        [
            OldRow::Kept(0),
            OldRow::Kept(3),
            OldRow::Kept(1),
            OldRow::Kept(2)
        ]
    );
}

#[test]
fn a_box_of_two_equal_borders_redrawn_lower_past_a_row_keeps_both_borders() {
    // An input box sent: its line printed above it as it was, and the box
    // drawn again lower. The subsequence keeps one border, after the line;
    // the other, which crossed the line, is kept at the nearest new row
    // with its text, though the text is on two rows ("The alignment").
    let mut watch = Watch::console(10, 8, 10);
    watch.write("x\r\n====\r\n> a\r\n  b\r\n====\x1b[3;4H");
    let outcome = watch.write("\x1b[2;1H\x1b[J> a\r\n  b\r\n* y\r\n====\r\n>\r\n====\x1b[6;2H");
    assert_eq!(
        watch.texts(),
        ["x", "> a", "  b", "* y", "====", ">", "===="]
    );
    assert_eq!(
        outcome.rows,
        [kept(0), moved(2), moved(3), NEW, kept(4), NEW, moved(1)]
    );
    assert_eq!(
        outcome.old,
        [
            kept_row(0),
            kept_row(6),
            kept_row(1),
            kept_row(2),
            kept_row(4)
        ]
    );
}

#[test]
fn a_row_kept_by_its_text_goes_to_the_nearest_copy() {
    // The rule moved past the two rows below it, and a copy of it printed
    // further down: the subsequence keeps the rows it crossed, and the rule
    // is kept at the copy nearer its place.
    let mut watch = Watch::console(10, 8, 10);
    watch.write("x\r\n-\r\na\r\nb");
    let outcome = watch.write("\x1b[2;1H\x1b[Ja\r\nb\r\n-\r\ny\r\n-");
    assert_eq!(watch.texts(), ["x", "a", "b", "-", "y", "-"]);
    assert_eq!(
        outcome.rows,
        [kept(0), moved(2), moved(3), moved(1), NEW, NEW]
    );
}

#[test]
fn a_wrapped_line_split_across_the_reads_top_grows() {
    // A line of seven rows on a screen of two: the read starts at its
    // sixth row, less a screen above it, so at its fourth row, which
    // continues it from above.
    let mut watch = Watch::console(4, 2, 10);
    watch.write("abcdefghijklmnopqrstuvwxyz12");
    let outcome = watch.write("34");
    assert_eq!(watch.texts(), ["mnop", "qrst", "uvwx", "yz12", "34"]);
    assert!(
        outcome.continued,
        "the first row continues a line from above"
    );
    assert_eq!(outcome.rows, [kept(3), kept(4), kept(5), kept(6), NEW]);
    assert_eq!(outcome.lines.len(), 1);
    assert_eq!(&*outcome.lines[0].text, "mnopqrstuvwxyz1234");
    assert_eq!(outcome.lines[0].grew_from, Some(16));
}

#[test]
fn windows_terminals_last_row_cut_a_cell_short_keeps_the_width() {
    // With no history the buffer's last row is the screen's, and Windows
    // Terminal gives it one cell short ("The terminals").
    let mut watch = Watch::new(Flavor::WindowsTerminal, 6, 3, 0);
    let outcome = watch.write("abc\r\ndef\r\nghi");
    assert_eq!((outcome.width, outcome.height), (6, 3));
    assert_eq!(watch.texts(), ["abc", "def", "ghi"]);
}

#[test]
fn a_rotation_between_one_and_two_screens_is_settled_in_one_read() {
    // A full history of 1 to 9 on a screen of three rotates by four, more
    // than a screen: the read, from a screen above the last read's screen,
    // still holds the last two rows of that screen, and the rows of the
    // history above the screen allow no smaller rotation ("The read").
    let mut watch = Watch::console(10, 3, 6);
    watch.write("1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9");
    let outcome = watch.write("\r\na\r\nb\r\nc\r\nd");
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(outcome.rotation, 4);
    assert!(outcome.lost.is_none(), "the history did not overflow");
    assert_eq!(watch.texts(), ["8", "9", "a", "b", "c", "d"]);
    assert_eq!(outcome.rows, [kept(7), kept(8), NEW, NEW, NEW, NEW]);
    let mut old = vec![OldRow::Above; 7];
    old.extend([OldRow::Kept(0), OldRow::Kept(1)]);
    assert_eq!(outcome.old, old);
}

#[test]
fn a_footer_over_more_output_than_the_history_holds_overflows() {
    // The read keeps no row of the last read at or above the caret, so it
    // is lost: every row it did not keep is new, the rows above the visible
    // screen included, counted as more than ("A lost read"); the footer
    // below the caret stays kept and silent.
    let mut watch = Watch::console(10, 3, 6);
    watch.write("\x1b[3;1Hfooter\x1b[1;2r\x1b[1;1Ha\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng\r\nh");
    let outcome = watch.write("\r\nn\r\no\r\np\r\nq\r\nr\r\ns\r\nt\r\nu\r\nv\r\nw\r\nx\r\ny");
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(watch.texts(), ["u", "v", "w", "x", "y", "footer"]);
    assert!(
        outcome.lost == Some(Lost::MoreThan),
        "more went by than the history holds"
    );
    assert_eq!(outcome.rows, [NEW, NEW, NEW, NEW, NEW, kept(8)]);
}

#[test]
fn a_row_paired_alone_by_likeness_elsewhere_starts_its_change_history_afresh() {
    // A status row below a kept row ticks twice, then is written over in
    // place with a line of output and the next tick is printed a row
    // lower: the alignment pairs the tick with the old status row, which
    // moved alone, with no neighbour kept in the same move, so its change
    // history starts afresh ("The alignment").
    let mut watch = Watch::console(12, 5, 10);
    watch.write("x\r\n1s");
    watch.write("\r2s");
    watch.write("\r3s");
    let outcome = watch.write("\rok\r\n4s");
    assert_eq!(watch.texts(), ["x", "ok", "4s"]);
    assert_eq!(
        outcome.rows,
        [
            kept(0),
            NEW,
            NewRow::Rewritten {
                from: 1,
                moved: true,
                alone: true,
            }
        ]
    );
}

#[test]
fn a_lingering_row_is_taken_back_in_another_line() {
    // A wrapped line's last row is erased, so it lingers, and its text is
    // printed again as a line of its own within the lingering time: the
    // nearest row with its text is the row taken back, with no condition on
    // its line ("Lingering").
    let mut watch = Watch::console(10, 5, 10);
    watch.write("abcdefghijxyz");
    let erased = watch.write("\x1b[2K");
    assert_eq!(erased.old, [kept_row(0), OldRow::Gone { lingering: true }]);
    let outcome = watch.write("\r\nxyz");
    assert_eq!(watch.texts(), ["abcdefghij", "", "xyz"]);
    assert_eq!(outcome.rows[2], NewRow::Returned { moved: true });
}

/// Windows Terminal's `cls` homes the caret onto the first row, then erases
/// and writes the prompt there. The caret's line is rewritten unless it only
/// lost text while the caret moved forward over cells both reads show the
/// same, compared along the whole line when it wraps; otherwise nothing is
/// kept or paired, a new screen ("The alignment").
#[test]
fn a_caret_line_is_rewritten_unless_it_only_lost_text_the_caret_moved_forward_over() {
    let rewritten = NewRow::Rewritten {
        from: 0,
        moved: false,
        alone: false,
    };
    // A new screen is a switch to it; the caret's line rewritten is no switch.
    let (new, none) = (Switch::New, Switch::None);
    for (width, caret, cleared, switch, rows) in [
        // The row only lost text, and the caret moved forward over
        // "ready> ".
        (30, "\x1b[H", "\x1b[2J\x1b[3Jready> ", new, vec![NEW]),
        // The row only lost text, but the caret is homed again, so did not
        // move forward over it.
        (
            30,
            "\x1b[H",
            "\x1b[2J\x1b[3Jready> \x1b[H",
            none,
            vec![rewritten],
        ),
        // The caret moves forward over "ready> ", unchanged, but the row's
        // text after it changed rather than only being lost.
        (
            30,
            "\x1b[H",
            "\x1b[2J\x1b[3Jready> zzz\x1b[1;8H",
            none,
            vec![rewritten],
        ),
        // The line wraps onto a second row in both reads. Compared whole, it
        // only lost text, though its first row alone gained some, and the
        // caret, on its second row, moved forward along the line from the
        // sixth cell, though its column in its row is behind where it was.
        (
            10,
            "\x1b[1;6H",
            "\x1b[2J\x1b[3J\x1b[H eady> .\\secr",
            new,
            vec![NEW, NEW],
        ),
    ] {
        let mut watch = Watch::new(Flavor::WindowsTerminal, width, 5, 20);
        watch.write("ready> .\\secret.ps1\r\nsecret\r\nready> cls");
        watch.write(caret);
        let cleared = watch.write(cleared);
        assert_eq!(cleared.rows, rows, "{width} {caret:?}");
        assert_eq!(cleared.switch, switch, "{width} {caret:?}");
    }
}

#[test]
fn a_space_dismissing_a_suggestion_leaves_the_caret_line_that_line() {
    // A space typed after "$ git sta" dismisses the grey suggestion after
    // it: the line only lost text and the caret moved forward, but over a
    // cell whose text changed, the suggestion's "t" now a space, so the row
    // is still the caret's line, rewritten ("The alignment").
    let mut watch = Watch::console(40, 3, 10);
    watch.write("ok\r\n$ git sta\x1b[90mtus --porcelain --branch\x1b[0m\x1b[2;10H");
    let typed = watch.write("\x1b[K ");
    assert_eq!(
        typed.rows,
        [
            kept(0),
            NewRow::Rewritten {
                from: 1,
                moved: false,
                alone: false
            }
        ]
    );
}

#[test]
fn blank_rows_above_the_screen_that_read_the_same_leave_the_rows_found_by_text() {
    // A full history whose rows above the last read's screen are blank:
    // after the buffer moved a row they read the same, but with no text
    // among them positions are not trusted, and the rows are found by
    // their text, moved up a row ("Positions").
    let mut watch = Watch::console(10, 3, 6);
    watch.write("1\r\n2\r\n3\r\n4\r\n\r\n\r\n\r\n\r\np\r\nq\r\nr");
    let outcome = watch.write("\r\ns");
    assert_eq!(watch.taken, 1, "one read");
    assert!(outcome.by_text, "found by text");
    assert_eq!(outcome.rotation, 1);
    assert_eq!(outcome.lost, None);
    assert_eq!(watch.texts(), ["", "", "p", "q", "r", "s"]);
    assert_eq!(
        outcome.rows,
        [kept(4), kept(5), kept(6), kept(7), kept(8), NEW]
    );
}
