//! Where the rows of the last read are in this one: the shift each row votes
//! for, and the rows kept by it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::anchors::{anchor_at, line_above, line_start};
use super::classify::classify;
use super::hashing::{hashes, same_hash, text_rows};
use super::{Anchor, LingerId, NewRow, OldRow, Read, Row, Screen, align};

/// An anchor found again by its line's hash, on the line with it whose
/// first row is nearest its old place, counted from the end of a read of
/// `total` rows, in `rows`, at `offset`, its character position within its
/// line, which a resize keeps ("Starting again").
pub(super) fn refind(anchor: Anchor, total: usize, offset: usize, rows: &[Row]) -> Option<Anchor> {
    let from_end = isize_of(total).saturating_sub(anchor.row);
    let (mut row, _) = rows
        .iter()
        .enumerate()
        .filter(|(at, row)| row.line_hash == anchor.line_hash && line_start(rows, *at) == *at)
        .min_by_key(|(at, _)| {
            isize_of(rows.len())
                .saturating_sub(isize_of(*at))
                .saturating_sub(from_end)
                .unsigned_abs()
        })?;
    let mut column = offset;
    while let Some(found) = rows.get(row)
        && found.wraps
        && row.saturating_add(1) < rows.len()
    {
        let length = found.text.chars().count();
        if column < length {
            break;
        }
        column = column.saturating_sub(length);
        row = row.saturating_add(1);
    }
    anchor_at(rows, row, column)
}

/// The character position of `anchor` within its line in `memory`: the
/// characters of its line's rows above its row and its column; its column
/// alone when its row is not kept.
pub(super) fn line_offset(memory: &Screen, anchor: &Anchor) -> usize {
    let Some(index) = usize::try_from(anchor.row)
        .ok()
        .and_then(|row| memory.index(row))
    else {
        return anchor.column;
    };
    line_above(&memory.rows, index)
        .map(|row| row.text.chars().count())
        .sum::<usize>()
        .saturating_add(anchor.column)
}

/// A kept pair: an old row's index and the new row's it became.
pub(super) type Pair = (usize, usize);

/// What aligning a read with one screen's memory gave. Old rows are counted
/// as the memory's rows are, from its first kept row.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent findings of one alignment"
)]
pub(super) struct Aligned {
    pub(super) new: Vec<NewRow>,
    pub(super) old: Vec<OldRow>,
    /// Where a memory row that did not move is in the read: its index there
    /// less its index in the memory.
    pub(super) fixed: isize,
    /// Where a memory row's place is in the read, as the read's start was
    /// placed: what an anchor above the last read keeps ("The review
    /// anchor").
    pub(super) place: isize,
    pub(super) rotation: usize,
    /// Whether a row with text the last read had at or above the caret was
    /// kept.
    pub(super) kept_caret: bool,
    /// Whether a row with text of the memory was kept.
    pub(super) kept_text: bool,
    /// Whether a row of the memory was paired as rewritten.
    pub(super) paired: bool,
    /// Whether the last read's rows at or above the caret with text fit the
    /// read equally well at more than one place ("A lost read").
    pub(super) ambiguous: bool,
    /// Whether the read started at the document's start, so a row the
    /// rotation carried above it left the buffer.
    pub(super) left: bool,
    /// Whether the read's start was refused: the document shrank beneath the
    /// rows above the read, so an anchor there is found by its text ("The
    /// review cursor").
    pub(super) refused: bool,
    /// Each row of the read that is a lingering row come back, by its
    /// index, with the number of the lingering row it is: the nearest with
    /// its text, chosen once ("Lingering").
    pub(super) returned: Vec<(usize, LingerId)>,
}

impl Aligned {
    /// Whether the read keeps no row with text that the last read had at or
    /// above the caret ("The read"), which holds too when the last read had
    /// none.
    pub(super) fn lost(&self) -> bool {
        !self.kept_caret
    }

    /// What became of each row of the last read, counted from its first:
    /// those `current` trimmed, held as hashes, moved by the rotation like
    /// any history row.
    pub(super) fn fates(&self, current: &Screen) -> Vec<OldRow> {
        let skip = current.skipped;
        let mut fates: Vec<OldRow> = (0..skip)
            .map(|row| {
                let to = isize_of(row)
                    .saturating_sub(isize_of(skip))
                    .saturating_add(self.place);
                match placed(to) {
                    Placed::Row(to) if to < self.new.len() => OldRow::Kept(to),
                    Placed::Row(_) => OldRow::Gone { lingering: false },
                    Placed::Above if self.left => OldRow::Left,
                    Placed::Above => OldRow::Above,
                }
            })
            .collect();
        fates.extend(self.old.iter().copied());
        fates
    }
}

