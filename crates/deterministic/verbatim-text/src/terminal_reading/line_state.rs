//! What is kept of each line between reads: what it last said, what it holds
//! back, and the wait each hold ends by.

use super::step::{ColourRun, Speech};
use super::{pause_end, window_end};
use crate::terminal_rows::Text;

/// A read's colours by row, each row's when the read took them.
pub(super) type RowColours<'a> = Option<&'a [Option<&'a Vec<ColourRun>>]>;

/// What a line waits for, besides a volatile row's settling.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) enum Wait {
    /// Nothing.
    Nothing,
    /// A growing line's unfinished word ("Growing lines"), due when the
    /// quiet period after its growth ends.
    Word { due_ms: u64 },
    /// The keys' pause ("Rows the keys own").
    Keys,
    /// A read with colours in the keys' window: the caret's line's text
    /// after the caret that was not typed, which a read without colours
    /// cannot tell from a suggestion ("Colours"); spoken as gained when
    /// the window ends without one.
    Colours(String),
}

impl Wait {
    /// When it is due, given the keys' last two times.
    fn due(&self, keys: Option<(u64, Option<u64>)>) -> Option<u64> {
        match self {
            Self::Nothing => None,
            Self::Word { due_ms } => Some(*due_ms),
            Self::Keys => keys.map(|(at, interval)| pause_end(at, interval)),
            Self::Colours(_) => keys.map(|(at, _)| window_end(at)),
        }
    }
}

/// A line's hold: whether it is volatile, and what it waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) enum Hold {
    /// Not volatile, or no longer: its hold was released or dropped.
    Steady(Wait),
    /// Volatile and settling ("Volatile rows"): silent until the quiet
    /// period after its last change ends.
    Settling { due_ms: u64 },
    /// Volatile, its settling replaced by another rule's wait: its next
    /// change the program owns is held at once.
    Volatile(Wait),
}

impl Default for Hold {
    fn default() -> Self {
        Self::Steady(Wait::Nothing)
    }
}

impl Hold {
    /// What it waits for besides settling; `None` while settling.
    pub(super) fn wait(&self) -> Option<&Wait> {
        match self {
            Self::Steady(wait) | Self::Volatile(wait) => Some(wait),
            Self::Settling { .. } => None,
        }
    }

    /// The hold waiting for `wait` instead, as volatile as it was.
    pub(super) fn with_wait(&self, wait: Wait) -> Self {
        match self {
            Self::Steady(_) => Self::Steady(wait),
            Self::Settling { .. } | Self::Volatile(_) => Self::Volatile(wait),
        }
    }

    pub(super) fn is_volatile(&self) -> bool {
        !matches!(self, Self::Steady(_))
    }

    /// Whether it waits for anything.
    pub(super) fn holds(&self) -> bool {
        self.wait() != Some(&Wait::Nothing)
    }

    pub(super) fn holds_word(&self) -> bool {
        matches!(self.wait(), Some(Wait::Word { .. }))
    }

    /// When it is due, given the keys' last two times.
    fn due(&self, keys: Option<(u64, Option<u64>)>) -> Option<u64> {
        match self {
            Self::Steady(wait) | Self::Volatile(wait) => wait.due(keys),
            Self::Settling { due_ms } => Some(*due_ms),
        }
    }

    /// A line that lost text no longer holds its unfinished word.
    pub(super) fn drop_word(&mut self) {
        if self.holds_word() {
            *self = self.with_wait(Wait::Nothing);
        }
    }

    /// The text held for colours, no longer held.
    pub(super) fn take_colours(&mut self) -> Option<String> {
        let Some(Wait::Colours(after)) = self.wait() else {
            return None;
        };
        let after = after.clone();
        *self = self.with_wait(Wait::Nothing);
        Some(after)
    }
}

/// A line's change found at a read, spoken or held by the rules of
/// output: when, and which read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Change {
    pub(super) at_ms: u64,
    pub(super) read: u64,
}

/// What a hold says when it is released ([`TerminalReader::held`](super::TerminalReader::held)).
pub(super) enum Released {
    Growth(String),
    Changed(String),
    Gained(String),
}

impl Released {
    /// It spoken of the line at `row`.
    pub(super) fn at(self, row: usize) -> Speech {
        match self {
            Self::Growth(text) => Speech::Growth { row, text },
            Self::Changed(text) => Speech::Changed { row, text },
            Self::Gained(text) => Speech::Gained { row, text },
        }
    }

    pub(super) fn into_text(self) -> String {
        match self {
            Self::Growth(text) | Self::Changed(text) | Self::Gained(text) => text,
        }
    }
}

/// A line's history ("The memory"), kept on its first row, or on the
/// first row kept of it once the rows above are trimmed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct LineState {
    /// Its text as last read, shared with the memory's row when it is one
    /// row read whole.
    pub(super) text: Text,
    /// What the user was last told of it, or knew of it when it was read
    /// silently: a growing line's spoken start while its word is held.
    /// Usually the same text as `text`, shared.
    pub(super) said: Text,
    /// Whether it is volatile, and what it waits for.
    pub(super) hold: Hold,
    /// Its last change the rules of output found, other than as a key's
    /// answer, which the next judges volatility by.
    pub(super) changed: Option<Change>,
    /// When it last changed outside a key's window.
    pub(super) unprompted_ms: Option<u64>,
    /// When it last grew, which the next growth's quiet period follows.
    pub(super) grew_ms: Option<u64>,
    /// Whether a key changed it since it appeared: it holds input.
    pub(super) input: bool,
    /// How much of `text`, in bytes, is above the read, or above the
    /// rows kept once they are trimmed: the start of a line the first row
    /// continues. Speech quotes only the rest.
    pub(super) cut: usize,
}

impl LineState {
    pub(super) fn read(text: &Text) -> Self {
        Self {
            text: text.clone(),
            said: text.clone(),
            ..Self::default()
        }
    }

    /// When what it waits for is due, given the keys' last two times.
    pub(super) fn due(&self, keys: Option<(u64, Option<u64>)>) -> Option<u64> {
        self.hold.due(keys)
    }

    /// Holds nothing, not volatile, and all of it heard.
    pub(super) fn settle(&mut self) {
        self.hold = Hold::default();
        self.said.clone_from(&self.text);
    }
}

/// A row's history beyond the memory's: its colours, and its line's when it
/// starts one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct RowState {
    pub(super) hash: u64,
    /// The memory's row's text, shared.
    pub(super) text: Text,
    pub(super) colours: Option<Vec<ColourRun>>,
    pub(super) line: Option<Box<LineState>>,
    /// The first row of its line, an index of the screen's rows.
    pub(super) start: usize,
}
