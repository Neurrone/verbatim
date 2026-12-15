//! A read split into its rows and lines, by the cells each character takes.

use std::ops::Range;
use std::sync::Arc;

use super::anchors::line_from;
use super::hashing::hash;
use super::text::{ReadText, Text};
use super::{Line, NewRow, Row, Screen};

/// Whether the line whose first row is new row `to`, with the caret at
/// `column` along it, was written where the line whose first row is old
/// row `first` was, with the caret at `from` along it, rather than being
/// that line rewritten: it only lost text, compared whole without spaces,
/// while the caret moved forward over text both lines show unchanged in
/// the same columns, as a clear writes its prompt where a homed caret was
/// ("The alignment").
pub(super) fn written_past(
    (old, first, from): (&[Row], usize, usize),
    (rows, to, column): (&[Row], usize, usize),
) -> bool {
    if column <= from {
        return false;
    }
    let old_text = line_text(line_from(old, first));
    let new_text = line_text(line_from(rows, to));
    let cells = |text: &str| {
        text.chars()
            .chain(std::iter::repeat(' '))
            .skip(from)
            .take(column.saturating_sub(from))
            .collect::<String>()
    };
    crate::lost_text(&old_text, &new_text) && cells(&old_text) == cells(&new_text)
}

/// The lines of `rows`, without their growth, which [`grew_from`] adds.
pub(super) fn lines(rows: &[Row]) -> Vec<Line> {
    let mut lines = Vec::with_capacity(
        rows.iter()
            .filter(|row| !row.wraps)
            .count()
            .saturating_add(1),
    );
    let mut first = 0;
    // The first row of the line the loop is in.
    let mut start = None;
    for (at, row) in rows.iter().enumerate() {
        let line_start = *start.get_or_insert(row);
        let end = at.saturating_add(1);
        if row.wraps && end < rows.len() {
            continue;
        }
        start = None;
        // A line's last row has no padding, so a one-row line's text is
        // its row's; a longer line's is its rows' joined, the stretch they
        // make up together while they are still in the string they were
        // split into, and its hash is the one each row has as its line's.
        let (text, line_hash) = if at > first {
            let line_rows = rows.iter().take(end).skip(first);
            let text = line_start
                .text
                .through(line_rows.clone().skip(1).map(|row| &row.text))
                .filter(|text| crate::trim_padding(text).len() == text.len())
                .unwrap_or_else(|| Text::from(line_text(line_rows)));
            (text, line_start.line_hash)
        } else {
            (row.text.clone(), row.hash)
        };
        lines.push(Line {
            rows: first..end,
            hash: line_hash,
            text,
            grew_from: None,
        });
        first = end;
    }
    lines
}

/// The text of a line's rows, joined, padding left out.
fn line_text<'a>(rows: impl Iterator<Item = &'a Row> + Clone) -> String {
    let mut joined = String::with_capacity(rows.clone().map(|row| row.text.len()).sum());
    for row in rows {
        joined.push_str(&row.text);
    }
    joined.truncate(crate::trim_padding(&joined).len());
    joined
}

/// Whether `line` only gained at its end since the last read: its first
/// row is an old row that started a line, or for a line continued from
/// above the read the row that started its part in the old read, kept or
/// grown where it was, and its text begins with that line's and is longer.
/// `kinds` count old rows as `memory`'s rows are.
pub(super) fn grew_from(
    line: &Line,
    kinds: &[NewRow],
    memory: &Screen,
    continued: bool,
) -> Option<usize> {
    let old = &memory.rows;
    let (NewRow::Kept { from, moved: false }
    | NewRow::Grown { from }
    | NewRow::Rewritten {
        from, moved: false, ..
    }) = *kinds.get(line.rows.start)?
    else {
        return None;
    };
    let starts = match from.checked_sub(1) {
        None => !memory.continued,
        Some(above) => !old.get(above)?.wraps,
    };
    if !(starts || continued && line.rows.start == 0) {
        return None;
    }
    let end = (from..old.len())
        .find(|&at| old.get(at).is_some_and(|row| !row.wraps))
        .unwrap_or(old.len().saturating_sub(1));
    let was = line_text(old.get(from..=end)?.iter());
    (!was.is_empty() && line.text.len() > was.len() && line.text.starts_with(&was))
        .then_some(was.len())
}

