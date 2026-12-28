//! Readers whose faults are known, and one that tells the truth.

use verbatim_term_sim::oracle::{Heard, Reader, Reason, Reply, Size, Spoken, Withheld};
use verbatim_term_sim::{Query, Refused, Snapshot};

use crate::oracle::rig::rows;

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
