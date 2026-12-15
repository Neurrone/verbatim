//! What each row and line of a read is: kept, moved, rewritten or new.

use std::collections::{BTreeMap, BTreeSet};

use super::align::{self, Candidate, Likeness};
use super::anchors::{line_column, line_start, map_anchor, map_mark};
use super::hashing::{GONE, has_text, shows_text};
use super::matching::{Aligned, How, Pair, commonest_shift, isize_of};
use super::splitting::written_past;
use super::{LingerId, Lingering, NewRow, OldRow, Read, ReadCaret, Row, Screen, next_of};

/// Finishes the alignment of `rows` with `memory` from its kept pairs
/// `kept` ("The alignment"): a row left gone is kept at the nearest new
/// row with its text; a row whose text grew where it was is kept; a blank
/// row is kept where a kept row beside it puts it; the rows left between
/// two kept rows, or a kept row and the read's edge, are paired as
/// rewritten when they share half the longer row's characters in order,
/// and a read with no kept row pairs nothing; a gone
/// row that a program had rewritten, or that was at or below the caret,
/// lingers; and a new row with a lingering row's text is that row back.
#[expect(
    clippy::too_many_lines,
    reason = "the alignment's steps in the design's order, each short"
)]
pub(super) fn classify(
    memory: &Screen,
    rows: &[Row],
    read: &Read,
    caret: Option<usize>,
    kept: &[(usize, usize)],
    how: How,
) -> Aligned {
    let How {
        fixed,
        place: place_shift,
        rotation,
        history,
        free,
        screen,
    } = how;
    let old = &memory.rows;
    let (count, total) = (old.len(), rows.len());
    let refused = !read.start.kept();
    let place = |from: usize| isize_of(from).saturating_add(fixed);
    // A row of the read, and of the last read, made from its rows: the kept
    // pairs, in order in both reads as the subsequence makes them, are
    // taken in one pass over each, and every later step writes a row it
    // found free.
    let mut by_new = kept.iter().peekable();
    let mut new: Vec<NewRow> = rows
        .iter()
        .enumerate()
        .map(
            |(to, row)| match by_new.next_if(|&&(_, kept_to)| kept_to == to) {
                Some(&(from, _)) if old.get(from).is_some_and(|old| old.hash == row.hash) => {
                    NewRow::Kept {
                        from,
                        moved: isize_of(to) != place(from),
                    }
                }
                Some(&(from, _)) => NewRow::Grown { from },
                None => NewRow::New,
            },
        )
        .collect();
    let mut by_old = kept.iter().peekable();
    let mut fates: Vec<OldRow> = (0..count)
        .map(
            |from| match by_old.next_if(|&&(kept_from, _)| kept_from == from) {
                Some(&(_, to)) => OldRow::Kept(to),
                None => GONE,
            },
        )
        .collect();
    let free_new = |kind: &&mut NewRow| **kind == NewRow::New;
    let free_old = |fate: &&mut OldRow| **fate == GONE;
    for kind in new.iter_mut().take(screen.unwrap_or(0)) {
        *kind = NewRow::Shown;
    }
    // A row the subsequence left gone is kept at the nearest new row with
    // its text, even across rows the subsequence kept, as a list entry
    // moved past others or a box of two equal borders redrawn lower
    // (claude-code-reply recording); a history row is not looked for, so
    // it is found only at its place or higher.
    let gone_text: BTreeSet<u64> = fates
        .iter()
        .zip(old)
        .skip(history)
        .filter(|&(fate, row)| *fate == GONE && !row.is_blank())
        .map(|(_, row)| row.hash)
        .collect();
    // The read's rows with each gone row's text, found in one pass.
    let mut with_text: BTreeMap<u64, Vec<(usize, &mut NewRow)>> = BTreeMap::new();
    if !gone_text.is_empty() {
        for (to, (kind, row)) in new.iter_mut().zip(rows).enumerate() {
            if gone_text.contains(&row.hash) {
                with_text.entry(row.hash).or_default().push((to, kind));
            }
        }
    }
    for (from, (fate, row)) in fates.iter_mut().zip(old).enumerate().skip(history) {
        if *fate != GONE || row.is_blank() {
            continue;
        }
        let found = with_text
            .get_mut(&row.hash)
            .into_iter()
            .flatten()
            .filter(|(_, kind)| **kind == NewRow::New)
            .min_by_key(|(to, _)| isize_of(*to).saturating_sub(place(from)).unsigned_abs());
        if let Some((to, kind)) = found {
            **kind = NewRow::Kept {
                from,
                moved: isize_of(*to) != place(from),
            };
            *fate = OldRow::Kept(*to);
        }
    }
    // A row whose text grew where it was is kept, as the subsequence over
    // places found by text, which compares hashes, cannot find; found by
    // text, a row's place is known only from the rows kept around it.
    if free && !kept.is_empty() {
        for (from, (fate, old_row)) in fates.iter_mut().zip(old).enumerate().skip(history) {
            if old_row.is_blank() || *fate != GONE {
                continue;
            }
            if let Ok(to) = usize::try_from(place(from))
                && let Some(kind) = new.get_mut(to).filter(free_new)
                && let Some(new_row) = rows.get(to)
                && new_row.text.len() > old_row.text.len()
                && new_row.text.starts_with(&*old_row.text)
            {
                *kind = NewRow::Grown { from };
                *fate = OldRow::Kept(to);
            }
        }
    }
    // A blank row is kept where the kept row above it, or else below it,
    // puts it.
    let mut placed = kept.iter().peekable();
    let mut shift_above = None;
    for (from, (fate, old_row)) in fates.iter_mut().zip(old).enumerate() {
        while let Some(&&(kept_from, kept_to)) = placed.peek() {
            if kept_from > from {
                break;
            }
            shift_above = Some(isize_of(kept_to).saturating_sub(isize_of(kept_from)));
            placed.next();
        }
        if !old_row.is_blank() {
            continue;
        }
        let below = placed
            .peek()
            .map(|&&(kept_from, kept_to)| isize_of(kept_to).saturating_sub(isize_of(kept_from)));
        let row_shift = shift_above.or(below).unwrap_or(fixed);
        if let Ok(to) = usize::try_from(isize_of(from).saturating_add(row_shift))
            && rows.get(to).is_some_and(Row::is_blank)
            && let Some(kind) = new.get_mut(to).filter(free_new)
        {
            *kind = NewRow::Kept {
                from,
                moved: row_shift != fixed,
            };
            *fate = OldRow::Kept(to);
        }
    }
    // Rows above where the memory's first row went are history in a read
    // from the kept start, whether the start was accepted or refused, and
    // whether positions were trusted or not: under a rotation nothing is
    // above it, and a program that printed the history again longer moved
    // it down past text the last read never covered ("The alignment").
    // Found by text from an accepted start, the first row went where the
    // history block's kept rows went, and nowhere known when none was kept.
    // With only the visible screen aligned, the rows above it are history.
    let first_went = if screen.is_some() {
        0
    } else if free && !refused {
        let history_pairs: Vec<Pair> = kept
            .iter()
            .copied()
            .filter(|&(from, _)| from < history)
            .collect();
        if history_pairs.is_empty() {
            0
        } else {
            commonest_shift(&history_pairs, 0)
        }
    } else {
        fixed
    };
    let top = usize::try_from(first_went).unwrap_or(0).min(total);
    for kind in new.iter_mut().take(top) {
        if *kind == NewRow::New {
            *kind = NewRow::Shown;
        }
    }
    // The rows left between two kept rows, or a kept row and the read's
    // edge, paired by likeness ("The alignment"); a blank row is alike to
    // none, and a history row is never rewritten. A read with no kept row
    // pairs nothing.
    if !kept.is_empty() {
        let mut bounds: Vec<(Option<Pair>, Option<Pair>)> = Vec::new();
        let mut previous = None;
        for &pair in kept {
            bounds.push((previous, Some(pair)));
            previous = Some(pair);
        }
        bounds.push((previous, None));
        for (above, below) in bounds {
            let old_range = above.map_or(0, |(from, _)| from.saturating_add(1))
                ..below.map_or(count, |(from, _)| from);
            let new_range =
                above.map_or(0, |(_, to)| to.saturating_add(1))..below.map_or(total, |(_, to)| to);
            let prefer = below.or(above).map_or(fixed, |(from, to)| {
                isize_of(to).saturating_sub(isize_of(from))
            });
            let old_gap: Vec<Candidate<&mut OldRow>> = fates
                .iter_mut()
                .zip(old)
                .enumerate()
                .skip(old_range.start)
                .take(old_range.len())
                .filter(|(from, (fate, row))| {
                    *from >= history && place(*from) >= 0 && **fate == GONE && !row.is_blank()
                })
                .map(|(from, (fate, row))| Candidate {
                    at: from,
                    likeness: Likeness::of(&row.text),
                    slot: fate,
                })
                .collect();
            if old_gap.is_empty() {
                continue;
            }
            let new_gap: Vec<Candidate<&mut NewRow>> = new
                .iter_mut()
                .zip(rows)
                .enumerate()
                .skip(new_range.start)
                .take(new_range.len())
                .filter(|(_, (kind, row))| **kind == NewRow::New && !row.is_blank())
                .map(|(to, (kind, row))| Candidate {
                    at: to,
                    likeness: Likeness::of(&row.text),
                    slot: kind,
                })
                .collect();
            for (from, to) in align::pair(old_gap, new_gap, prefer) {
                *to.slot = NewRow::Rewritten {
                    from: from.at,
                    moved: isize_of(to.at) != place(from.at),
                    alone: false,
                };
                *from.slot = OldRow::Rewritten(to.at);
            }
        }
    }
    // The caret's line is identified by its first row ("Keys"): when the
    // caret's line now starts where the last read's caret line, which had
    // text, started, and that row is otherwise new, it is that line
    // rewritten, unless it only lost text while the caret moved forward
    // over text both reads show unchanged, as a clear writing its prompt
    // where a homed caret was.
    if let (Some((old_row, old_column)), Some(caret)) = (
        memory
            .caret
            .and_then(|old| Some((old.row.checked_sub(memory.skipped)?, old.line_column)))
            .filter(|&(row, _)| row < count),
        caret,
    ) {
        let first = line_start(old, old_row);
        let to = line_start(rows, caret);
        if !free
            && isize_of(to) == place(first)
            && has_text(old, first)
            && let Some(fate) = fates.get_mut(first).filter(free_old)
            && let Some(kind) = new.get_mut(to).filter(free_new)
            && !written_past(
                (old, first, old_column),
                (rows, to, line_column(rows, caret, read.caret_column)),
            )
        {
            *kind = NewRow::Rewritten {
                from: first,
                moved: false,
                alone: false,
            };
            *fate = OldRow::Rewritten(to);
        }
    }
    // A row rewritten elsewhere than its place moved with its neighbours
    // when a row next to it was kept in the same move.
    let mut new: Vec<NewRow> = new
        .iter()
        .enumerate()
        .map(|(to, &kind)| {
            let NewRow::Rewritten {
                from, moved: true, ..
            } = kind
            else {
                return kind;
            };
            let distance = isize_of(to).saturating_sub(place(from));
            let with_neighbour = [to.checked_sub(1), to.checked_add(1)]
                .into_iter()
                .flatten()
                .any(|next| match new.get(next) {
                    Some(NewRow::Kept { from: kept, .. } | NewRow::Grown { from: kept }) => {
                        isize_of(next).saturating_sub(place(*kept)) == distance
                    }
                    _ => false,
                });
            NewRow::Rewritten {
                from,
                moved: true,
                alone: !with_neighbour,
            }
        })
        .collect();
    // Gone rows that linger, and lingering rows taken back.
    let old_caret = memory
        .caret
        .and_then(|caret| caret.row.checked_sub(memory.skipped));
    for (from, (fate, old_row)) in fates.iter_mut().zip(old).enumerate() {
        if *fate != GONE {
            continue;
        }
        let at = place(from);
        // A row the rotation carried past the read's start is in the
        // history, or out of the buffer when the read starts at the
        // document's start.
        if at < 0 {
            *fate = if read.at_document_start {
                OldRow::Left
            } else {
                OldRow::Above
            };
            continue;
        }
        if old_row.is_blank() {
            continue;
        }
        let below_caret = old_caret.is_some_and(|row| from >= row)
            || caret.is_some_and(|row| at >= isize_of(row));
        if old_row.redrawn || below_caret {
            *fate = OldRow::Gone { lingering: true };
        }
    }
    let skip = isize_of(memory.skipped);
    let mut lingering: Vec<(isize, u64, LingerId)> = memory
        .lingering_at(read.at_ms)
        .map(|row| {
            (
                row.at.saturating_sub(skip).saturating_add(fixed),
                row.row.hash,
                row.id,
            )
        })
        .collect();
    let mut returned = Vec::new();
    for (to, (kind, row)) in new.iter_mut().zip(rows).enumerate() {
        if *kind != NewRow::New || row.is_blank() {
            continue;
        }
        let nearest = lingering
            .iter()
            .enumerate()
            .filter(|(_, (_, hash, _))| *hash == row.hash)
            .min_by_key(|(_, (at, _, _))| at.saturating_sub(isize_of(to)).unsigned_abs())
            .map(|(index, &(at, _, id))| (index, at, id));
        if let Some((index, at, id)) = nearest {
            *kind = NewRow::Returned {
                moved: at != isize_of(to),
            };
            returned.push((to, id));
            lingering.remove(index);
        }
    }
    let caret_rows = |from: &usize| old_caret.is_none_or(|row| *from <= row);
    let kept_caret = (0..count).filter(caret_rows).any(|from| {
        has_text(old, from)
            && matches!(fates.get(from), Some(&OldRow::Kept(to)) if new.get(to) != Some(&NewRow::Shown))
    });
    let kept_text = (0..count)
        .any(|from| has_text(old, from) && matches!(fates.get(from), Some(OldRow::Kept(_))));
    let paired = fates
        .iter()
        .any(|fate| matches!(fate, OldRow::Rewritten(_)));
    Aligned {
        new,
        old: fates,
        fixed,
        place: place_shift,
        rotation,
        kept_caret,
        kept_text,
        paired,
        ambiguous: false,
        left: read.at_document_start,
        refused,
        returned,
    }
}