/// The screen's width and height ("Rows and the width"). Every line's
/// padded length is a whole number of rows, except Windows Terminal's last
/// row of the buffer, cut one cell short ("The terminals"), so the width
/// is the narrowest of the screen's lines but its last, in cells. When each
/// of those lines wraps, the narrowest is more than a row, so the caret's
/// row, which the read gives as one row, is taken instead when its length,
/// or one cell more if it is the row Windows Terminal cuts, fits every
/// line; when both fit, the one that gives the screen the height it had
/// at the last read.
pub(super) fn measure(screen: &str, caret_row: &str, last_height: Option<usize>) -> (usize, usize) {
    let screen = screen.strip_suffix("\r\n").unwrap_or(screen);
    let lines: Vec<usize> = screen.split("\r\n").map(crate::cell_width).collect();
    let (last, others) = lines
        .split_last()
        .map_or((0, &[][..]), |(last, others)| (*last, others));
    let height = |width: usize| -> usize {
        lines
            .iter()
            .map(|&cells| cells.div_ceil(width).max(1))
            .sum()
    };
    let fits = |width: usize| {
        width > 0
            && others
                .iter()
                .all(|cells| cells.checked_rem(width) == Some(0))
            && (last.checked_rem(width) == Some(0)
                || last.saturating_add(1).checked_rem(width) == Some(0))
    };
    let caret = crate::cell_width(caret_row.strip_suffix("\r\n").unwrap_or(caret_row));
    let fitting: Vec<usize> = [caret, caret.saturating_add(1)]
        .into_iter()
        .filter(|&width| caret > 0 && fits(width))
        .collect();
    let width = fitting
        .iter()
        .copied()
        .find(|&width| Some(height(width)) == last_height)
        .or_else(|| fitting.first().copied())
        .or_else(|| others.iter().copied().filter(|&cells| cells > 0).min())
        .unwrap_or(last);
    if width == 0 {
        return (0, lines.len());
    }
    (width, height(width))
}

/// The rows of a read's text: its lines split at line breaks, each into
/// rows of `width` cells as it was padded, padding left out ("Rows").
pub(super) fn split_rows(text: &ReadText, width: usize) -> Vec<Row> {
    // A text ending in a line break ends with an empty line of no padding,
    // which is not a row.
    let mut lines = text.lines().peekable();
    let mut first = true;
    let lines = std::iter::from_fn(move || {
        let line = lines.next()?;
        if !first && line == ("", 0) && lines.peek().is_none() {
            return None;
        }
        first = false;
        Some(line)
    });
    let rows = text
        .lengths
        .iter()
        .map(|&(count, length)| {
            let (count, length) = (
                usize::try_from(count).unwrap_or(usize::MAX),
                usize::try_from(length).unwrap_or(usize::MAX),
            );
            count.saturating_mul(length.div_ceil(width.max(1)).max(1))
        })
        .fold(0usize, usize::saturating_add);
    split_lines(lines, rows, width)
}

/// The rows of `lines`, each a line's text and how many spaces padded it,
/// with room for about `rows` of them: each line split into rows of
/// `width` cells, padding trimmed from each line's last row only ("Rows").
pub(super) fn split_lines<'a>(
    lines: impl Iterator<Item = (&'a str, usize)>,
    rows: usize,
    width: usize,
) -> Vec<Row> {
    let mut rows = Vec::with_capacity(rows);
    // The texts of the rows split since the last string was made, one
    // after another, and each such row as where its text is in them, its
    // hash, whether it wraps, and its line's hash; made into a string
    // shared by those rows once they hold about `SHARED` bytes or are
    // `SHARED_ROWS` rows, at the end of a line.
    let mut joined = String::with_capacity(SHARED);
    let mut pending: Vec<(Range<usize>, u64, bool, u64)> = Vec::with_capacity(SHARED_ROWS);
    let mut pieces = Vec::new();
    let mut flush = |joined: &mut String, pending: &mut Vec<(Range<usize>, u64, bool, u64)>| {
        let whole: Arc<str> = Arc::from(joined.as_str());
        rows.extend(
            pending
                .drain(..)
                .map(|(range, hash, wraps, line_hash)| Row {
                    text: Text::within(&whole, range),
                    hash,
                    wraps,
                    line_hash,
                    redrawn: false,
                }),
        );
        joined.clear();
    };
    for (line, spaces) in lines {
        // Padding is the spaces after the line's last character ("Rows"):
        // a wrapped row keeps the spaces where it wrapped, but not those
        // after the line's last character, so each row ends at the first of
        // them at the latest.
        let text = crate::trim_padding(line);
        row_pieces(line, text, spaces, width, &mut pieces);
        // At least one piece, as `row_pieces` makes.
        let last = pieces.len().saturating_sub(1);
        let line_hash = hash(text);
        for (at, &piece) in pieces.iter().enumerate() {
            // A line of one row is that row's text.
            let row_hash = if last == 0 { line_hash } else { hash(piece) };
            let start = joined.len();
            joined.push_str(piece);
            pending.push((start..joined.len(), row_hash, at < last, line_hash));
        }
        if joined.len() >= SHARED || pending.len() >= SHARED_ROWS {
            flush(&mut joined, &mut pending);
        }
    }
    if !pending.is_empty() {
        flush(&mut joined, &mut pending);
    }
    rows
}

