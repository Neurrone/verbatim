//! The check of where a read says the rows and the review position went.

use super::lines::{on_screen, row_text, unique_rows};
use super::{Observation, Violation};

/// Checks a reader's mapping of `previous`'s rows onto `read`'s, both on
/// the same screen.
pub(super) fn check_moved(
    violations: &mut Vec<Violation>,
    index: usize,
    previous: &Observation,
    read: &Observation,
    moved: &[Option<usize>],
) {
    let now = unique_rows(&read.rows);
    let mut before: Vec<(&str, usize)> = unique_rows(&previous.rows).into_iter().collect();
    before.sort_by_key(|&(_, row)| row);
    for (text, row) in before {
        let Some(&went) = now.get(text) else {
            continue;
        };
        if !on_screen(previous, row) || !on_screen(read, went) {
            continue;
        }
        let said = moved.get(row).copied().flatten();
        if said != Some(went) {
            violations.push(Violation::Mismapped {
                read: index,
                row,
                went,
                said,
            });
        }
    }
}

/// Checks the review position the reader reported after read `index`
/// against where it was after `previous`, a read on the same screen.
pub(super) fn check_review(
    violations: &mut Vec<Violation>,
    index: usize,
    previous: Option<&Observation>,
    read: &Observation,
) {
    let said = read.heard.review;
    // Rows above the read are in the history, down to the document's
    // first row; none is below the read's last.
    if let Some(row) = said
        && (usize::try_from(row).is_ok_and(|row| row >= read.rows.len())
            || row.unsigned_abs() > read.start && row < 0)
    {
        violations.push(Violation::ReviewOutside { read: index, row });
        return;
    }
    let Some(previous) = previous else {
        return;
    };
    let Some(row) = previous
        .heard
        .review
        .and_then(|row| usize::try_from(row).ok())
        .filter(|&row| row < previous.rows.len())
    else {
        return;
    };
    let text = row_text(&previous.rows, row);
    let (before, now) = (unique_rows(&previous.rows), unique_rows(&read.rows));
    if before.contains_key(text)
        && on_screen(previous, row)
        && let Some(&went) = now.get(text)
        && on_screen(read, went)
        && said != Some(isize::try_from(went).unwrap_or(isize::MAX))
    {
        violations.push(Violation::ReviewMoved {
            read: index,
            went,
            said,
        });
    }
}
