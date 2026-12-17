//! A terminal's reads (`books/dev/src/explanation/design/terminal-model.md`, "Where it runs"):
//! Core asks the outpost for the reads it needs, aligns them in its terminal
//! model and applies the reading rules.

use serde::{Deserialize, Serialize};

/// A terminal's text without the spaces that pad its lines, as a
/// read carries it: each line's padding left out, and how
/// long each line was with it, so the text is rebuilt exactly
/// ([`TerminalText::padded`]). A screen of 120 columns whose lines hold a
/// few words each sends its words and one run of lengths.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalText {
    /// The text, lines parted by a carriage return and line feed, each
    /// without the spaces at its end.
    pub text: String,
    /// Each line's length with its padding, in characters, as runs of
    /// lines of one length: how many lines, and their length.
    pub lengths: Vec<(u32, u32)>,
}

impl TerminalText {
    /// `padded` without the spaces at the end of each of its lines.
    #[must_use]
    pub fn unpadded(padded: &str) -> Self {
        let mut text = String::with_capacity(padded.len() / 2);
        let mut lengths: Vec<(u32, u32)> = Vec::new();
        for (index, line) in padded.split("\r\n").enumerate() {
            if index > 0 {
                text.push_str("\r\n");
            }
            let length = u32::try_from(characters(line)).unwrap_or(u32::MAX);
            text.push_str(line.trim_end_matches(' '));
            match lengths.last_mut() {
                Some((count, last)) if *last == length => *count = count.saturating_add(1),
                _ => lengths.push((1, length)),
            }
        }
        Self { text, lengths }
    }

    /// The text with each line padded again to its length.
    #[must_use]
    pub fn padded(&self) -> String {
        let width = |length: u32| usize::try_from(length).unwrap_or(usize::MAX);
        let total: usize = self
            .lengths
            .iter()
            .map(|(count, length)| width(*count).saturating_mul(width(*length).saturating_add(2)))
            .sum();
        let mut padded = String::with_capacity(total.max(self.text.len()));
        let mut lengths = self
            .lengths
            .iter()
            .flat_map(|(count, length)| std::iter::repeat_n(width(*length), width(*count)));
        for (index, line) in self.text.split("\r\n").enumerate() {
            if index > 0 {
                padded.push_str("\r\n");
            }
            padded.push_str(line);
            let length = lengths.next().unwrap_or(0);
            let spaces = length.saturating_sub(characters(line));
            padded.extend(std::iter::repeat_n(' ', spaces));
        }
        padded
    }
}

/// How many characters `line` holds: its bytes when it is ASCII.
fn characters(line: &str) -> usize {
    if line.is_ascii() {
        line.len()
    } else {
        line.chars().count()
    }
}

/// A stretch of one row's cells in one foreground and background, as the
/// read program's colours give it ("Colours").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalColourRun {
    /// Its first column, in cells.
    pub column: u32,
    /// Its length, in cells.
    pub length: u32,
    /// Its foreground, `0x00BBGGRR`.
    pub foreground: u32,
    /// Its background, `0x00BBGGRR`.
    pub background: u32,
}

/// How many rows a terminal's screen fills at `width` cells a row, its
/// lines' lengths with their padding and without their line breaks in
/// `lines`, `ends_with_break` when its text ends with a line break: each
/// line as many rows as its length takes, at least one, and the empty line
/// after a last line break no row, while a blank last row, empty once its
/// padding is trimmed, is one. An executor counts the rows of a read of
/// colours so.
#[must_use]
pub fn screen_rows(lines: impl IntoIterator<Item = u32>, ends_with_break: bool, width: u32) -> u32 {
    if width == 0 {
        return 0;
    }
    let mut lines = lines.into_iter().peekable();
    let mut rows: u32 = 0;
    while let Some(length) = lines.next() {
        if length == 0 && ends_with_break && lines.peek().is_none() {
            break;
        }
        rows = rows.saturating_add(length.div_ceil(width).max(1));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each line fills as many rows as its length takes at the width, at
    /// least one; the empty line after a last line break is no row, a
    /// blank last row with no break after it is one.
    #[test]
    fn a_screen_fills_each_lines_rows_at_its_width() {
        assert_eq!(screen_rows([4, 8, 2], false, 4), 4);
        assert_eq!(screen_rows([8], false, 4), 2);
        assert_eq!(screen_rows([4, 0], true, 4), 1);
        assert_eq!(screen_rows([4, 4], false, 4), 2);
        assert_eq!(screen_rows([0], false, 4), 1);
        assert_eq!(screen_rows([4], false, 0), 0);
    }

    #[test]
    fn a_terminals_text_without_its_padding_is_padded_again_exactly() {
        // Lines of one padded length make one run; a line of other
        // characters is counted in characters; a tab before the padding
        // and a break at the end are kept.
        let padded = "ab   \r\ncd   \r\nпри  \r\nx\t   \r\n";
        let unpadded = TerminalText::unpadded(padded);
        assert_eq!(
            unpadded,
            TerminalText {
                text: "ab\r\ncd\r\nпри\r\nx\t\r\n".to_owned(),
                lengths: vec![(4, 5), (1, 0)],
            }
        );
        assert_eq!(unpadded.padded(), padded);
    }
}
