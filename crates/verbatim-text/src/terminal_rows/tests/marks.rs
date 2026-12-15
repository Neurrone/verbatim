//! The review position and the command marks, kept on their text.

use super::lost::numbered;
use super::{Watch, kept};
use crate::terminal_rows::{Anchor, hash};

#[test]
fn the_review_position_stays_on_its_text_through_a_scroll_a_rotation_and_a_redraw() {
    let mut watch = Watch::console(10, 3, 2);
    watch.write("a\r\nb\r\nc");
    let place = watch
        .memory
        .add_place(watch.memory.anchor(1, 0).expect("a kept row"));
    watch.write("\r\nd");
    let review = |watch: &Watch, place| watch.memory.place(place).map(|anchor| anchor.row);
    assert_eq!(review(&watch, place), Some(1), "scrolled: still on b");
    watch.write("\r\ne\r\nf");
    assert_eq!(watch.texts(), ["b", "c", "d", "e", "f"]);
    assert_eq!(
        review(&watch, place),
        Some(0),
        "rotated: b is the first row of the screen above the screen"
    );
    let place = watch
        .memory
        .add_place(watch.memory.anchor(2, 0).expect("a kept row"));
    watch.write("\x1b[3;1Hg");
    assert_eq!(watch.texts(), ["b", "c", "d", "e", "g"]);
    assert_eq!(
        review(&watch, place),
        Some(2),
        "a redraw elsewhere: still on d"
    );
}

#[test]
fn the_review_position_on_a_gone_row_goes_to_the_nearest_surviving_row_above() {
    // The row it was on erased ("The review anchor and following"), it moves to the row above.
    let mut watch = Watch::console(10, 5, 10);
    watch.write("x\r\na\r\nb");
    let place = watch
        .memory
        .add_place(watch.memory.anchor(1, 0).expect("a kept row"));
    watch.write("\x1b[2;1H\x1b[2K");
    assert_eq!(watch.texts(), ["x", "", "b"]);
    assert_eq!(
        watch.memory.place(place),
        Some(Anchor {
            row: 0,
            column: 0,
            line_hash: hash("x")
        })
    );
}

#[test]
fn a_command_mark_above_the_read_keeps_its_place() {
    // Before the history is full a place is exact: the mark set on the
    // document's first row stays on that row however far output carries it
    // above the read ("Features and settings").
    let mut watch = Watch::console(10, 3, 100);
    watch.write("$ one");
    assert_eq!(
        watch.memory.add_mark(0),
        Some(Anchor {
            row: 0,
            column: 0,
            line_hash: hash("$ one")
        })
    );
    for line in 1..=20 {
        watch.write(&format!("\r\nl{line}"));
    }
    // The document's 21 rows end where the read does.
    let first = 21 - isize::try_from(watch.memory.rows().len()).expect("a few rows");
    assert_eq!(
        watch.memory.marks(),
        [Anchor {
            row: -first,
            column: 0,
            line_hash: hash("$ one")
        }]
    );
}

#[test]
fn a_command_mark_above_the_documents_start_is_dropped() {
    // A history of two rows: a read of the screen and a screen above it
    // starts at the document's start, which shows that the marked row left
    // the buffer.
    let mut watch = Watch::console(10, 3, 2);
    watch.write("$ one");
    watch.memory.add_mark(0);
    watch.write("\r\nl1");
    assert_eq!(watch.memory.marks().len(), 1);
    for line in 2..=8 {
        watch.write(&format!("\r\nl{line}"));
    }
    assert_eq!(watch.memory.marks(), []);
}

#[test]
fn command_marks_are_capped_the_oldest_dropped_first() {
    let mut watch = Watch::console(10, 3, 100);
    watch.write("a\r\nb");
    // A mark is set once on its line.
    watch.memory.add_mark(0);
    watch.memory.add_mark(0);
    assert_eq!(watch.memory.marks().len(), 1);
    // As many marks as are kept, each moved to a place of its own above.
    let above = |number: usize| Anchor {
        row: -isize::try_from(number).expect("a count"),
        column: 0,
        line_hash: hash("a"),
    };
    watch
        .memory
        .replace_mark(watch.memory.marks()[0], Some(above(1)));
    for number in 2..=crate::terminal_rows::MARKS {
        let mark = watch.memory.add_mark(0).expect("the row is kept");
        watch.memory.replace_mark(mark, Some(above(number)));
    }
    assert_eq!(watch.memory.marks().len(), crate::terminal_rows::MARKS);
    watch.memory.add_mark(1);
    let marks = watch.memory.marks();
    assert_eq!(marks.len(), crate::terminal_rows::MARKS);
    assert_eq!(marks[0], above(2));
    assert_eq!(
        marks[crate::terminal_rows::MARKS - 1],
        Anchor {
            row: 1,
            column: 0,
            line_hash: hash("b")
        }
    );
}

