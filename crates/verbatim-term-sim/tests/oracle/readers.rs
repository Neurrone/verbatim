//! Readers whose faults are known, and one that tells the truth.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_term_sim::oracle::{
    Heard, Observation, Reader, Reason, Reply, Seen, Size, Spoken, Withheld,
};
use verbatim_term_sim::{Query, Refused, Snapshot, screen_rows};

use crate::rig::rows;

/// Reads the screen and speaks every row whose text differs from the row
/// at the same place in the previous read, as if rows never moved; its
/// review position is on the read's last row.
pub(super) struct SameCoordinate {
    pub(super) previous: Vec<String>,
}

impl Reader for SameCoordinate {
    fn query(&self) -> Query {
        Query::default()
    }

    fn read(&mut self, read: &Result<Snapshot, Refused>) -> Reply {
        let rows = rows(read, Size::SMALL.width);
        let spoken = rows
            .iter()
            .enumerate()
            .filter(|(row, text)| !text.is_empty() && self.previous.get(*row) != Some(*text))
            .map(|(row, text)| Spoken::Line {
                row,
                text: text.clone(),
            })
            .collect();
        let moved = Some((0..self.previous.len()).map(Some).collect());
        let review = rows
            .len()
            .checked_sub(1)
            .and_then(|row| isize::try_from(row).ok());
        self.previous = rows;
        Reply::Heard(Heard {
            spoken,
            moved,
            review,
            ..Heard::default()
        })
    }
}

/// Reads from where the read before said to start, as the read program
/// does, and speaks the lines with text that a longest common subsequence
/// of the two reads' lines with text leaves unmatched.
pub(super) struct TextDiff {
    pub(super) query: Query,
    pub(super) previous: Vec<String>,
}

impl Reader for TextDiff {
    fn query(&self) -> Query {
        self.query
    }

    fn read(&mut self, read: &Result<Snapshot, Refused>) -> Reply {
        let rows = rows(read, Size::SMALL.width);
        let lines = |rows: &[String]| -> Vec<usize> {
            (0..rows.len())
                .filter(|&row| !rows[row].is_empty())
                .collect()
        };
        let (old, new) = (lines(&self.previous), lines(&rows));
        let mut longest = vec![vec![0_usize; new.len() + 1]; old.len() + 1];
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                longest[i][j] = if self.previous[old[i]] == rows[new[j]] {
                    longest[i + 1][j + 1] + 1
                } else {
                    longest[i + 1][j].max(longest[i][j + 1])
                };
            }
        }
        let mut moved = vec![None; self.previous.len()];
        let mut matched = BTreeSet::new();
        let (mut i, mut j) = (0, 0);
        while i < old.len() && j < new.len() {
            if self.previous[old[i]] == rows[new[j]] {
                moved[old[i]] = Some(new[j]);
                matched.insert(new[j]);
                i += 1;
                j += 1;
            } else if longest[i + 1][j] >= longest[i][j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        let spoken = new
            .iter()
            .filter(|row| !matched.contains(*row))
            .map(|&row| Spoken::Line {
                row,
                text: rows[row].clone(),
            })
            .collect();
        let snapshot = read.as_ref().expect("a simulated read");
        self.query = Query {
            start: Some(snapshot.next_start),
            screen_rows: screen_rows(&snapshot.screen),
            count: false,
            above: 0,
        };
        self.previous = rows;
        Reply::Heard(Heard {
            spoken,
            moved: Some(moved),
            ..Heard::default()
        })
    }
}

/// Reads the screen and says nothing.
pub(super) struct Silent;

impl Reader for Silent {
    fn query(&self) -> Query {
        Query::default()
    }

    fn read(&mut self, _read: &Result<Snapshot, Refused>) -> Reply {
        Reply::Heard(Heard::default())
    }
}

/// Reads the screen and counts every row of each read, and one row more,
/// in a summary.
pub(super) struct CountsEveryRow;