/// How to finish an alignment of a read with a memory, once its kept rows
/// are found ([`classify`]).
#[derive(Clone, Copy)]
pub(super) struct How {
    /// Where a memory row that did not move is in the read.
    pub(super) fixed: isize,
    /// Where a memory row's place is in the read.
    pub(super) place: isize,
    pub(super) rotation: usize,
    /// The memory's rows from which on rows are not history.
    pub(super) history: usize,
    /// Whether the old rows' places in the read are free: found by their
    /// text, not by position ("Positions").
    pub(super) free: bool,
    /// When only the visible screen is aligned, its first row in the read:
    /// the rows above it are history, not new ("A lost read").
    pub(super) screen: Option<usize>,
}

/// Whether positions are trusted ("Positions"): the read's rows above the
/// last read's screen read exactly as the last read's history block did in
/// the same places, and at least one of them has text. When no row can be
/// compared, because the read has none above the last read's screen or the
/// last read had none there (a first read takes only the screen), they are
/// trusted.
pub(super) fn positions(memory: &Screen, rows: &[Row], read: &Read) -> bool {
    let screen = isize_of(memory.next.saturating_sub(memory.skipped));
    let block = read.above.min(rows.len());
    let mut compared = false;
    let mut text = false;
    for (to, row) in rows.iter().take(block).enumerate() {
        let from = screen
            .saturating_sub(isize_of(block))
            .saturating_add(isize_of(to));
        let Some(old) = usize::try_from(from)
            .ok()
            .and_then(|from| memory.rows.get(from))
        else {
            continue;
        };
        if old.hash != row.hash {
            return false;
        }
        compared = true;
        text |= !row.is_blank();
    }
    !compared || text
}

/// Whether the last read's rows with text at or above its caret fit `rows`
/// equally well at more than one place: the shift that puts most of them
/// on rows with their text is not the only one ("A lost read").
fn ambiguous(memory: &Screen, rows: &[Row], within: Range<usize>) -> bool {
    let old = &memory.rows;
    let caret = memory
        .caret
        .and_then(|caret| caret.row.checked_sub(memory.skipped))
        .unwrap_or(old.len());
    let votes = shift_votes(old, 0..old.len().min(caret.saturating_add(1)), rows, within);
    let best = votes.counts.iter().copied().max().unwrap_or(0);
    best > 0 && votes.counts.iter().filter(|&&count| count == best).count() > 1
}

/// How many votes each shift (a read's row's index less an old row's) got
/// ([`shift_votes`]): `counts[k]` is shift `low + k`'s.
struct Votes {
    low: isize,
    counts: Vec<u32>,
}

/// For each shift, how many pairs of an old row `old_range` holds and a
/// row of `rows` within `within`, both with text and with the same text, it
/// puts one on the other. The old rows, at most a few screens, are looked
/// up by hash, so the read's rows are passed over once, and every shift
/// the two ranges allow has its count.
fn shift_votes(old: &[Row], old_range: Range<usize>, rows: &[Row], within: Range<usize>) -> Votes {
    let low = isize_of(within.start)
        .saturating_sub(isize_of(old_range.end))
        .saturating_add(1);
    let span = within
        .len()
        .saturating_add(old_range.len())
        .saturating_sub(1);
    let mut votes = Votes {
        low,
        counts: Vec::new(),
    };
    let mut at: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for from in old_range {
        if let Some(row) = old.get(from)
            && !row.is_blank()
        {
            at.entry(row.hash).or_default().push(from);
        }
    }
    if at.is_empty() {
        return votes;
    }
    votes.counts = vec![0; span];
    for to in within {
        if let Some(row) = rows.get(to)
            && let Some(froms) = at.get(&row.hash)
            && !row.is_blank()
        {
            for &from in froms {
                let slot = usize::try_from(
                    isize_of(to)
                        .saturating_sub(isize_of(from))
                        .saturating_sub(low),
                )
                .unwrap_or(0);
                if let Some(count) = votes.counts.get_mut(slot) {
                    *count = count.saturating_add(1);
                }
            }
        }
    }
    votes
}