/// About how many bytes of rows' text one string holds when a read is
/// split ([`split_rows`]): enough that a read of a full history is a few
/// dozen allocations, and few enough that none is so large that the heap
/// gives it pages of its own, which it then fills and frees at a cost of
/// about 120 microseconds for each megabyte (measured on 2026-10-25).
const SHARED: usize = 1 << 16;

/// About how many rows one string holds when a read is split
/// ([`split_rows`]): a read of short rows makes a string for each of these,
/// so that the rows waiting for their string stay a few tens of kilobytes,
/// which the heap does not hand back to the system between reads.
const SHARED_ROWS: usize = 1 << 10;

/// The lines of `text`, split at each line break (`\r\n`) as
/// `str::split("\r\n")` splits it, each break found by searching for its
/// line feed, which is faster than searching for the pair; past a line feed
/// alone, which a terminal's text rarely holds, the pair is searched for.
pub(super) fn crlf_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let whole = rest?;
        let crlf = whole
            .split_once('\n')
            .and_then(|(before, after)| Some((before.strip_suffix('\r')?, after)));
        let (line, after) = match crlf.or_else(|| whole.split_once("\r\n")) {
            Some((line, after)) => (line, Some(after)),
            None => (whole, None),
        };
        rest = after;
        Some(line)
    })
}

/// One line of a read, `line` followed by `spaces` spaces of padding,
/// split into rows of `width` cells, padding kept, as the text of each row
/// in `text`, the line without its padding, into `pieces`: at least one
/// row, empty for an empty line. The padding is counted, never copied: a
/// row in it holds nothing of `text`.
fn row_pieces<'a>(
    line: &str,
    text: &'a str,
    spaces: usize,
    width: usize,
    pieces: &mut Vec<&'a str>,
) {
    pieces.clear();
    // Each row is the next `length` bytes of the padded line: as many of
    // them as `text` still holds, which ends on a character boundary of
    // the line, so only a row reaching into the padding is cut short.
    let mut rest = text;
    let mut row = |length: usize| {
        let (piece, after) = rest.split_at(rest.floor_char_boundary(length));
        pieces.push(piece);
        rest = after;
    };
    let length = line.len().saturating_add(spaces);
    // No character takes more cells than its UTF-8 bytes (only ASCII takes
    // one byte, and none takes more than two cells), so a line of no more
    // bytes than the width is one row, as a padded line is.
    if length <= width || width == 0 {
        row(length);
    } else if line.is_ascii() {
        // Every printable ASCII character takes one cell, as does a space.
        let mut at: usize = 0;
        loop {
            let end = at.saturating_add(width).min(length);
            row(end.saturating_sub(at));
            at = end;
            if at >= length {
                break;
            }
        }
    } else if line.bytes().max().is_some_and(|byte| byte < 0xe0)
        && line.chars().count().saturating_add(spaces) <= width
    {
        // Every character below U+0800, which UTF-8 writes with no byte of
        // 0xE0 or more, takes at most one cell, so a line of no more such
        // characters than the width is one row: Latin, Greek, Cyrillic,
        // Hebrew and Arabic text.
        row(length);
    } else {
        let (mut start, mut cells): (usize, usize) = (0, 0);
        let padding = (line.len()..length).map(|at| (at, ' '));
        for (at, c) in line.char_indices().chain(padding) {
            let cell = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if width > 0 && cells.saturating_add(cell) > width && at > start {
                row(at.saturating_sub(start));
                (start, cells) = (at, 0);
            }
            cells = cells.saturating_add(cell);
        }
        row(length.saturating_sub(start));
    }
}

/// The caret's row in a read of `rows` rows, from how many rows the
/// caret's row and those below it hold.
pub(super) fn caret_row(rows: usize, to_end: u32) -> Option<usize> {
    let to_end = usize::try_from(to_end).ok()?;
    (to_end > 0 && to_end <= rows).then(|| rows.saturating_sub(to_end))
}