impl Reader for CountsEveryRow {
    fn query(&self) -> Query {
        Query::default()
    }

    fn read(&mut self, read: &Result<Snapshot, Refused>) -> Reply {
        let rows = rows(read, Size::SMALL.width).len();
        Reply::Heard(Heard {
            spoken: vec![Spoken::Summary { rows: 0..rows + 1 }],
            ..Heard::default()
        })
    }
}

/// Reads the screen, speaks a line on a row that was blank at the same
/// place in the previous read, and withholds for `reason` every line whose
/// text differs from the other text the row at the same place had.
pub(super) struct ClaimsEveryChange {
    reason: Reason,
    previous: Vec<String>,
}

impl ClaimsEveryChange {
    pub(super) fn new(reason: Reason) -> Self {
        Self {
            reason,
            previous: Vec::new(),
        }
    }
}

impl Reader for ClaimsEveryChange {
    fn query(&self) -> Query {
        Query::default()
    }

    fn read(&mut self, read: &Result<Snapshot, Refused>) -> Reply {
        let rows = rows(read, Size::SMALL.width);
        let mut heard = Heard::default();
        for (row, text) in rows.iter().enumerate() {
            let before = self.previous.get(row).map_or("", String::as_str);
            if text.is_empty() || text == before {
                continue;
            }
            if before.is_empty() {
                heard.spoken.push(Spoken::Line {
                    row,
                    text: text.clone(),
                });
            } else {
                heard.withheld.push(Withheld {
                    row,
                    reason: self.reason,
                });
            }
        }
        self.previous = rows;
        Reply::Heard(heard)
    }
}

/// Reads the screen, or the whole text when `whole`, and says at each read
/// what its script gives for that read, counted from the first, and
/// nothing past the script's end.
pub(super) struct Scripted {
    pub(super) whole: bool,
    pub(super) script: Vec<Heard>,
    pub(super) at: usize,
}

impl Scripted {
    pub(super) fn new(script: Vec<Heard>) -> Self {
        Self {
            whole: false,
            script,
            at: 0,
        }
    }
}

impl Reader for Scripted {
    fn query(&self) -> Query {
        if self.whole {
            Whole.query()
        } else {
            Query::default()
        }
    }

    fn read(&mut self, _read: &Result<Snapshot, Refused>) -> Reply {
        let heard = self.script.get(self.at).cloned().unwrap_or_default();
        self.at += 1;
        Reply::Heard(heard)
    }
}

/// Reads the whole text and withholds every line with text as volatile.
pub(super) struct HoldsEveryLine;

impl Reader for HoldsEveryLine {
    fn query(&self) -> Query {
        Whole.query()
    }

    fn read(&mut self, read: &Result<Snapshot, Refused>) -> Reply {
        let snapshot = read.as_ref().expect("a simulated read");
        let text = snapshot.text.strip_suffix("\r\n").unwrap_or(&snapshot.text);
        let mut withheld = Vec::new();
        let mut row = 0;
        for line in text.split("\r\n") {
            if !line.trim_end().is_empty() {
                withheld.push(Withheld {
                    row,
                    reason: Reason::Volatile,
                });
            }
            row += line.chars().count().div_ceil(Size::SMALL.width).max(1);
        }
        Reply::Heard(Heard {
            withheld,
            ..Heard::default()
        })
    }
}

/// Reads the whole text and hears nothing, to learn which rows each read
/// covers.
pub(super) struct Whole;

impl Reader for Whole {
    fn query(&self) -> Query {
        // From the screen's top up past the document's start.
        Query {
            above: u32::MAX / 2,
            ..Query::default()
        }
    }

    fn read(&mut self, _read: &Result<Snapshot, Refused>) -> Reply {
        Reply::Heard(Heard::default())
    }
}