/// Aligns `rows`, a read from the kept start, with `memory` ("The
/// alignment"): the longest common subsequence of rows with text, in the
/// fewest blocks, moving the fewest rows from their places. With positions
/// `trusted`, the last read's rows are where they were: its history block
/// is kept in place and every row below the end of the last read is new;
/// otherwise the rows are found by their text wherever they went.
pub(super) fn align_read(
    memory: &Screen,
    rows: &[Row],
    read: &Read,
    caret: Option<usize>,
    trusted: bool,
) -> Aligned {
    let old = &memory.rows;
    let next = isize_of(memory.next.saturating_sub(memory.skipped));
    let base = isize_of(read.above).saturating_sub(next);
    // Where a row of the history block was, as the shift to its place: by
    // the read's start, or, with the start refused, by the document's
    // start when both reads began there; otherwise it is not known.
    let place = if read.start.kept() {
        base
    } else if read.at_document_start && memory.at_document_start {
        isize_of(memory.skipped)
    } else {
        isize::MAX
    };
    let history = memory.screen_start();
    let old_text: Vec<usize> = text_rows(old);
    let old_hashes: BTreeSet<u64> = hashes(old, &old_text).collect();
    // A row whose text is once among the old rows and once in the read is
    // kept where that text went, so it does not grow elsewhere and no other
    // row grows into it.
    let count = |hash: u64, rows: &[Row]| rows.iter().filter(|row| row.hash == hash).count();
    let went: BTreeSet<u64> = hashes(old, &old_text)
        .filter(|&hash| count(hash, old) == 1 && count(hash, rows) == 1)
        .collect();
    let grows = |from: usize, to: usize| {
        let (Some(old_row), Some(new_row)) = (old.get(from), rows.get(to)) else {
            return false;
        };
        trusted
            && from >= history
            && !old_row.is_blank()
            && !went.contains(&old_row.hash)
            && !went.contains(&new_row.hash)
            && new_row.text.len() > old_row.text.len()
            && new_row.text.starts_with(&*old_row.text)
    };
    let window: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|&(to, row)| {
            !row.is_blank()
                && (old_hashes.contains(&row.hash)
                    || usize::try_from(isize_of(to).saturating_sub(base))
                        .is_ok_and(|from| grows(from, to)))
        })
        .map(|(to, _)| to)
        .collect();
    // Found by text, the shift most of the last read's screen rows with
    // text took, when it put them lower than their places: a program that
    // erased the history and printed it again longer moved the history
    // with them. Voted on only when a row of the history block has its
    // text lower than its place, so a read whose history went up with the
    // buffer, as in a stream, takes no vote.
    let lower = std::cell::OnceCell::new();
    let matches = |from: usize, to: usize| {
        let shift = isize_of(to).saturating_sub(isize_of(from));
        let same_text = same_hash(old, from, rows, to);
        if trusted && from < history {
            shift == base && same_text
        } else if from < history && shift > place {
            // Found by text, a row of the history block is at its place or
            // higher, or lower by the one shift the screen's rows took when
            // they went lower: the same output printed twice in a full
            // terminal puts the history's text lower while the screen's
            // rows go up, and a program printing the history again longer
            // moves both down ("The alignment").
            same_text
                && *lower.get_or_init(|| screen_shift(memory, rows).filter(|&shift| shift > place))
                    == Some(shift)
        } else {
            same_text || (shift == base && grows(from, to))
        }
    };
    let pairs = align::keep(
        &old_text,
        &window,
        |i, j| {
            old_text
                .get(i)
                .zip(window.get(j))
                .is_some_and(|(&from, &to)| matches(from, to))
        },
        base,
    );
    // Found by their text, the rows did not move where most of them went.
    let fixed = if trusted {
        base
    } else {
        commonest_shift(&pairs, base)
    };
    let how = How {
        fixed,
        place: base,
        rotation: usize::try_from(base.saturating_sub(fixed)).unwrap_or(0),
        history,
        free: !trusted,
        screen: None,
    };
    let mut aligned = classify(memory, rows, read, caret, &pairs, how);
    aligned.ambiguous = !trusted && ambiguous(memory, rows, 0..rows.len());
    aligned
}

/// The shift most of the last read's screen rows with text take onto rows
/// of `rows` with their text, the smallest on a tie; `None` when no screen
/// row's text is in the read ("The alignment").
fn screen_shift(memory: &Screen, rows: &[Row]) -> Option<isize> {
    #[cfg(test)]
    VOTES.with(|votes| votes.set(votes.get() + 1));
    let old = &memory.rows;
    let votes = shift_votes(old, memory.screen_start()..old.len(), rows, 0..rows.len());
    let best = votes
        .counts
        .iter()
        .copied()
        .max()
        .filter(|&best| best > 0)?;
    let at = votes.counts.iter().position(|&count| count == best)?;
    Some(votes.low.saturating_add(isize_of(at)))
}

/// The shift most of `pairs` share, the topmost on a tie: where a row that
/// did not move went. `base` when nothing was kept.
pub(super) fn commonest_shift(pairs: &[(usize, usize)], base: isize) -> isize {
    let mut shifts: BTreeMap<isize, (usize, usize)> = BTreeMap::new();
    for (at, &(from, to)) in pairs.iter().enumerate() {
        let entry = shifts
            .entry(isize_of(to).saturating_sub(isize_of(from)))
            .or_insert((0, at));
        entry.0 = entry.0.saturating_add(1);
    }
    shifts
        .into_iter()
        .max_by_key(|&(_, (count, first))| (count, std::cmp::Reverse(first)))
        .map_or(base, |(shift, _)| shift)
}

