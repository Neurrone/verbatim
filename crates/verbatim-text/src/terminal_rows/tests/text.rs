//! A read's text split into rows and lines, and its prefixes.

use crate::terminal_rows::{ReadText, hash};

#[test]
fn no_character_takes_more_cells_than_its_bytes_and_none_below_u0800_more_than_one() {
    // A read's rows are split without measuring each character when these
    // hold ("Rows and the width"): a line of no more bytes than the width,
    // or of no more characters below U+0800 than the width, is one row.
    let wider: Vec<char> = (0..=u32::from(char::MAX))
        .filter_map(char::from_u32)
        .filter(|&c| {
            let cells = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            cells > c.len_utf8() || (u32::from(c) < 0x800 && cells > 1)
        })
        .collect();
    assert_eq!(wider, Vec::<char>::new());
}

/// Each row's text and whether it wraps.
fn shapes(rows: &[crate::terminal_rows::Row]) -> Vec<(String, bool)> {
    rows.iter()
        .map(|row| (row.text.to_string(), row.wraps))
        .collect()
}

#[test]
fn a_read_splits_at_each_crlf_as_str_split_does() {
    // A carriage return before the break stays in its line, and a line feed
    // alone is no break.
    let text = "a\r\r\n\nb\r\n\r\nc";
    assert_eq!(
        shapes(&crate::terminal_rows::rows_of(text, 10)),
        [
            ("a".to_owned(), false),
            ("\nb".to_owned(), false),
            (String::new(), false),
            ("c".to_owned(), false)
        ]
    );
    let padded = "ab  \r\n\r\n\nc \r\r\n\r\n";
    assert_eq!(ReadText::unpadded(padded).padded(), padded);
}

#[test]
fn a_line_splits_into_rows_by_cells_with_its_padding_counted_and_left_out() {
    // Wide characters take two cells; the padding fills rows of its own,
    // which hold nothing.
    let rows = crate::terminal_rows::splitting::split_rows(
        &ReadText::unpadded("ab界界cd\u{e9}       \r\nxy"),
        3,
    );
    assert_eq!(
        shapes(&rows),
        [
            ("ab".to_owned(), true),
            ("界".to_owned(), true),
            ("界c".to_owned(), true),
            ("d\u{e9}".to_owned(), true),
            (String::new(), true),
            (String::new(), false),
            ("xy".to_owned(), false)
        ]
    );
    assert_eq!(rows[0].line_hash, hash("ab界界cd\u{e9}"));
    assert_eq!(rows[6].line_hash, hash("xy"));
    assert_eq!(rows[6].hash, hash("xy"));
    let ascii = crate::terminal_rows::splitting::split_rows(&ReadText::unpadded("abcdefg   "), 4);
    assert_eq!(
        shapes(&ascii),
        [
            ("abcd".to_owned(), true),
            ("efg".to_owned(), true),
            (String::new(), false)
        ]
    );
}

#[test]
fn a_reads_lines_are_its_rows_up_to_each_that_does_not_wrap_and_its_last() {
    let rows = crate::terminal_rows::splitting::split_rows(
        &ReadText::unpadded("abcdefg\r\nhi\r\njklmn"),
        3,
    );
    let lines = crate::terminal_rows::splitting::lines(&rows);
    assert_eq!(
        lines
            .iter()
            .map(|line| (line.rows.clone(), line.text.to_string(), line.hash))
            .collect::<Vec<_>>(),
        [
            (0..3, "abcdefg".to_owned(), hash("abcdefg")),
            (3..4, "hi".to_owned(), hash("hi")),
            (4..6, "jklmn".to_owned(), hash("jklmn"))
        ]
    );
    // A last row that wraps still ends its line.
    let mut wrapping = rows.clone();
    wrapping.truncate(5);
    let lines = crate::terminal_rows::splitting::lines(&wrapping);
    assert_eq!(lines.last().map(|line| line.rows.clone()), Some(4..5));
    // The caret's column along its line counts the line's rows above its
    // row, and no row of a line above.
    assert_eq!(crate::terminal_rows::anchors::line_column(&rows, 2, 1), 7);
    assert_eq!(crate::terminal_rows::anchors::line_column(&rows, 3, 1), 1);
    assert_eq!(crate::terminal_rows::anchors::line_column(&rows, 5, 0), 3);
    // A line's rows from its first are those through the first that does
    // not wrap.
    let from = |first: usize| {
        crate::terminal_rows::anchors::line_from(&rows, first)
            .map(|row| row.text.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(from(0), ["abc", "def", "g"]);
    assert_eq!(from(3), ["hi"]);
    assert_eq!(from(4), ["jkl", "mn"]);
}

#[test]
fn a_prefix_ends_on_a_character_boundary_at_or_before_its_length() {
    let text = crate::terminal_rows::Text::from("\u{e9}e");
    assert_eq!(text.prefix(1).as_str(), "");
    assert_eq!(text.prefix(2).as_str(), "\u{e9}");
    assert_eq!(text.prefix(9).as_str(), "\u{e9}e");
}
