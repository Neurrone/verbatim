//! The document's lines, and a line looked up by its row, its text or its place.

use std::collections::BTreeMap;
use std::ops::Range;

use super::judge::Check;
use super::{Limit, Observation, Seen};
use crate::RowId;

/// The line starting at `row`: its rows' text, joined while each wraps
/// onto the next, padding included.
pub(super) fn line_at(rows: &[Seen], row: usize) -> String {
    let mut text = String::new();
    for seen in &rows[row..] {
        text.push_str(&seen.text);
        if !seen.wraps {
            break;
        }
    }
    text
}

/// A line with text of the main screen at a read.
#[derive(Clone, Debug)]
pub(super) struct Line {
    /// Its first row's identity.
    pub(super) first: RowId,
    /// Its rows' coordinates.
    pub(super) rows: Range<usize>,
    /// Its place: its first row's row on the screen.
    pub(super) place: isize,
    /// Its text, padding left out.
    pub(super) text: String,
    /// Its text without the rows of only spaces at its start, by which it
    /// is new or not.
    pub(super) key: String,
    /// Whether its start left the buffer.
    pub(super) cut: bool,
}

/// The lines with text of a read's main screen, top to bottom.
#[derive(Clone, Debug, Default)]
pub(super) struct Lines {
    pub(super) list: Vec<Line>,
    /// The lines with each text.
    pub(super) texts: BTreeMap<String, Vec<usize>>,
}

impl Lines {
    /// The lines of a read's main screen.
    pub(super) fn of(read: &Observation) -> Self {
        Self::from_rows(&read.main, 0, read.screen_top, read.continued)
    }

    /// The lines a read on the alternate screen showed, its screen's top at
    /// its first row.
    pub(super) fn alternate(read: &Observation) -> Self {
        Self::from_rows(&read.rows, read.start, 0, false)
    }

    /// The lines of `main`, rows from coordinate `from`, the screen's top at
    /// coordinate `top`; `continued` when the first row continues a line
    /// whose start left the buffer.
    fn from_rows(main: &[Seen], from: usize, top: usize, continued: bool) -> Self {
        let top = isize::try_from(top).unwrap_or(isize::MAX);
        let from = isize::try_from(from).unwrap_or(isize::MAX);
        let mut lines = Vec::new();
        let mut first = 0;
        for (at, seen) in main.iter().enumerate() {
            if seen.wraps && at + 1 < main.len() {
                continue;
            }
            let text: String = main[first..=at]
                .iter()
                .map(|seen| seen.text.as_str())
                .collect();
            let text = text.trim_end();
            if !text.is_empty() {
                // Rows of only spaces at the line's start show nothing.
                let blank = main[first..=at]
                    .iter()
                    .take_while(|seen| seen.text.trim_end().is_empty())
                    .map(|seen| seen.text.len())
                    .sum::<usize>();
                lines.push(Line {
                    key: text[blank..].to_owned(),
                    first: main[first].id,
                    rows: first..at + 1,
                    place: isize::try_from(first).unwrap_or(isize::MAX) + from - top,
                    text: text.to_owned(),
                    cut: first == 0 && continued,
                });
            }
            first = at + 1;
        }
        let mut texts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (number, line) in lines.iter().enumerate() {
            texts.entry(line.text.clone()).or_default().push(number);
        }
        Self { list: lines, texts }
    }

    /// The line holding the row at `coordinate`.
    fn holding(&self, coordinate: usize) -> Option<usize> {
        let after = self
            .list
            .partition_point(|line| line.rows.start <= coordinate);
        after
            .checked_sub(1)
            .filter(|&number| self.list[number].rows.contains(&coordinate))
    }

    /// The line whose rows cover `place`.
    pub(super) fn covering(&self, place: isize) -> Option<usize> {
        let number = self
            .list
            .partition_point(|line| line.place <= place)
            .checked_sub(1)?;
        let line = &self.list[number];
        let end = line.place + isize::try_from(line.rows.len()).unwrap_or(isize::MAX);
        (place < end).then_some(number)
    }

    /// How many lines have `text`.
    pub(super) fn count(&self, text: &str) -> usize {
        self.texts.get(text).map_or(0, Vec::len)
    }

    /// The lines with `text`.
    pub(super) fn with(&self, text: &str) -> &[usize] {
        self.texts.get(text).map_or(&[], Vec::as_slice)
    }
}

/// The last read before read `index` on the main screen that a reader
/// took: a read under [`Limit::BlankScreen`] leaves the one before it.
pub(super) fn last_main(reads: &[Observation], index: usize) -> Option<&Observation> {
    reads[..index]
        .iter()
        .rev()
        .find(|read| !read.alternate && !read.heard.limits.contains(&Limit::BlankScreen))
}

/// Whether the main buffer erased rows from its front with the history
/// since the last read before read `index` that a reader took.
pub(super) fn erased_since_last(reads: &[Observation], index: usize) -> bool {
    let after = reads[..index]
        .iter()
        .rposition(|read| !read.alternate && !read.heard.limits.contains(&Limit::BlankScreen))
        .map_or(0, |last| last + 1);
    reads[after..=index].iter().any(|read| read.erased > 0)
}

/// Whether at least a screen's rows left the buffer since the last read,
/// more than a read from a screen above the last read's screen covers.
pub(super) fn moved_beyond(reads: &[Observation], index: usize) -> bool {
    let read = &reads[index];
    let height = read.main.len().saturating_sub(read.screen_top).max(1);
    read.rotated.len() + read.erased >= height
}

