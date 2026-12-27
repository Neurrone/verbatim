//! The emulator's own behaviour. What the real terminals answer is checked by
//! the conformance tests.

use super::*;

fn terminal(height: usize, history: usize) -> Terminal {
    Terminal::new(Flavor::ConsoleHost, 10, height, history)
}

fn first_read(terminal: &Terminal) -> Snapshot {
    terminal
        .snapshot(&Query::default())
        .expect("the read succeeds")
}

#[test]
fn a_row_keeps_its_identity_as_the_screen_scrolls() {
    let mut terminal = terminal(2, 5);
    terminal.write(b"one\r\n");
    let id = terminal.grid().main.rows[0].id;
    terminal.write(b"two\r\nthree\r\n");
    let row = &terminal.grid().main.rows[0];
    assert_eq!((row.id, row.text().trim_end()), (id, "one"));
}

#[test]
fn a_main_range_inside_the_alternate_screen_reads_it_and_one_beyond_is_refused() {
    let mut terminal = terminal(2, 5);
    terminal.write(b"1\r\n2\r\n3\r\n4\r\n");
    let inside = Range::at(Position { row: 1, column: 0 });
    let beyond = Range::at(Position { row: 4, column: 0 });
    terminal.write(b"\x1b[?1049hALT");
    assert_eq!(
        terminal.text(Range {
            start: inside.start,
            end: Position { row: 1, column: 10 }
        }),
        Ok("ALT       ".to_owned())
    );
    assert_eq!(terminal.text(beyond), Err(Refused));
}

#[test]
fn the_row_a_wrap_scrolls_into_a_region_keeps_the_mark_of_its_place() {
    // A region of rows 2 and 3 of a screen of 4: "0123456789" fills the
    // region's bottom row, and "ab" wraps, scrolling the region.
    let mut terminal = terminal(4, 0);
    terminal.write(b"\x1b[2;3r\x1b[3;1H0123456789ab\x1b[4;1Hcd");
    let rows = &terminal.grid().main.rows;
    assert_eq!(
        [
            (rows[1].text().trim_end(), rows[1].wraps),
            (rows[2].text().trim_end(), rows[2].wraps),
        ],
        [("0123456789", true), ("ab", true)]
    );
    // So the row below the region continues the line.
    let read = first_read(&terminal);
    assert_eq!(
        read.text.split("\r\n").last(),
        Some("0123456789ab        cd        ")
    );
}