/// Reads the whole text and reports by text: on the main screen, every
/// line whose text no earlier read showed, as the read shows it, but a
/// line whose start left the buffer when its text ends one shown before;
/// every row whose text is on exactly one row of both reads where that
/// text went; and a review position that stays on its text while that text
/// is on exactly one row, and otherwise goes to the read's first row. It is
/// given the rows of the same reads taken by [`Whole`].
pub(super) struct Truth {
    pub(super) reads: Vec<Observation>,
    pub(super) at: usize,
    /// Every line's text the main screen showed.
    pub(super) shown: BTreeSet<String>,
    /// The text of the row the review position is on.
    pub(super) review: Option<String>,
}

/// The rows' texts, padding left out, which only a line's last row has.
pub(super) fn texts(rows: &[Seen]) -> Vec<String> {
    rows.iter()
        .enumerate()
        .map(|(row, seen)| {
            // Padding is the spaces after the line's last character, so a
            // row keeps the spaces at its end only when its line wraps onto
            // a row with text.
            let trimmed = seen.text.trim_end();
            let mut next = row;
            let mut more = false;
            while rows[next].wraps && next + 1 < rows.len() {
                next += 1;
                if !rows[next].text.trim_end().is_empty() {
                    more = true;
                    break;
                }
            }
            if more && !trimmed.is_empty() {
                seen.text.clone()
            } else {
                trimmed.to_owned()
            }
        })
        .collect()
}

/// The rows of `rows` with each text that is on exactly one of them.
fn unique(rows: &[String]) -> BTreeMap<&str, usize> {
    let mut found: BTreeMap<&str, Option<usize>> = BTreeMap::new();
    for (row, text) in rows.iter().enumerate() {
        if !text.is_empty() {
            found
                .entry(text)
                .and_modify(|at| *at = None)
                .or_insert(Some(row));
        }
    }
    found
        .into_iter()
        .filter_map(|(text, row)| row.map(|row| (text, row)))
        .collect()
}

impl Reader for Truth {
    fn query(&self) -> Query {
        Whole.query()
    }

    fn read(&mut self, _read: &Result<Snapshot, Refused>) -> Reply {
        let read = &self.reads[self.at];
        let mut spoken = Vec::new();
        let mut lines = Vec::new();
        let mut first = 0;
        for (at, seen) in read.main.iter().enumerate() {
            if seen.wraps && at + 1 < read.main.len() {
                continue;
            }
            let rows = &read.main[first..=at];
            let text: String = rows.iter().map(|seen| seen.text.as_str()).collect();
            // A line is new or not by its text after the rows of only
            // spaces at its start.
            let blank = rows
                .iter()
                .take_while(|seen| seen.text.trim_end().is_empty())
                .map(|seen| seen.text.len())
                .sum::<usize>();
            let text = text.trim_end().to_owned();
            let key = text.get(blank..).unwrap_or_default().to_owned();
            lines.push((first, text, key));
            first = at + 1;
        }
        for (row, text, key) in &lines {
            let cut = *row == 0 && read.continued;
            let shown = self.shown.contains(key)
                || (cut && self.shown.iter().any(|shown| shown.ends_with(key.as_str())));
            if !text.is_empty() && !shown {
                spoken.push(Spoken::Line {
                    row: *row,
                    text: text.clone(),
                });
            }
        }
        self.shown.extend(lines.into_iter().map(|(_, _, key)| key));
        let rows = texts(&read.rows);
        let previous = self
            .at
            .checked_sub(1)
            .map(|previous| texts(&self.reads[previous].rows));
        let now = unique(&rows);
        let moved = previous.map(|previous| {
            let mut moved = vec![None; previous.len()];
            for (text, row) in unique(&previous) {
                moved[row] = now.get(text).copied();
            }
            moved
        });
        let review = match self.review.as_deref().and_then(|text| now.get(text)) {
            Some(&row) => Some(row),
            None => (!rows.is_empty()).then_some(0),
        };
        self.review = review.map(|row| rows[row].clone());
        self.at += 1;
        Reply::Heard(Heard {
            spoken,
            moved,
            review: review.and_then(|row| isize::try_from(row).ok()),
            ..Heard::default()
        })
    }
}