/// The anchors of `memory` in `next`, the memory after a lost read whose
/// start was accepted, aligned as `aligned`: one on a row the alignment kept
/// or paired follows that row, and any other keeps its place, a memory row's
/// place being `aligned.place` rows further in the read (Claude,
/// 2026-11-27; "A lost read"): on the read's row there, or above the read with its line's hash, found
/// by its text when a command looks for it ("Features and settings"). A
/// read from the document's start holds every place there is: above it, a
/// command mark left the buffer, and a place goes to its first row.
pub(super) fn keep_places(next: &mut Screen, memory: &Screen, aligned: &Aligned) {
    let shift = aligned.place.saturating_sub(isize_of(memory.skipped));
    let fates = aligned.fates(memory);
    let (rows, at_start) = (&next.rows, next.at_document_start);
    let kept = |anchor: Anchor, mark: bool| {
        if let Some(OldRow::Kept(to) | OldRow::Rewritten(to)) = usize::try_from(anchor.row)
            .ok()
            .and_then(|row| fates.get(row))
        {
            return anchor_at(rows, *to, anchor.column);
        }
        let row = anchor.row.saturating_add(shift);
        match placed(row) {
            // A command mark keeps its own line, by which it is found
            // ("Moving by command"): the line at its place now may be
            // another, once a full history moved under it.
            Placed::Row(_) if mark => Some(Anchor { row, ..anchor }),
            Placed::Row(row) => anchor_at(rows, row, anchor.column),
            Placed::Above if at_start && mark => None,
            Placed::Above if at_start => anchor_at(rows, 0, anchor.column),
            Placed::Above => Some(Anchor { row, ..anchor }),
        }
    };
    let places = memory
        .places
        .iter()
        .filter_map(|&(number, anchor)| Some((number, kept(anchor, false)?)))
        .collect();
    let marks = memory
        .marks
        .iter()
        .filter_map(|&mark| kept(mark, true))
        .collect();
    let newest_mark = memory.newest_mark.and_then(|mark| kept(mark, true));
    next.places = places;
    next.marks = marks;
    next.newest_mark = newest_mark;
}

/// A lost read's alignment `aligned` with every row it did not keep new,
/// the rows above its screen included: more went by than the read shows
/// ("A lost read").
pub(super) fn all_new(mut aligned: Aligned) -> Aligned {
    for kind in &mut aligned.new {
        if *kind == NewRow::Shown {
            *kind = NewRow::New;
        }
    }
    aligned
}

/// Aligns the visible screen of `rows`, a lost read whose last read's rows
/// fit at more than one place, with `memory` ("A lost read"): the longest
/// common subsequence of rows with text, the rows above the visible screen
/// history, and what went by uncounted.
pub(super) fn align_screen(
    memory: &Screen,
    (rows, height): (&[Row], usize),
    read: &Read,
    caret: Option<usize>,
) -> Aligned {
    let old = &memory.rows;
    let history = memory.screen_start();
    let screen = rows.len().saturating_sub(height);
    let old_text: Vec<usize> = text_rows(old);
    let old_set: BTreeSet<u64> = hashes(old, &old_text).collect();
    let window: Vec<usize> = rows
        .iter()
        .enumerate()
        .skip(screen)
        .filter(|(_, row)| !row.is_blank() && old_set.contains(&row.hash))
        .map(|(to, _)| to)
        .collect();
    // The hashes side by side, as the subsequence compares every old row
    // with text with every row of the window.
    let old_hashes: Vec<u64> = hashes(old, &old_text).collect();
    let new_hashes: Vec<u64> = hashes(rows, &window).collect();
    let pairs = align::keep(
        &old_text,
        &window,
        |i, j| {
            new_hashes
                .get(j)
                .is_some_and(|new| old_hashes.get(i) == Some(new))
        },
        0,
    );
    let fixed = commonest_shift(&pairs, 0);
    // A place keeps its distance from the document's end, the last read
    // having read to it too.
    let place = isize_of(rows.len()).saturating_sub(isize_of(memory.rows.len()));
    let how = How {
        fixed,
        place,
        rotation: 0,
        history,
        free: true,
        screen: Some(screen),
    };
    classify(memory, rows, read, caret, &pairs, how)
}

/// Where a row counted from a read's first row lies.
#[derive(Clone, Copy)]
pub(super) enum Placed {
    /// Above the read.
    Above,
    /// At this row of it.
    Row(usize),
}

/// Where `row`, counted from a read's first row, lies: a row at or below
/// the first is its own distance from it.
pub(super) const fn placed(row: isize) -> Placed {
    if row < 0 {
        Placed::Above
    } else {
        Placed::Row(row.unsigned_abs())
    }
}

pub(super) fn isize_of(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

#[cfg(test)]
thread_local! {
    /// How many votes [`screen_shift`] took on this thread, for the tests.
    pub(super) static VOTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
