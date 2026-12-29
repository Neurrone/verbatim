//! What a read's step says and withholds, with the key and the read it answers.

use crate::terminal_rows::{Lost, Outcome, Text};

/// The unit a caret key Verbatim knows moves by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Unit {
    /// A character: Left Arrow, Right Arrow, Home, End.
    Character,
    /// A word: Control+Left Arrow, Control+Right Arrow.
    Word,
    /// A line: Up Arrow, Down Arrow.
    Line,
}

/// What a key is, as far as the reading rules care.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum KeyKind {
    /// A typed character, as text.
    Typed(String),
    /// A caret key Verbatim knows, with its unit.
    Caret(Unit),
    /// Enter: it forgets held typing, and its answer is only new output,
    /// never the caret's line ("The caret's line").
    Enter,
    /// A key that forgets held typing: Tab, Escape, Control+C, Control+D
    /// and Control+Break.
    Forget,
    /// Delete, which speaks what it leaves at the caret rather than what
    /// it removed ("The caret's line").
    Delete,
    /// Any other key, answered by what it did (the landing rule, text
    /// gained or lost).
    Other,
}

/// A key as it reached the program.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Key {
    /// What it is.
    pub kind: KeyKind,
    /// When it reached the program, in milliseconds on the caller's clock.
    pub at_ms: u64,
    /// The caller's names for it.
    pub tag: KeyTag,
}

/// The caller's names for a key, given with it and returned with the reads
/// that follow it ([`Step::key`](Step::key)); the rules never read them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KeyTag {
    /// The key's trace.
    pub trace: u64,
    /// The key's number, which orders it among the user's inputs.
    pub number: u64,
}

/// The newest key given before a read ("Keys and their window").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadKey {
    /// Its names.
    pub tag: KeyTag,
    /// Whether its window holds the read: the read's speech is its answer.
    pub answered: bool,
}

/// A stretch of one row's cells in one foreground and background, as the
/// read program's colours give it ("Colours").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColourRun {
    /// Its first column, in cells.
    pub column: usize,
    /// Its length, in cells.
    pub length: usize,
    /// Its foreground, `0x00BBGGRR`.
    pub foreground: u32,
    /// Its background, `0x00BBGGRR`.
    pub background: u32,
}

/// Why a line is not spoken now, each the silence of a rule ("Reading rules").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A volatile row, held until it settles ("Volatile rows").
    Volatile,
    /// A growing line's unfinished last word, held until the line grows
    /// past it, the cursor leaves it, or the quiet period passes ("Growing lines").
    UnfinishedWord,
    /// A row a key changed away from the caret, held until the keys pause
    /// ("Rows the keys own").
    HeldForKeys,
    /// A spinner's symbol replaced alone ("Changed rows").
    Spinner,
    /// A row that only lost text ("Changed rows").
    LostText,
    /// A row erased and written back within the time a gone row lingers:
    /// text heard before, silent wherever it comes back ("Lingering"; a
    /// limit, "Limits").
    WrittenBack,
}

/// A line withheld, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Withheld {
    /// The row the line starts on.
    pub row: usize,
    /// Why.
    pub reason: Reason,
}

/// Something to say. Rows are rows of the memory's last read
/// ([`TerminalMemory::rows`](crate::terminal_rows::TerminalMemory::rows)), counted from its first row, each the first
/// row of the line spoken of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Speech {
    /// A line of new output, whole ("New text").
    Line {
        /// The line's first row.
        row: usize,
        /// Its text, sharing the read's string: a caller that keeps it,
        /// rather than only counting it, makes a string of it.
        text: Text,
    },
    /// What a growing line gained ("Growing lines").
    Growth {
        /// The line's first row.
        row: usize,
        /// The text gained.
        text: String,
    },
    /// A redrawn row's change, by the changed-word rule ("Changed rows").
    Changed {
        /// The line's first row.
        row: usize,
        /// The line from the word that changed.
        text: String,
    },
    /// A held line that the rotation carried above the read before it was
    /// spoken: what it held, as it was last read, spoken before the read's
    /// other output.
    Held {
        /// The held text: a growing line's unfinished word, or a volatile
        /// row from the word that changed.
        text: String,
    },
    /// A lost read ("A lost read"): the lines that follow went by while the
    /// reading lost track, and Core counts those it skips as this says.
    LostRead(Lost),
    /// Typed characters the terminal showed ("Typing echo").
    Echo {
        /// The caret's line's first row.
        row: usize,
        /// The characters shown.
        text: String,
    },
    /// A key's answer on the caret's line: the key's unit for a caret key
    /// Verbatim knows, or the landing rule's for any other ("The caret's line").
    Caret {
        /// The caret's line's first row.
        row: usize,
        /// The unit spoken.
        unit: Unit,
        /// The text at the caret in that unit; empty past the line's end.
        text: String,
    },
    /// Text the caret's line gained that the user did not type ("Keys and their window").
    Gained {
        /// The caret's line's first row.
        row: usize,
        /// The text gained.
        text: String,
    },
    /// Text the caret's line lost next to the caret ("Keys and their window").
    Lost {
        /// The caret's line's first row.
        row: usize,
        /// The text lost.
        text: String,
    },
    /// A row away from the caret that gained text or emphasis within a
    /// key's window: the key's answer, whole ("Rows the keys own").
    Answer {
        /// The line's first row.
        row: usize,
        /// Its text.
        text: String,
    },
    /// A suggestion after the caret in other colours ("Suggestions").
    Suggestion {
        /// The caret's line's first row.
        row: usize,
        /// The suggested text.
        text: String,
    },
}

/// What the reader made of one input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// What to say, in order.
    pub speech: Vec<Speech>,
    /// The new lines not spoken, and why.
    pub withheld: Vec<Withheld>,
    /// When to call [`TerminalReader::timer`](super::TerminalReader::timer), in milliseconds on the
    /// caller's clock; `None` when nothing waits for the quiet period.
    pub timer: Option<u64>,
    /// Read again from the same start as a count read, which counts the
    /// rows above it, and give that read instead ("A lost read"); nothing
    /// changed, and only the outcome's shape (the screen's width and
    /// height) is set.
    pub count_read: bool,
    /// Read again from a screen above the screen, the screen counted up
    /// from the document's end by the outcome's height, with no start, and
    /// give that read instead: a first read with no rows above its screen
    /// ([`crate::terminal_rows::Outcome::history_block`]); nothing changed,
    /// and only the outcome's shape is set.
    pub history_block: bool,
    /// The alignment of the read, for a read.
    pub outcome: Option<Outcome>,
    /// Whether the review position follows the caret to where this read
    /// found it: with "review follows caret" on, the focused terminal's
    /// caret is not on the row and column the last read left it, or the
    /// alignment could not carry that caret, unless a resize left it at
    /// the same column along its line, as NVDA moves its review position
    /// at each caret event of the focus (rule 24, "The review anchor").
    /// Core keeps the review position and places it.
    pub followed: bool,
}