/// The memory after a read aligned with `memory`: its rows, each with its
/// history carried from the old row it was, the lingering rows, the
/// remembered history and the anchors; and the rows of the last read that
/// started to linger, each by its index in [`Outcome::old`](super::Outcome::old) with the
/// number `next_linger` gave it.
pub(super) fn remember(
    memory: &Screen,
    (mut rows, aligned, read): (Vec<Row>, &Aligned, &Read),
    ((width, height), caret): ((usize, usize), Option<usize>),
    next_linger: &mut u64,
) -> (Screen, Vec<(usize, LingerId)>) {
    let now = read.at_ms;
    let skip = isize_of(memory.skipped);
    // Where a row of the last read that did not move is now, counted as
    // the last read's rows are.
    let shift = aligned.fixed.saturating_sub(skip);
    // The lingering rows the alignment took back are no longer lingering.
    let mut lingering: Vec<Lingering> = memory
        .lingering_at(now)
        .filter(|row| aligned.returned.iter().all(|&(_, id)| id != row.id))
        .map(|row| Lingering {
            at: row.at.saturating_add(shift),
            ..row.clone()
        })
        .collect();
    // The alignment has a kind for each of the read's rows.
    for (kind, row) in aligned.new.iter().zip(&mut rows) {
        match *kind {
            NewRow::Kept { from, .. } | NewRow::Grown { from } => {
                row.redrawn = memory.rows.get(from).is_some_and(|old| old.redrawn);
            }
            NewRow::Rewritten { .. } | NewRow::Returned { .. } => row.redrawn = true,
            NewRow::New | NewRow::Shown => {}
        }
    }
    let mut lingered = Vec::new();
    for (from, fate) in aligned.old.iter().enumerate() {
        if *fate == (OldRow::Gone { lingering: true })
            && let Some(row) = memory.rows.get(from)
        {
            let id = LingerId(*next_linger);
            *next_linger = next_linger.saturating_add(1);
            lingering.push(Lingering {
                id,
                row: row.clone(),
                since_ms: now,
                at: isize_of(from).saturating_add(aligned.fixed),
            });
            lingered.push((from.saturating_add(memory.skipped), id));
        }
    }
    let read_caret = ReadCaret::of(&rows, caret, read);
    let mut next = Screen {
        next: next_of(rows.len(), read.above, memory.height),
        rows,
        skipped: 0,
        width,
        height,
        at_document_start: read.at_document_start,
        caret: read_caret,
        shows_text: shows_text(&read.screen),
        lingering,
        marks: Vec::new(),
        newest_mark: None,
        places: Vec::new(),
        continued: false,
    };
    next.own_kept();
    let fates = aligned.fates(memory);
    // Above the last read a mark keeps its place, as a place does ("The
    // review anchor"), above a refused start too.
    let place = aligned.place.saturating_sub(isize_of(memory.skipped));
    next.marks = memory
        .marks
        .iter()
        .filter_map(|&mark| map_mark(mark, &fates, place, (&next.rows, read.at_document_start)))
        .collect();
    next.newest_mark = memory
        .newest_mark
        .and_then(|mark| map_mark(mark, &fates, place, (&next.rows, read.at_document_start)));
    next.places = memory
        .places
        .iter()
        .filter_map(|&(number, anchor)| {
            map_anchor(anchor, memory, aligned, &fates, &next, read).map(|anchor| (number, anchor))
        })
        .collect();
    (next, lingered)
}
