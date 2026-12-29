//! A place in the text followed from read to read: the review position and the
//! command marks.

use super::matching::{Aligned, Placed, isize_of, line_offset, placed, refind};
use super::{Anchor, NewRow, OldRow, Read, Row, Screen};

/// An anchor on row `row` of `rows`, at `column` clamped to its text;
/// `None` when there is no such row.
pub(super) fn anchor_at(rows: &[Row], row: usize, column: usize) -> Option<Anchor> {
    let found = rows.get(row)?;
    Some(Anchor {
        row: isize_of(row),
        column: column.min(found.text.chars().count()),
        line_hash: found.line_hash,
    })
}

/// A place after a read ("The review anchor and
/// following"): a kept row carries it to the row's new place, a rewritten
/// row keeps it with its column clamped to the row's text, and so does a
/// blank row written over in place, which the alignment, pairing no blank
/// row, finds gone; a gone row moves it to the nearest surviving row above,
/// or to the caret when nothing above survived; above the read, it moves
/// with the history, and a row there survives only while the buffer holds
/// it: not above a last read, `memory`'s, that started at the document's
/// start, nor above as many rows as the buffer holds above the read, when
/// `next`, the memory after the read, knows how many.
pub(super) fn map_anchor(
    anchor: Anchor,
    memory: &Screen,
    aligned: &Aligned,
    fates: &[OldRow],
    next: &Screen,
    read: &Read,
) -> Option<Anchor> {
    let rows = &next.rows;
    let shift = aligned.fixed.saturating_sub(isize_of(memory.skipped));
    // Above the last read an anchor keeps its place ("The review anchor").
    let place = aligned.place.saturating_sub(isize_of(memory.skipped));
    // Above a refused start the rows are gone, the document having shrunk
    // beneath them: an anchor there is found again by its line's text
    // nearest its old place, or else goes to the caret ("The review
    // cursor").
    let above = |row: isize| row < isize_of(memory.skipped) || row.saturating_add(shift) < 0;
    if aligned.refused && above(anchor.row) {
        return refind(anchor, memory.total(), line_offset(memory, &anchor), rows).or_else(|| {
            next.caret
                .and_then(|caret| anchor_at(rows, caret.row, caret.column))
        });
    }
    // Where row `row` of the last read is now, when it survived.
    let surviving = |row: isize| -> Option<isize> {
        if aligned.refused && above(row) {
            return None;
        }
        let to = match placed(row) {
            Placed::Above if memory.at_document_start => return None,
            Placed::Above => row.saturating_add(place),
            Placed::Row(from) => match fates.get(from)? {
                OldRow::Kept(to) | OldRow::Rewritten(to) => return Some(isize_of(*to)),
                OldRow::Above => row.saturating_add(place),
                OldRow::Gone { .. } => {
                    let to = row.saturating_add(shift);
                    let written = memory.row(from).is_some_and(Row::is_blank)
                        && usize::try_from(to)
                            .is_ok_and(|to| aligned.new.get(to) == Some(&NewRow::New));
                    return written.then_some(to);
                }
                OldRow::Left => return None,
            },
        };
        // A read from the document's start holds every place there is: a
        // place above it left the buffer, and the nearest is its first row.
        Some(if read.at_document_start {
            to.max(0)
        } else {
            to
        })
    };
    let mut row = anchor.row;
    let found = loop {
        if let Some(to) = surviving(row) {
            break Some(to);
        }
        // Rows further above the read than one that left are gone too.
        if row < 0 {
            break None;
        }
        row = row.saturating_sub(1);
    };
    match found {
        Some(to) => match placed(to) {
            Placed::Row(row) if row < rows.len() => anchor_at(rows, row, anchor.column),
            Placed::Row(_) | Placed::Above => Some(Anchor { row: to, ..anchor }),
        },
        None => next
            .caret
            .and_then(|caret| anchor_at(rows, caret.row, caret.column)),
    }
}

/// A command mark after a read ("Features and settings"): within the read
/// it moves with its row, onto its line's first row when the row still
/// holds its line, and is dropped when its row is gone or rewritten; above
/// the read it keeps its place, `place` rows from where it was, unless the
/// read starts at the document's start and the place lies above it. A mark
/// kept by its place, after a new screen or the memory starting again, may
/// lie on a row of another line, and is found by its line's text when a
/// command looks for it.
pub(super) fn map_mark(
    mark: Anchor,
    fates: &[OldRow],
    place: isize,
    (rows, at_document_start): (&[Row], bool),
) -> Option<Anchor> {
    let kept = |row: isize| (!at_document_start || row >= 0).then_some(Anchor { row, ..mark });
    let to = match placed(mark.row) {
        Placed::Above => return kept(mark.row.saturating_add(place)),
        Placed::Row(from) => match fates.get(from)? {
            OldRow::Kept(to) => *to,
            OldRow::Above => return kept(mark.row.saturating_add(place)),
            OldRow::Rewritten(_) | OldRow::Gone { .. } | OldRow::Left => return None,
        },
    };
    let first = line_start(rows, to);
    Some(if rows.get(first)?.line_hash == mark.line_hash {
        Anchor {
            row: isize_of(first),
            column: 0,
            line_hash: mark.line_hash,
        }
    } else {
        Anchor {
            row: isize_of(to),
            ..mark
        }
    })
}

/// The first row of the line holding row `row`.
pub(super) fn line_start(rows: &[Row], row: usize) -> usize {
    let mut first = row;
    while let Some(above) = first.checked_sub(1)
        && rows.get(above).is_some_and(|row| row.wraps)
    {
        first = above;
    }
    first
}

/// The rows of row `row`'s line above it, nearest first, for a row of
/// `rows`.
pub(super) fn line_above(rows: &[Row], row: usize) -> impl Iterator<Item = &Row> {
    rows.iter().take(row).rev().take_while(|row| row.wraps)
}

/// The rows of the line whose first row is row `first` of `rows`: those
/// up to the first that does not wrap, or to the last.
pub(super) fn line_from(rows: &[Row], first: usize) -> impl Iterator<Item = &Row> + Clone {
    let mut wrapped = true;
    rows.iter().skip(first).take_while(move |row| {
        let in_line = wrapped;
        wrapped = row.wraps;
        in_line
    })
}

/// The column along its line of `column` in row `row` of `rows`, in
/// characters from the line's first row, as the reading rules count a
/// caret.
pub(super) fn line_column(rows: &[Row], row: usize, column: usize) -> usize {
    line_above(rows, row)
        .map(|row| row.text.chars().count())
        .sum::<usize>()
        .saturating_add(column)
}