#[test]
fn the_newest_mark_is_followed_until_dropped() {
    let mut watch = Watch::console(10, 3, 2_000);
    watch.write("$ one");
    let set = watch.memory.add_mark(0);
    assert_eq!(watch.memory.newest_mark(), set);
    // Followed across a read, as every mark is.
    for line in 1..=20 {
        watch.write(&format!("\r\nl{line}"));
    }
    let moved = watch.memory.marks()[0];
    assert_ne!(Some(moved), set);
    assert_eq!(watch.memory.newest_mark(), Some(moved));
    // Dropped.
    watch.memory.replace_mark(moved, None);
    assert_eq!(watch.memory.newest_mark(), None);
    // The cap evicts the oldest mark, never the one just set.
    let last = watch.memory.rows().len() - 1;
    for number in 1..=crate::terminal_rows::MARKS {
        let mark = watch.memory.add_mark(last).expect("the row is kept");
        let above = Anchor {
            row: -isize::try_from(number).expect("a count"),
            ..mark
        };
        watch.memory.replace_mark(mark, Some(above));
    }
    let newest = watch.memory.add_mark(last);
    assert_eq!(watch.memory.marks().len(), crate::terminal_rows::MARKS);
    assert_eq!(watch.memory.newest_mark(), newest);
    assert_eq!(watch.memory.marks().last().copied(), newest);
}

#[test]
fn a_command_mark_survives_a_full_screen_program() {
    // A mark is set aside with the shell's screen while a full-screen
    // program shows its own, and comes back at its place, counted from the
    // read's end, when the shell's screen does ("The aside screen").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("$ ls\r\nfile\r\n$ vim");
    watch.memory.add_mark(0);
    watch.write("\x1b[?1049h\x1b[Hhello\r\n~\r\n:q\x1b[H");
    assert_eq!(watch.memory.marks(), []);
    watch.write("\x1b[?1049l");
    assert_eq!(
        watch.memory.marks(),
        [Anchor {
            row: 0,
            column: 0,
            line_hash: hash("$ ls")
        }]
    );
}

#[test]
fn the_review_position_above_a_refused_start_is_found_by_its_text_or_goes_to_the_caret() {
    // A program erases the screen and the history and prints them again
    // shorter, refusing the read's start, as Pi's regular mode does on its
    // second Control+O. The rows above the read are gone, the document
    // having shrunk beneath them: the review position there is found again
    // by its line's text, or, with no row of that text, goes to the caret
    // ("The review cursor").
    for (line, row, column, found) in [("a2", 1, 0, "a2"), ("a3", 5, 2, "a9")] {
        let mut watch = Watch::console(10, 3, 20);
        watch.write("a1\r\na2\r\na3\r\na4\r\na5\r\na6\r\na7\r\na8\r\na9");
        let first = isize::try_from(watch.memory.first_kept()).expect("a few rows");
        let place = watch.memory.add_place(Anchor {
            row: first - 2,
            column: 0,
            line_hash: hash(line),
        });
        let outcome = watch.write("\x1b[2J\x1b[3J\x1b[Ha1\r\na2\r\nnew\r\na7\r\na8\r\na9");
        assert_eq!(watch.taken, 1, "one read");
        assert_eq!(watch.texts(), ["a1", "a2", "new", "a7", "a8", "a9"]);
        assert_eq!(outcome.rows[3..], [kept(6), kept(7), kept(8)]);
        assert_eq!(
            watch.memory.place(place),
            Some(Anchor {
                row,
                column,
                line_hash: hash(found)
            }),
            "{line}"
        );
    }
}

#[test]
fn the_review_position_on_a_gone_row_after_a_refused_start_never_moves_above_the_read() {
    // A program prints its history again shorter, below the document's
    // start, and the review position's row, in the last read's history
    // block, is gone with every row above it in the read: the rows above
    // the read are gone too, the document having shrunk beneath them, so
    // it goes to the caret ("The review cursor").
    let mut watch = Watch::console(10, 3, 20);
    watch.write(numbered("a", 20).trim_end());
    let first = watch.memory.first_kept();
    let kept_first = watch
        .memory
        .rows()
        .get(first)
        .map(|row| row.text.to_string());
    assert_eq!(kept_first.as_deref(), Some("a15"));
    let place = watch
        .memory
        .add_place(watch.memory.anchor(first + 2, 0).expect("a kept row"));
    let outcome = watch.write("\x1b[2J\x1b[3J\x1b[Hb1\r\nb2\r\nb3\r\nb4\r\na18\r\na19\r\na20");
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(watch.texts(), ["b2", "b3", "b4", "a18", "a19", "a20"]);
    assert_eq!(
        outcome.rows[3..],
        [kept(first + 3), kept(first + 4), kept(first + 5)]
    );
    assert_eq!(
        watch.memory.place(place),
        Some(Anchor {
            row: 5,
            column: 3,
            line_hash: hash("a20")
        })
    );
}
