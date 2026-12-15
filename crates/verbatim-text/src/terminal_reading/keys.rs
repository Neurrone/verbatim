//! The keys' window: the newest key, whose row a change is, and where a key
//! moves the caret.

use super::step::{KeyKind, KeyTag};
use super::{Caret, window_end};
use crate::terminal_rows::{NewRow, Outcome, Row};

/// The newest key given: when it reached the program, the interval before
/// it, and its names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct NewestKey {
    pub(super) at_ms: u64,
    pub(super) interval_ms: Option<u64>,
    pub(super) tag: KeyTag,
}

/// The keys' window ("Keys and their window"), the one record of the keys
/// given.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) enum KeyWindow {
    /// No window open: before any key, once a read past the window's end
    /// closed it, or after the focus arrived or left. The newest key stays
    /// for the keys' pause and the next key's interval, but goes with the
    /// focus when it leaves.
    Closed { newest: Option<NewestKey> },
    /// Keys within each other's windows, which end [`KEY_WINDOW_MS`](super::KEY_WINDOW_MS) after
    /// the newest: a read or a key past the end closes it, and until then
    /// whether it holds a time is judged by its end.
    Open { newest: NewestKey, keys: Keys },
}

impl KeyWindow {
    pub(super) fn newest(&self) -> Option<&NewestKey> {
        match self {
            Self::Closed { newest } => newest.as_ref(),
            Self::Open { newest, .. } => Some(newest),
        }
    }

    /// The keys of the window open, whether or not it has ended yet.
    pub(super) fn open(&self) -> Option<&Keys> {
        match self {
            Self::Closed { .. } => None,
            Self::Open { keys, .. } => Some(keys),
        }
    }

    pub(super) fn open_mut(&mut self) -> Option<&mut Keys> {
        match self {
            Self::Closed { .. } => None,
            Self::Open { keys, .. } => Some(keys),
        }
    }

    /// Whether the window is open and holds `at_ms`, from the newest key
    /// to its end.
    pub(super) fn holds(&self, at_ms: u64) -> bool {
        match self {
            Self::Closed { .. } => false,
            Self::Open { newest, .. } => at_ms >= newest.at_ms && at_ms <= window_end(newest.at_ms),
        }
    }

    /// Closes the window, keeping the newest key.
    pub(super) fn close(&mut self) {
        *self = Self::Closed {
            newest: self.newest().copied(),
        };
    }

    /// The newest key's time and the interval before it, which a hold
    /// waiting for the keys' pause is due by.
    pub(super) fn times(&self) -> Option<(u64, Option<u64>)> {
        self.newest()
            .map(|newest| (newest.at_ms, newest.interval_ms))
    }
}

/// The keys of an open window.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Keys {
    /// When the first reached the program.
    pub(super) first_ms: u64,
    /// The keys, oldest first.
    pub(super) kinds: Vec<KeyKind>,
    /// The caret's line before them or, since the last caret key joined,
    /// the caret the last read left, mapped through each read: a caret back there, on
    /// its line unchanged, is where the keys left it, whatever the program
    /// did with its cursor as it drew in between ("Keys and their window").
    pub(super) origin: Option<Caret>,
    /// Typing not yet shown, with when each reached the program.
    pub(super) typed: Vec<(String, u64)>,
}

/// Who owns a change a read found ("Keys and their window").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owner {
    /// The program's, judged by the rules of output.
    Program,
    /// The keys': the caret's line by the caret step, any other line by
    /// "Rows the keys own".
    Keys,
}

/// How the caret moved from the last read's caret, mapped through the
/// alignment, to the read's: found once for each read ("The caret's
/// line").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Move {
    /// No caret, or the last read's caret not found: nothing to compare.
    Unknown,
    /// On the same row, at the same column.
    Still,
    /// Along the same line.
    Along,
    /// Not at all: the empty row below the typed line appeared where the
    /// caret already was, the last read's text having stopped above it.
    RowShown,
    /// Onto another line that was already there.
    Onto,
    /// Onto a new line.
    New,
}

impl Move {
    /// The move from `before` to `caret`, the caret's line new when every
    /// row of it with text is new.
    pub(super) fn of(
        caret: Option<&Caret>,
        before: Option<&Caret>,
        outcome: &Outcome,
        rows: &[Row],
    ) -> Self {
        let Some(caret) = caret else {
            return Self::Unknown;
        };
        if let Some(before) = before
            && before.line == caret.line
        {
            return if before.row == caret.row && before.typing == caret.column {
                Self::Still
            } else if Self::row_shown(caret, before, outcome, rows) {
                Self::RowShown
            } else {
                Self::Along
            };
        }
        // The caret's line's rows, the caret's line being one of the read's.
        let end = outcome
            .lines
            .iter()
            .find(|line| line.rows.start == caret.line)
            .map_or(caret.line.saturating_add(1), |line| line.rows.end);
        let fresh = outcome
            .rows
            .iter()
            .zip(rows)
            .take(end)
            .skip(caret.line)
            .all(|(kind, row)| row.is_blank() || *kind == NewRow::New);
        if fresh { Self::New } else { Self::Onto }
    }

    /// Whether the caret's row is an empty row new in this read, directly
    /// below the row the last read found the caret on, at the same column
    /// of it, with the line's text unchanged ("The caret's line").
    fn row_shown(caret: &Caret, before: &Caret, outcome: &Outcome, rows: &[Row]) -> bool {
        caret.row == before.row.saturating_add(1)
            && caret.text == before.text
            && outcome.rows.get(caret.row) == Some(&NewRow::New)
            && rows.get(caret.row).is_some_and(Row::is_blank)
            && rows.get(before.row).is_some_and(|row| {
                caret.column == before.column.saturating_add(row.text.chars().count())
            })
    }
}

/// What the caret step answered.
#[derive(Default)]
pub(super) struct CaretAnswer {
    /// The caret's line, when the step spoke of it or found it the keys';
    /// its change is then not output.
    pub(super) line: Option<usize>,
    /// From a read without colours, the text after the caret that was not
    /// typed, which waits for a read with them ("Colours").
    pub(super) held: Option<String>,
}