/// How many lines with text of `rows`, an alternate screen's rows, have
/// each text.
pub(super) fn alternate_lines(rows: &[Seen]) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut text = String::new();
    for (at, seen) in rows.iter().enumerate() {
        text.push_str(&seen.text);
        if seen.wraps && at + 1 < rows.len() {
            continue;
        }
        let line = std::mem::take(&mut text);
        let line = line.trim_end();
        if !line.is_empty() {
            *counts.entry(line.to_owned()).or_default() += 1;
        }
    }
    counts
}

/// The texts by which the lines with text of `rows`, an alternate
/// screen's rows, are new or not: each line's text without the rows of only
/// spaces at its start, as a main screen's line's.
pub(super) fn alternate_keys(rows: &[Seen]) -> Vec<String> {
    let mut keys = Vec::new();
    let mut first = 0;
    for (at, seen) in rows.iter().enumerate() {
        if seen.wraps && at + 1 < rows.len() {
            continue;
        }
        let text: String = rows[first..=at]
            .iter()
            .map(|seen| seen.text.as_str())
            .collect();
        let text = text.trim_end();
        if !text.is_empty() {
            let blank = rows[first..=at]
                .iter()
                .take_while(|seen| seen.text.trim_end().is_empty())
                .map(|seen| seen.text.len())
                .sum::<usize>();
            keys.push(text[blank..].to_owned());
        }
        first = at + 1;
    }
    keys
}

/// Whether `row` of `rows` starts a line.
pub(super) fn starts_line(rows: &[Seen], row: usize) -> bool {
    row < rows.len() && (row == 0 || !rows[row - 1].wraps)
}

/// The number of the line of read `index`, on the main screen, holding the
/// read's row `row`, a row that starts a line of the read.
pub(super) fn line_number(check: &Check, index: usize, row: usize) -> Option<usize> {
    check.lines[index]
        .as_ref()?
        .holding(check.reads[index].start + row)
}

/// The smallest rotation consistent with the history `last`, a read on the
/// main screen, showed and `read`, a later one (see the module's
/// documentation): the fewest rows taken from the buffer's front such that
/// every row `last` showed above its screen that is still in the buffer is
/// where `read` shows it now with its text. Rows of the history keep their
/// text, so this is the longest end of `last`'s history that begins
/// `read`'s main buffer, found by matching the one against the other once
/// (Knuth, Morris and Pratt); taking the whole history out always fits.
pub(super) fn smallest_rotation(last: &Observation, read: &Observation) -> usize {
    let history = last.screen_top.min(last.main.len());
    let mut ids: BTreeMap<&str, usize> = BTreeMap::new();
    let mut id = |text| {
        let next = ids.len();
        *ids.entry(text).or_insert(next)
    };
    let pattern: Vec<usize> = (0..history.min(read.main.len()))
        .map(|row| id(row_text(&read.main, row)))
        .collect();
    let text: Vec<usize> = (0..history)
        .map(|row| id(row_text(&last.main, row)))
        .collect();
    if pattern.is_empty() {
        return history;
    }
    // The longest proper start of each start of the pattern that ends it.
    let mut fail = vec![0; pattern.len()];
    let mut length = 0;
    for at in 1..pattern.len() {
        while length > 0 && pattern[at] != pattern[length] {
            length = fail[length - 1];
        }
        if pattern[at] == pattern[length] {
            length += 1;
        }
        fail[at] = length;
    }
    let mut matched = 0;
    for &row in &text {
        if matched == pattern.len() {
            matched = fail[matched - 1];
        }
        while matched > 0 && row != pattern[matched] {
            matched = fail[matched - 1];
        }
        if row == pattern[matched] {
            matched += 1;
        }
    }
    history - matched
}

/// The text of row `row` of `rows`: padding, the spaces after its line's
/// last character, left out, so a row that wraps onto a row with text
/// keeps the spaces at its end (`books/dev/src/explanation/design/terminal-model.md`, "Rows");
/// empty for a row that shows nothing.
pub(super) fn row_text(rows: &[Seen], row: usize) -> &str {
    let seen = &rows[row];
    let trimmed = seen.text.trim_end();
    // Whether a row the line wraps onto shows text.
    let mut more = false;
    let mut next = row;
    while rows[next].wraps && next + 1 < rows.len() {
        next += 1;
        if !rows[next].text.trim_end().is_empty() {
            more = true;
            break;
        }
    }
    if more && !trimmed.is_empty() {
        &seen.text
    } else {
        trimmed
    }
}

/// The rows of `rows` with each text that is on exactly one of them.
pub(super) fn unique_rows(rows: &[Seen]) -> BTreeMap<&str, usize> {
    let mut found: BTreeMap<&str, Option<usize>> = BTreeMap::new();
    for row in 0..rows.len() {
        let text = row_text(rows, row);
        if text.is_empty() {
            continue;
        }
        found
            .entry(text)
            .and_modify(|at| *at = None)
            .or_insert(Some(row));
    }
    found
        .into_iter()
        .filter_map(|(text, row)| row.map(|row| (text, row)))
        .collect()
}

/// Whether row `row` of `read` is on its screen rather than in the
/// history above it.
pub(super) fn on_screen(read: &Observation, row: usize) -> bool {
    read.alternate || read.start + row >= read.screen_top
}
