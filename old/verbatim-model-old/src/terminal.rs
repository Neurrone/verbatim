//! The old Core's asks of a terminal: which read it owes its rules
//! ([`TerminalScope`]) and the rows a command search found
//! ([`TerminalMatch`]).

use serde::{Deserialize, Serialize};

/// A row a terminal's command search found, as Core's terminal reader
/// reads it from the search's batch: where it is, in rows above where the
/// next read starts (negative below it), and the text read from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalMatch {
    /// Rows above the start.
    pub above: i32,
    /// The text of the rows read from it, padding and line breaks as the
    /// terminal gave them.
    pub text: String,
}

/// Which read of a terminal Core owes its rules, taken with the next
/// read it sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalScope {
    /// A read as any other, whatever the on-demand state, before a review
    /// command, which Core answers from its memory once the read is
    /// aligned.
    Fresh,
    /// A count read: a read as any other from `start`, the start the lost
    /// read named, which, when that start is refused, counts the rows above
    /// it; the reading rules ask for it after a lost read whose start shrank
    /// ("A lost read").
    Count {
        /// The start the lost read named.
        start: crate::TextAnchor,
    },
    /// A first read again, counted up from the document's end by `height`
    /// rows with as many rows above, so that it holds its history block
    /// ("The read").
    HistoryBlock {
        /// The screen's height the first read found.
        height: u32,
    },
}
