//! The reading rules of a terminal (`books/dev/src/explanation/design/terminal-model.md`,
//! "Reading rules"), on top of the row memory and its alignment
//! ([`crate::terminal_rows`]): what each row is, new output with growing
//! lines, redrawn and volatile rows, spinners, keys and their window, typed
//! characters, the review cursor following the caret, rows away from the
//! caret that keys change, colours, the alternate screen, resizing, focus,
//! padding and floods.
//!
//! [`TerminalReader`] is a state machine with no clock and no thread of its
//! own: every input carries its time, and every input answers with a
//! [`Step`], the speech it gives, the lines it withholds and why, and when
//! the quiet-period timer should next fire. The caller reads the terminal,
//! passes keys as they reach the program, and calls [`TerminalReader::timer`]
//! when the timer it asked for comes due.

use crate::terminal_rows::{
    LingerId, Lost, NewRow, OldRow, Outcome, Read, Row, TerminalMemory, Text,
};
use std::borrow::Cow;

use crate::{Segmenter, WordRules, graphemes, is_space, squeezed};

pub use crate::terminal_rows::LINGERING_MS;

/// A key's window ("Keys and their window"): the reads that begin within this many
/// milliseconds after a key reached the program can carry its effects;
/// a change found later is output.
pub const KEY_WINDOW_MS: u64 = 300;

/// The end of the window of a key that reached the program at `key_ms`:
/// the one place the window's length is judged.
fn window_end(key_ms: u64) -> u64 {
    key_ms.saturating_add(KEY_WINDOW_MS)
}

/// A typed character not shown within this many milliseconds of reaching
/// the program is dropped unspoken ("Keys and their window"), judged at the next read.
pub const TYPED_LIMIT_MS: u64 = 300;

/// A redrawn row that changed twice within this many milliseconds, other
/// than as a key's answer, is volatile ("Volatile rows"), judged at each read.
pub const VOLATILE_MS: u64 = 2000;

/// A row that changed with no key within this many milliseconds before
/// the first of the keys is the program's, not theirs ("Keys and their
/// window").
pub const UNPROMPTED_MS: u64 = 2000;

/// The shortest quiet period ("Every time limit").
const QUIET_MS: u64 = 1000;

/// The quiet period after changes `interval_ms` apart ("Every time limit"): 1
/// second, or 1.5 times the interval between the last two changes when that
/// is longer.
#[must_use]
pub fn quiet_period(interval_ms: Option<u64>) -> u64 {
    interval_ms.map_or(QUIET_MS, |interval| {
        QUIET_MS.max(interval.saturating_mul(3) / 2)
    })
}

/// When the keys' pause ends after a key reaching the program at `at_ms`,
/// `interval_ms` after the key before it: the quiet period after that key
/// ("Rows the keys own").
fn pause_end(at_ms: u64, interval_ms: Option<u64>) -> u64 {
    at_ms.saturating_add(quiet_period(interval_ms))
}

/// The reader's settings. Floods are Core's to split ("Core's flood
/// policy"), so the lines a flood speaks are not among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Settings {
    /// "Report new output": with it off, no output is spoken, and the whole
    /// document is never asked for ("The read"); keys are still answered.
    pub report_new_output: bool,
    /// "Review follows caret" ("The review anchor and following").
    pub review_follows_caret: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            report_new_output: true,
            review_follows_caret: true,
        }
    }
}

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
/// that follow it ([`Step::key`]); the rules never read them.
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
/// ([`TerminalMemory::rows`]), counted from its first row, each the first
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
    /// When to call [`TerminalReader::timer`], in milliseconds on the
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

/// A read's colours by row, each row's when the read took them.
type RowColours<'a> = Option<&'a [Option<&'a Vec<ColourRun>>]>;

/// What a line waits for, besides a volatile row's settling.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
enum Wait {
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
enum Hold {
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
    fn wait(&self) -> Option<&Wait> {
        match self {
            Self::Steady(wait) | Self::Volatile(wait) => Some(wait),
            Self::Settling { .. } => None,
        }
    }

    /// The hold waiting for `wait` instead, as volatile as it was.
    fn with_wait(&self, wait: Wait) -> Self {
        match self {
            Self::Steady(_) => Self::Steady(wait),
            Self::Settling { .. } | Self::Volatile(_) => Self::Volatile(wait),
        }
    }

    fn is_volatile(&self) -> bool {
        !matches!(self, Self::Steady(_))
    }

    /// Whether it waits for anything.
    fn holds(&self) -> bool {
        self.wait() != Some(&Wait::Nothing)
    }

    fn holds_word(&self) -> bool {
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
    fn drop_word(&mut self) {
        if self.holds_word() {
            *self = self.with_wait(Wait::Nothing);
        }
    }

    /// The text held for colours, no longer held.
    fn take_colours(&mut self) -> Option<String> {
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
struct Change {
    at_ms: u64,
    read: u64,
}

/// What a hold says when it is released ([`TerminalReader::held`]).
enum Released {
    Growth(String),
    Changed(String),
    Gained(String),
}

impl Released {
    /// It spoken of the line at `row`.
    fn at(self, row: usize) -> Speech {
        match self {
            Self::Growth(text) => Speech::Growth { row, text },
            Self::Changed(text) => Speech::Changed { row, text },
            Self::Gained(text) => Speech::Gained { row, text },
        }
    }

    fn into_text(self) -> String {
        match self {
            Self::Growth(text) | Self::Changed(text) | Self::Gained(text) => text,
        }
    }
}

/// A line's history ("The memory"), kept on its first row, or on the
/// first row kept of it once the rows above are trimmed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct LineState {
    /// Its text as last read, shared with the memory's row when it is one
    /// row read whole.
    text: Text,
    /// What the user was last told of it, or knew of it when it was read
    /// silently: a growing line's spoken start while its word is held.
    /// Usually the same text as `text`, shared.
    said: Text,
    /// Whether it is volatile, and what it waits for.
    hold: Hold,
    /// Its last change the rules of output found, other than as a key's
    /// answer, which the next judges volatility by.
    changed: Option<Change>,
    /// When it last changed outside a key's window.
    unprompted_ms: Option<u64>,
    /// When it last grew, which the next growth's quiet period follows.
    grew_ms: Option<u64>,
    /// Whether a key changed it since it appeared: it holds input.
    input: bool,
    /// How much of `text`, in bytes, is above the read, or above the
    /// rows kept once they are trimmed: the start of a line the first row
    /// continues. Speech quotes only the rest.
    cut: usize,
}

impl LineState {
    fn read(text: &Text) -> Self {
        Self {
            text: text.clone(),
            said: text.clone(),
            ..Self::default()
        }
    }

    /// When what it waits for is due, given the keys' last two times.
    fn due(&self, keys: Option<(u64, Option<u64>)>) -> Option<u64> {
        self.hold.due(keys)
    }

    /// Holds nothing, not volatile, and all of it heard.
    fn settle(&mut self) {
        self.hold = Hold::default();
        self.said.clone_from(&self.text);
    }
}

/// A row's history beyond the memory's: its colours, and its line's when it
/// starts one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct RowState {
    hash: u64,
    /// The memory's row's text, shared.
    text: Text,
    colours: Option<Vec<ColourRun>>,
    line: Option<Box<LineState>>,
    /// The first row of its line, an index of the screen's rows.
    start: usize,
}

/// The caret as a read left it, its rows counted from the read's first.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Caret {
    /// Its row.
    row: usize,
    /// The first row of its line, or the first row kept of it.
    line: usize,
    /// Its line's text.
    text: String,
    /// Its place in the line, in characters.
    column: usize,
    /// Its line's text as the typing shows it: a suggestion after the
    /// caret blanked ("Suggestions").
    shown: String,
    /// Where the next character typed goes, in characters: the caret, but
    /// for a caret held on the last cell of a row the typing filled, its
    /// wrap pending, which the next character follows ("Typing echo").
    typing: usize,
}

/// The reader's view of one read: its rows from `skipped` on, the rows
/// the memory keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Screen {
    rows: Vec<RowState>,
    caret: Option<Caret>,
    /// The screen's first row, an index of `rows`: rows above it are in
    /// the history, where no program redraws them.
    top: usize,
    /// How many of the read's rows lie above `rows`, trimmed with the
    /// memory's.
    skipped: usize,
}

impl Screen {
    /// The read's row `row`, when it is kept.
    fn row(&self, row: usize) -> Option<&RowState> {
        self.rows.get(row.checked_sub(self.skipped)?)
    }

    /// The first row of the line holding the read's row `row`, counted from
    /// the read's first row, when it is kept.
    fn start(&self, row: usize) -> Option<usize> {
        Some(self.row(row)?.start.saturating_add(self.skipped))
    }

    /// Drops the first `dropped` rows, as the memory trimmed them: a line
    /// that starts above the first row kept keeps its history on that row,
    /// the text above it as its cut.
    fn trim(&mut self, dropped: usize) {
        if dropped == 0 || dropped >= self.rows.len() {
            return;
        }
        let kept = self.rows.split_off(dropped);
        let gone = std::mem::replace(&mut self.rows, kept);
        if let Some(first) = self.rows.first_mut() {
            // The rows gone of the first kept row's line, from its start:
            // none when it starts at that row.
            let mut line_rows = gone.into_iter().skip(first.start);
            if let Some(head) = line_rows.next() {
                let above = line_rows
                    .map(|row| row.text.len())
                    .fold(head.text.len(), usize::saturating_add);
                if let Some(mut line) = head.line {
                    line.cut = line.cut.saturating_add(above).min(line.text.len());
                    first.line = Some(line);
                }
            }
        }
        for row in &mut self.rows {
            row.start = row.start.saturating_sub(dropped);
        }
        self.top = self.top.saturating_sub(dropped);
        self.skipped = self.skipped.saturating_add(dropped);
        if let Some(caret) = &mut self.caret {
            caret.line = caret.line.max(self.skipped);
        }
    }
}

/// The newest key given: when it reached the program, the interval before
/// it, and its names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct NewestKey {
    at_ms: u64,
    interval_ms: Option<u64>,
    tag: KeyTag,
}

/// The keys' window ("Keys and their window"), the one record of the keys
/// given.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
enum KeyWindow {
    /// No window open: before any key, once a read past the window's end
    /// closed it, or after the focus arrived or left. The newest key stays
    /// for the keys' pause and the next key's interval, but goes with the
    /// focus when it leaves.
    Closed { newest: Option<NewestKey> },
    /// Keys within each other's windows, which end [`KEY_WINDOW_MS`] after
    /// the newest: a read or a key past the end closes it, and until then
    /// whether it holds a time is judged by its end.
    Open { newest: NewestKey, keys: Keys },
}

impl KeyWindow {
    fn newest(&self) -> Option<&NewestKey> {
        match self {
            Self::Closed { newest } => newest.as_ref(),
            Self::Open { newest, .. } => Some(newest),
        }
    }

    /// The keys of the window open, whether or not it has ended yet.
    fn open(&self) -> Option<&Keys> {
        match self {
            Self::Closed { .. } => None,
            Self::Open { keys, .. } => Some(keys),
        }
    }

    fn open_mut(&mut self) -> Option<&mut Keys> {
        match self {
            Self::Closed { .. } => None,
            Self::Open { keys, .. } => Some(keys),
        }
    }

    /// Whether the window is open and holds `at_ms`, from the newest key
    /// to its end.
    fn holds(&self, at_ms: u64) -> bool {
        match self {
            Self::Closed { .. } => false,
            Self::Open { newest, .. } => at_ms >= newest.at_ms && at_ms <= window_end(newest.at_ms),
        }
    }

    /// Closes the window, keeping the newest key.
    fn close(&mut self) {
        *self = Self::Closed {
            newest: self.newest().copied(),
        };
    }

    /// The newest key's time and the interval before it, which a hold
    /// waiting for the keys' pause is due by.
    fn times(&self) -> Option<(u64, Option<u64>)> {
        self.newest()
            .map(|newest| (newest.at_ms, newest.interval_ms))
    }
}

/// The keys of an open window.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Keys {
    /// When the first reached the program.
    first_ms: u64,
    /// The keys, oldest first.
    kinds: Vec<KeyKind>,
    /// The caret's line before them or, since the last caret key joined,
    /// the caret the last read left, mapped through each read: a caret back there, on
    /// its line unchanged, is where the keys left it, whatever the program
    /// did with its cursor as it drew in between ("Keys and their window").
    origin: Option<Caret>,
    /// Typing not yet shown, with when each reached the program.
    typed: Vec<(String, u64)>,
}

/// Who owns a change a read found ("Keys and their window").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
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
enum Move {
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
    fn of(caret: Option<&Caret>, before: Option<&Caret>, outcome: &Outcome, rows: &[Row]) -> Self {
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
struct CaretAnswer {
    /// The caret's line, when the step spoke of it or found it the keys';
    /// its change is then not output.
    line: Option<usize>,
    /// From a read without colours, the text after the caret that was not
    /// typed, which waits for a read with them ("Colours").
    held: Option<String>,
}

/// The reading rules for one terminal ("Reading rules").
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TerminalReader {
    memory: TerminalMemory,
    settings: Settings,
    /// Stateless, so made afresh when a reader is restored.
    #[cfg_attr(feature = "serde", serde(skip))]
    segmenter: Segmenter,
    screen: Screen,
    /// The line state of each row the memory keeps lingering, by the
    /// number it gave the row ([`LingerId`]): which rows linger, for how
    /// long and which came back are the memory's alone.
    lingering: Vec<(LingerId, Box<LineState>)>,
    keys: KeyWindow,
    focused: bool,
    /// The next read speaks nothing: the first, or the first after the
    /// focus arrived.
    fresh: bool,
    reads: u64,
    suggestion: Option<String>,
}

impl TerminalReader {
    /// A reader with `settings`, before the terminal's first read. It
    /// starts with the focus.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            memory: TerminalMemory::new(),
            settings,
            segmenter: Segmenter::new(),
            screen: Screen::default(),
            lingering: Vec::new(),
            keys: KeyWindow::Closed { newest: None },
            focused: true,
            fresh: true,
            reads: 0,
            suggestion: None,
        }
    }

    /// The row memory, for the review commands.
    #[must_use]
    pub fn memory(&self) -> &TerminalMemory {
        &self.memory
    }

    /// The row memory, for the review commands to move the review
    /// position and set marks.
    pub fn memory_mut(&mut self) -> &mut TerminalMemory {
        &mut self.memory
    }

    /// Whether the caret's line, as the last read left it, holds input: a
    /// key changed it since it appeared. Enter on such a line sets a
    /// command mark ("Features and settings").
    #[must_use]
    pub fn caret_line_input(&self) -> bool {
        let screen = &self.screen;
        screen
            .caret
            .as_ref()
            .and_then(|caret| caret.line.checked_sub(screen.skipped))
            .and_then(|index| screen.rows.get(index))
            .and_then(|row| row.line.as_ref())
            .is_some_and(|line| line.input)
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Changes the settings. Turning "report new output" off drops what
    /// output held.
    pub fn set_settings(&mut self, settings: Settings) -> Step {
        self.settings = settings;
        if !settings.report_new_output {
            self.drop_holds();
        }
        self.idle()
    }

    /// The focus arrived at the terminal ("The focus"): the next read
    /// speaks nothing and puts the review cursor at the caret.
    pub fn focus(&mut self) -> Step {
        self.focused = true;
        self.fresh = true;
        self.keys.close();
        self.drop_holds();
        self.idle()
    }

    /// The focus left the terminal: output written meanwhile is not heard
    /// on return ("The focus").
    pub fn blur(&mut self) -> Step {
        self.focused = false;
        // The keys go with the focus, the newest too.
        self.keys = KeyWindow::Closed { newest: None };
        self.drop_holds();
        self.idle()
    }

    /// A key reached the program.
    pub fn key(&mut self, key: Key) -> Step {
        let newest = NewestKey {
            at_ms: key.at_ms,
            interval_ms: self.interval_before(key.at_ms),
            tag: key.tag,
        };
        let keys = match std::mem::replace(&mut self.keys, KeyWindow::Closed { newest: None }) {
            KeyWindow::Open {
                newest: last,
                mut keys,
            } if key.at_ms <= window_end(last.at_ms) => {
                // A caret key starts from the caret the last read left, as
                // NVDA reads after each caret key on its own ("Keys and
                // their window"); any other key joining the window starts
                // where the first did, so a program's cursor parked back
                // after its redraw stays silent.
                if matches!(key.kind, KeyKind::Caret(_)) {
                    keys.origin.clone_from(&self.screen.caret);
                }
                keys
            }
            KeyWindow::Open { .. } | KeyWindow::Closed { .. } => Keys {
                first_ms: key.at_ms,
                kinds: Vec::new(),
                origin: self.screen.caret.clone(),
                typed: Vec::new(),
            },
        };
        self.keys = KeyWindow::Open { newest, keys };
        if let Some(keys) = self.keys.open_mut() {
            match &key.kind {
                KeyKind::Typed(text) => keys.typed.push((text.clone(), key.at_ms)),
                KeyKind::Enter | KeyKind::Forget => keys.typed.clear(),
                KeyKind::Caret(_) | KeyKind::Delete | KeyKind::Other => {}
            }
            keys.kinds.push(key.kind);
        }
        self.idle()
    }

    /// The newest key given before a read taken at `at_ms`, the last read
    /// given: its names, and whether its window holds the read, so that the
    /// read's speech is its answer ("Keys and their window").
    #[must_use]
    pub fn read_key(&self, at_ms: u64) -> Option<ReadKey> {
        self.keys.newest().map(|newest| ReadKey {
            tag: newest.tag,
            answered: at_ms >= newest.at_ms && at_ms <= window_end(newest.at_ms),
        })
    }

    /// When the newest key given reached the program.
    fn newest_key_ms(&self) -> Option<u64> {
        self.keys.newest().map(|newest| newest.at_ms)
    }

    /// The interval before a key reaching the program at `at_ms`, from the
    /// newest key given before it.
    fn interval_before(&self, at_ms: u64) -> Option<u64> {
        self.keys
            .newest()
            .map(|newest| at_ms.saturating_sub(newest.at_ms))
    }

    /// When the keys' pause ends after a key reaching the program at
    /// `at_ms`, given next ([`pause_end`]), with no upper bound.
    #[must_use]
    pub fn keys_pause_end(&self, at_ms: u64) -> u64 {
        pause_end(at_ms, self.interval_before(at_ms))
    }

    /// The window of the newest key: of `pending_ms`, a key the caller holds
    /// for a later read and so newer than any given, or else of the newest
    /// key given, from its time to its window's end.
    #[must_use]
    pub fn key_window(&self, pending_ms: Option<u64>) -> Option<std::ops::RangeInclusive<u64>> {
        pending_ms
            .or_else(|| self.newest_key_ms())
            .map(|key_ms| key_ms..=window_end(key_ms))
    }

    /// The timer came due at `now_ms`: what waited for the quiet period
    /// and has had it is spoken.
    pub fn timer(&mut self, now_ms: u64) -> Step {
        let mut step = Step::default();
        self.release(now_ms, &mut step.speech);
        step.timer = self.due();
        step
    }

    /// A step with nothing to say, and the timer as it now stands.
    fn idle(&self) -> Step {
        Step {
            timer: self.due(),
            ..Step::default()
        }
    }

    fn drop_holds(&mut self) {
        for row in &mut self.screen.rows {
            if let Some(line) = &mut row.line {
                line.settle();
            }
        }
    }

    /// Who owns a change a read taken at `now` found in a line with
    /// `state` ("Keys and their window"): the keys, when the read lies
    /// within 300 milliseconds after the latest of them and the line did
    /// not change with no key in the 2 seconds before the first of them;
    /// the program otherwise. With no line, whose the read's time makes it.
    fn owner(&self, now: u64, state: Option<&LineState>) -> Owner {
        let Some(keys) = self.keys.open() else {
            return Owner::Program;
        };
        let window = self.keys.holds(now);
        let unprompted = state
            .and_then(|state| state.unprompted_ms)
            .is_some_and(|at| at >= keys.first_ms.saturating_sub(UNPROMPTED_MS));
        if window && !unprompted {
            Owner::Keys
        } else {
            Owner::Program
        }
    }

    /// When the earliest hold is due: when to call [`TerminalReader::timer`],
    /// as each [`Step`] says, for a caller that asks rather than keeps it.
    /// It looks at every row's line.
    #[must_use]
    pub fn due(&self) -> Option<u64> {
        self.screen
            .rows
            .iter()
            .filter_map(|row| row.line.as_ref()?.due(self.keys.times()))
            .min()
    }

    /// Speaks every hold due at `now`, and every hold on a line that has
    /// scrolled above the screen, where no program redraws it and the next
    /// read does not reach: a volatile row or a row the keys changed by the
    /// changed-word rule against what it last said, a growing line's held
    /// word as growth.
    fn release(&mut self, now: u64, speech: &mut Vec<Speech>) {
        let keys = self.keys.times();
        let (top, skipped) = (self.screen.top, self.screen.skipped);
        for index in 0..self.screen.rows.len() {
            let Some(line) = self
                .screen
                .rows
                .get(index)
                .and_then(|row| row.line.as_ref())
            else {
                continue;
            };
            let Some(due) = line.due(keys) else {
                continue;
            };
            let end = (index.saturating_add(1)..self.screen.rows.len())
                .find(|&row| self.screen.rows.get(row).map(|row| row.start) != Some(index))
                .unwrap_or(self.screen.rows.len());
            if due > now && end > top {
                continue;
            }
            if let Some(released) = self.held(line) {
                speech.push(released.at(index.saturating_add(skipped)));
            }
            if let Some(line) = self
                .screen
                .rows
                .get_mut(index)
                .and_then(|row| row.line.as_mut())
            {
                line.settle();
            }
        }
    }

    /// What `line`'s hold says when it is released, at the timer, above
    /// the screen, as the caret leaves its word, or carried above the read:
    /// a growing line's unfinished word as growth; a settling row or a row
    /// the keys changed by the changed-word rule against what it last said;
    /// text held for colours as gained. `None` when it holds nothing or
    /// there is nothing to say.
    fn held(&self, line: &LineState) -> Option<Released> {
        let text = &line.text;
        // The text from a part of it, never from above the cut.
        let below = text.after(line.cut);
        let from = |part: &str| below_cut(part, &below).to_owned();
        match line.hold.wait() {
            Some(Wait::Nothing) => None,
            Some(Wait::Word { .. }) => {
                let rest = text
                    .strip_prefix(&*line.said)
                    .filter(|rest| !rest.is_empty())?;
                Some(Released::Growth(from(rest)))
            }
            None | Some(Wait::Keys) => Some(Released::Changed(from(
                self.changed_start(&line.said, text)?,
            ))),
            Some(Wait::Colours(after)) => Some(Released::Gained(after.clone())),
        }
    }

    /// Where the changed-word rule speaks `new` from ("Changed rows"): the
    /// rest of `new` from the start of the word where it first differs
    /// from `before`, by whole graphemes; `None` when they are the same
    /// or it only lost text at its end.
    fn changed_start<'a>(&self, before: &str, new: &'a str) -> Option<&'a str> {
        if before == new {
            return None;
        }
        self.word_start(new, changed_from(before, new))
    }

    /// The rest of `new` from the start of the word holding the first
    /// character of `first`, the rest of `new` where it first differs from
    /// what it is compared with ("Changed rows"); `None` when that is its
    /// end.
    fn word_start<'a>(&self, new: &'a str, first: &'a str) -> Option<&'a str> {
        if first.is_empty() {
            return None;
        }
        // The words follow one another from the text's start and cover it
        // whole, so each is the next of its length of the rest of the text.
        let mut rest = new;
        for word in self.segmenter.words(new, WordRules::for_text(new, None)) {
            let (_, after) = rest.split_at(rest.floor_char_boundary(word.len()));
            if after.len() < first.len() {
                return Some(rest);
            }
            rest = after;
        }
        Some(first)
    }

    /// One read of the terminal, with whether it waited for the speech
    /// queue, and the screen's colour runs, row by row from the screen's
    /// top to the document's end, when the read took them (every read in a
    /// key's window, but one taken before Core's request for them came).
    pub fn read(&mut self, read: &Read, waited: bool, colours: Option<&[Vec<ColourRun>]>) -> Step {
        // The memory is taken out while the read is handled, so its rows are
        // read in place rather than copied.
        let mut memory = std::mem::take(&mut self.memory);
        let step = self.handle(&mut memory, read, waited, colours);
        self.memory = memory;
        step
    }

    /// One read, against `memory`, as [`TerminalReader::read`].
    #[expect(
        clippy::too_many_lines,
        reason = "one read's rules in the design's order, each a short step"
    )]
    fn handle(
        &mut self,
        memory: &mut TerminalMemory,
        read: &Read,
        waited: bool,
        colours: Option<&[Vec<ColourRun>]>,
    ) -> Step {
        let now = read.at_ms;
        // The screen's shape as the last read the memory took found it,
        // `(0, 0)` before the first. A lost read with output unreported,
        // whose memory starts again, never changes it, since a changed
        // shape starts the memory again first ("Starting again").
        let shape = (memory.width(), memory.height());
        let mut outcome = memory.read(read, self.settings.report_new_output);
        if outcome.history_block {
            return Step {
                history_block: true,
                timer: self.due(),
                outcome: Some(outcome),
                ..Step::default()
            };
        }
        if outcome.blank {
            // A read whose screen shows no text changes nothing ("A read with
            // no text").
            return Step {
                timer: self.due(),
                outcome: Some(outcome),
                ..Step::default()
            };
        }
        if outcome.count_read {
            if self.settings.report_new_output {
                return Step {
                    count_read: true,
                    timer: self.due(),
                    outcome: Some(outcome),
                    ..Step::default()
                };
            }
            // With nothing reported nothing waits, so a lost read asks
            // nothing: the memory starts again from it ("The read").
            self.screen = Screen::default();
            outcome = memory.restart(read);
        }
        self.reads = self.reads.saturating_add(1);
        let previous = std::mem::take(&mut self.screen);
        // The memory alone decides which rows linger, for how long, and
        // which came back ("Lingering"): the line states kept follow it, a
        // row taken back by this read until its line takes the state.
        let still_lingering = memory.lingering_ids();
        self.lingering.retain(|(id, _)| {
            still_lingering.contains(id) || outcome.returned.iter().any(|&(_, back)| back == *id)
        });
        for &(from, id) in &outcome.lingered {
            if let Some(line) = previous.row(from).and_then(|row| row.line.clone()) {
                self.lingering.push((id, line));
            }
        }
        // The read's rows, all of them until the read is handled.
        let rows: &[Row] = memory.rows().kept();
        // A line above the rows kept once the read is handled, holding
        // nothing, needs no history beyond this read.
        let keep_from = memory.first_kept();
        let mut screen = Screen {
            // The outcome has a kind for each of the read's rows.
            rows: outcome
                .rows
                .iter()
                .zip(rows)
                .map(|(kind, row)| RowState {
                    hash: row.hash,
                    text: row.text.clone(),
                    colours: match kind {
                        NewRow::Kept { from, .. }
                        | NewRow::Grown { from }
                        | NewRow::Rewritten { from, .. } => {
                            previous.row(*from).and_then(|row| row.colours.clone())
                        }
                        NewRow::New | NewRow::Returned { .. } | NewRow::Shown => None,
                    },
                    line: None,
                    start: 0,
                })
                .collect(),
            caret: None,
            top: rows.len().saturating_sub(outcome.height),
            skipped: 0,
        };
        for line in &outcome.lines {
            for row in line.rows.clone() {
                if let Some(row) = screen.rows.get_mut(row) {
                    row.start = line.rows.start;
                }
            }
        }
        let mut caret = outcome.caret.and_then(|row| {
            let line = outcome.lines.iter().find(|line| line.rows.contains(&row))?;
            // The line's rows above the caret's, `row` being one of its.
            let before: usize = rows
                .iter()
                .take(row)
                .skip(line.rows.start)
                .map(|row| row.text.chars().count())
                .sum();
            let text = line.text.to_string();
            // Without a suggestion after the caret, which is not the line's
            // text ("Suggestions").
            let shown = self
                .suggestion
                .as_ref()
                .and_then(|suggested| text.strip_suffix(suggested.as_str()))
                .map_or_else(|| text.clone(), |shown| shown.trim_end().to_owned());
            let column = before.saturating_add(read.caret_column);
            Some(Caret {
                row,
                line: line.rows.start,
                text,
                column,
                shown,
                typing: column,
            })
        });
        let new_colours: Option<Vec<Option<&Vec<ColourRun>>>> = colours.map(|colours| {
            let skip = rows.len().saturating_sub(colours.len());
            (0..rows.len())
                .map(|row| row.checked_sub(skip).and_then(|at| colours.get(at)))
                .collect()
        });
        let resized = shape != (0, 0) && shape != (outcome.width, outcome.height);
        let silent = self.fresh || !self.focused || outcome.first || resized;
        let report = self.settings.report_new_output && !silent;
        let mut step = Step::default();
        // Whether the read lies in the keys' window: its changes are theirs
        // unless a line's own history says otherwise.
        let window = self.owner(now, None) == Owner::Keys;
        // The last read's caret, mapped through the alignment: when the
        // caret's row went but its line's first row stayed, as when a
        // wrapped line is erased, the caret was on that line, at its column.
        let mapped = |caret: &Caret| match (outcome.old.get(caret.row), outcome.old.get(caret.line))
        {
            (Some(OldRow::Kept(to) | OldRow::Rewritten(to)), _)
            | (_, Some(OldRow::Kept(to) | OldRow::Rewritten(to))) => Some(Caret {
                row: *to,
                line: screen.rows.get(*to)?.start,
                ..caret.clone()
            }),
            _ => None,
        };
        let before = previous.caret.as_ref().and_then(mapped);
        if let Some(keys) = self.keys.open_mut() {
            // Typing not shown within its limit is dropped unspoken.
            keys.typed
                .retain(|(_, at)| now <= at.saturating_add(TYPED_LIMIT_MS));
            keys.origin = keys.origin.as_ref().and_then(mapped);
        }
        let movement = Move::of(caret.as_ref(), before.as_ref(), &outcome, rows);
        // Every read in the keys' window has the colours, but one the
        // outpost took before Core's request for them came ("Colours"):
        // that read leaves the emphasis, the suggestion and text after the
        // caret that was not typed to the next read, which has them.
        let window_colours = window && colours.is_some();
        let mut answered: Option<usize> = None;
        // The caret's line's text after the caret held for a read with
        // colours.
        let mut colours_held: Option<String> = None;
        let mut key_speech: Vec<Speech> = Vec::new();
        if window && !silent {
            let answer = self.caret_step(
                (caret.as_mut(), before.as_ref(), movement),
                (rows, new_colours.as_deref()),
                &mut key_speech,
            );
            (answered, colours_held) = (answer.line, answer.held);
        }
        // The review position follows a caret that moved, whatever moved
        // it ("The review anchor"). A caret on the last read's row and
        // column, with no rows moved up and no resize, did not move, even
        // on a blank row, which the alignment pairs with none. Otherwise it
        // moved when it is not where the alignment carried the last read's
        // caret, or when the alignment could not carry it, unless the
        // screen was resized and the caret kept its column along its line.
        let moved = |caret: &Caret| {
            let Some(old) = previous.caret.as_ref() else {
                return true;
            };
            if !resized
                && outcome.rotation == 0
                && (old.row, old.column) == (caret.row, caret.column)
            {
                return false;
            }
            match &before {
                Some(before) => (before.row, before.column) != (caret.row, caret.column),
                None => !resized || old.column != caret.column,
            }
        };
        step.followed =
            self.settings.review_follows_caret && self.focused && caret.as_ref().is_some_and(moved);
        screen.caret.clone_from(&caret);
        // The lines, top to bottom.
        let mut items: Vec<(usize, Speech)> = Vec::new();
        // New lines, each with its text, or none when it is blank.
        let mut fresh_lines: Vec<(usize, Option<Text>)> = Vec::new();
        let mut emphasis_candidates: Vec<usize> = Vec::new();
        let old_caret = previous.caret.clone();
        // The old lines whose history a line of the read carries.
        let mut carried: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        for line in &outcome.lines {
            let start = line.rows.start;
            // The kinds of its rows, the outcome having one for each row.
            let kinds = outcome.rows.iter().take(line.rows.end).skip(start);
            // A line the read's first row continues keeps its start, above
            // the read, from the line its first row was in.
            // A read from the document's start has nothing above it: its
            // first row was split off its line, or the line's start left a
            // full history, and either way it is a line of its own.
            let continued = outcome.continued && start == 0 && !read.at_document_start;
            let cut_text = match (continued, kinds.clone().next()) {
                (
                    true,
                    Some(
                        NewRow::Kept { from, .. }
                        | NewRow::Grown { from }
                        | NewRow::Rewritten { from, .. },
                    ),
                ) => above_read(&previous, *from),
                _ => String::new(),
            };
            let cut = cut_text.len();
            let joined: Text;
            let text: &Text = if cut_text.is_empty() {
                &line.text
            } else {
                joined = Text::from(format!("{cut_text}{}", line.text));
                &joined
            };
            // Whether the line's history is kept once the read is handled
            // ([`put`]), so a line above the rows kept that holds nothing
            // needs none built.
            let kept = line.rows.end > keep_from;
            // The text from a part of it, never from above the cut: the
            // line's own text is all of it below the cut.
            let part = |from: &str| below_cut(from, &line.text).to_owned();
            let first = line
                .rows
                .clone()
                .find(|&row| rows.get(row).is_some_and(|row| !row.is_blank()))
                .unwrap_or(start);
            let first_kind = outcome.rows.get(first);
            // A line's history carries from the old line its first row with
            // text started, or that the read's first row continues; a row
            // split off a line starts a line of its own.
            let base = match first_kind.copied() {
                Some(
                    NewRow::Kept { from, .. }
                    | NewRow::Grown { from }
                    | NewRow::Rewritten { from, .. },
                ) => previous
                    .start(from)
                    .filter(|&old| old == from || (continued && first == start))
                    .and_then(|old| {
                        carried.insert(old);
                        previous.row(old)
                    })
                    .and_then(|row| row.line.as_deref().cloned()),
                // The lingering row the memory took back here, by its number.
                Some(NewRow::Returned { .. }) => outcome
                    .returned
                    .iter()
                    .find(|&&(row, _)| row == first)
                    .and_then(|&(_, id)| {
                        let at = self.lingering.iter().position(|(kept, _)| *kept == id)?;
                        Some(*self.lingering.remove(at).1)
                    }),
                _ => None,
            };
            // A row rewritten alone, away from its neighbours, keeps what it
            // last said and starts its change history afresh ("The
            // alignment").
            let base = match first_kind {
                Some(NewRow::Rewritten { alone: true, .. }) => base.map(|old| LineState {
                    text: old.text,
                    said: old.said,
                    input: old.input,
                    cut: old.cut,
                    ..LineState::default()
                }),
                _ => base,
            };
            // The text of the old line a row split off a line was in.
            let split = match first_kind.copied() {
                Some(NewRow::Kept { from, .. }) if base.is_none() => previous
                    .start(from)
                    .and_then(|old| previous.row(old))
                    .and_then(|row| row.line.as_ref())
                    .map(|line| line.text.clone()),
                _ => None,
            };
            let changed = line.rows.clone().zip(kinds.clone()).any(|(row, kind)| {
                rows.get(row).is_some_and(|row| !row.is_blank())
                    && matches!(
                        kind,
                        NewRow::New | NewRow::Grown { .. } | NewRow::Rewritten { .. }
                    )
            });
            // A line with a lingering row taken back is text heard before
            // ("Lingering"): its silence, when nothing new is in it or it
            // only lost text, is that of text written back.
            let written_back = kinds
                .clone()
                .any(|kind| matches!(kind, NewRow::Returned { .. }));
            let lost_reason = if written_back {
                Reason::WrittenBack
            } else {
                Reason::LostText
            };
            if answered == Some(start) {
                let mut state = base.map_or_else(
                    || LineState::read(text),
                    |mut base| {
                        base.text.clone_from(text);
                        base.said.clone_from(text);
                        base
                    },
                );
                state.input = true;
                state.cut = cut;
                state.hold = state
                    .hold
                    .with_wait(colours_held.take().map_or(Wait::Nothing, Wait::Colours));
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            if line.text.is_empty() {
                if kinds.clone().all(|kind| *kind == NewRow::New) {
                    fresh_lines.push((start, None));
                }
                if kept {
                    put(&mut screen, &line.rows, keep_from, LineState::default());
                }
                continue;
            }
            if silent || !report {
                // Nothing waits, so only a kept line needs its history.
                if kept {
                    let mut state = base.unwrap_or_default();
                    state.cut = cut;
                    state.text.clone_from(text);
                    state.settle();
                    put(&mut screen, &line.rows, keep_from, state);
                }
                continue;
            }
            // A read with colours in the keys' window settles text held for
            // them, whatever the caret step made of the read ("Colours"):
            // gone, it is dropped; still shown in the typing's colours, it
            // is text gained; in other colours, it is a suggestion, spoken
            // as it appears ("Suggestions").
            let mut base = base;
            if window_colours
                && let Some(state) = &mut base
                && let Some(after) = state.hold.take_colours()
                && let Some(new_colours) = &new_colours
                && let Some((before_after, _)) = line.text.rsplit_once(after.as_str())
            {
                let mut column = before_after.chars().count();
                let mut row = start;
                while row.saturating_add(1) < line.rows.end
                    && let Some(width) = rows.get(row).map(|row| row.text.chars().count())
                    && column >= width
                {
                    column = column.saturating_sub(width);
                    row = row.saturating_add(1);
                }
                let held_at = Caret {
                    row,
                    line: row,
                    text: String::new(),
                    column,
                    shown: String::new(),
                    typing: column,
                };
                let row = start;
                key_speech.push(
                    if suggestion(&held_at, rows, new_colours)
                        .is_some_and(|other| other.starts_with(after.as_str()))
                    {
                        Speech::Suggestion { row, text: after }
                    } else {
                        Speech::Gained { row, text: after }
                    },
                );
            }
            let Some(mut state) = base.map(|mut base| {
                base.cut = cut;
                base
            }) else {
                // New output, unless it is the input the shell reprinted
                // ("New text").
                let reprint = caret.as_ref().is_some_and(|caret| caret.line == start)
                    && self.reprinted(text, old_caret.as_ref(), &previous, &outcome, start);
                if reprint {
                    // The input the shell reprinted says nothing; its history
                    // records it as input below.
                } else if changed {
                    fresh_lines.push((start, Some(text.clone())));
                } else if written_back {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: lost_reason,
                    });
                } else if let Some(old) = split.filter(|old| old != text) {
                    // Kept rows split off a line: silent when that line held
                    // their text, spoken as a change otherwise.
                    if Difference::new(&old, text).lost {
                        step.withheld.push(Withheld {
                            row: start,
                            reason: Reason::LostText,
                        });
                    } else {
                        items.push((
                            start,
                            Speech::Changed {
                                row: start,
                                text: line.text.to_string(),
                            },
                        ));
                    }
                }
                // A new line waits for nothing, so only a kept one needs its
                // history: its text, and whether it is the input reprinted.
                if kept {
                    let mut state = LineState::read(text);
                    state.input = reprint;
                    put(&mut screen, &line.rows, keep_from, state);
                }
                continue;
            };
            let old_text = state.text.clone();
            if !changed {
                // Kept rows are silent, wherever they moved; a line that
                // only lost text is silent too, and rows joined into a
                // line no read held speak it.
                if old_text != *text {
                    if Difference::new(&old_text, text).lost {
                        step.withheld.push(Withheld {
                            row: start,
                            reason: lost_reason,
                        });
                        state.hold.drop_word();
                    } else {
                        items.push((
                            start,
                            Speech::Changed {
                                row: start,
                                text: line.text.to_string(),
                            },
                        ));
                        state.said.clone_from(text);
                    }
                    state.text.clone_from(text);
                } else if window_colours && caret.as_ref().is_none_or(|caret| caret.line != start) {
                    emphasis_candidates.push(start);
                }
                // The cursor leaving a growing line speaks its held word.
                if state.hold.holds_word() && caret.as_ref().is_none_or(|caret| caret.line != start)
                {
                    if let Some(released) = self.held(&state) {
                        items.push((start, released.at(start)));
                    }
                    state.said.clone_from(text);
                    state.hold = state.hold.with_wait(Wait::Nothing);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            state.text.clone_from(text);
            if !window {
                state.unprompted_ms = Some(now);
            }
            // Growth is spoken from what was said when the line as last read
            // was all heard, or held back only by its unfinished word; a line
            // that lost text or was held for another reason since is spoken
            // by the changed-word rule below.
            let heard = state.said == old_text || state.hold.holds_word();
            if line.grew_from.is_some() && heard && text.starts_with(&*state.said) {
                // A growing line speaks what it gained, holding back an
                // unfinished last word ("Growing lines").
                let due_ms = now
                    .saturating_add(quiet_period(state.grew_ms.map(|at| now.saturating_sub(at))));
                state.grew_ms = Some(now);
                let unfinished = caret.as_ref().is_some_and(|caret| {
                    caret.line == start
                        && caret.column == text.chars().count()
                        && !text.ends_with(is_space)
                });
                let end = if unfinished {
                    text.rfind(is_space).map_or(0, |at| {
                        let space = text
                            .get(at..)
                            .and_then(|rest| rest.chars().next())
                            .map_or(1, char::len_utf8);
                        at.saturating_add(space)
                    })
                } else {
                    text.len()
                };
                let said = state.said.len();
                // Spaces alone wait with the word after them.
                let end = if text
                    .get(said.min(end)..end)
                    .is_none_or(|gained| gained.trim().is_empty())
                {
                    said.min(end)
                } else {
                    end
                };
                if end > said {
                    let heard = text.prefix(end);
                    items.push((
                        start,
                        Speech::Growth {
                            row: start,
                            text: heard.after(said.max(cut)).to_string(),
                        },
                    ));
                    state.said = if end == text.len() {
                        text.clone()
                    } else {
                        heard
                    };
                }
                if end < text.len() {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: Reason::UnfinishedWord,
                    });
                    state.hold = state.hold.with_wait(Wait::Word { due_ms });
                } else {
                    state.hold = state.hold.with_wait(Wait::Nothing);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            // A redrawn row ("Changed rows"), or a row a key changed away from
            // the caret ("Rows the keys own"), compared once.
            let (difference, changed) = Difference::with_changed(&old_text, text);
            let caret_line = caret.as_ref().is_some_and(|caret| caret.line == start);
            // "Rows the keys own".
            if !caret_line && self.owner(now, Some(&state)) == Owner::Keys {
                if difference.gained {
                    key_speech.push(Speech::Answer {
                        row: start,
                        text: line.text.to_string(),
                    });
                    state.said.clone_from(text);
                    state.hold = state.hold.with_wait(Wait::Nothing);
                } else if difference.lost {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: lost_reason,
                    });
                    state.hold.drop_word();
                } else {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: Reason::HeldForKeys,
                    });
                    state.hold = state.hold.with_wait(Wait::Keys);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            if difference.lost {
                step.withheld.push(Withheld {
                    row: start,
                    reason: lost_reason,
                });
                state.hold.drop_word();
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            if difference.spinner() {
                step.withheld.push(Withheld {
                    row: start,
                    reason: Reason::Spinner,
                });
                if !state.hold.holds() {
                    state.said.clone_from(text);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            let interval = state.changed.map(|change| now.saturating_sub(change.at_ms));
            let volatile = state.hold.is_volatile()
                || interval.is_some_and(|interval| interval <= VOLATILE_MS)
                || (waited
                    && state
                        .changed
                        .is_some_and(|change| change.read == self.reads.saturating_sub(1)));
            state.changed = Some(Change {
                at_ms: now,
                read: self.reads,
            });
            if volatile {
                state.hold = Hold::Settling {
                    due_ms: now.saturating_add(quiet_period(interval)),
                };
                step.withheld.push(Withheld {
                    row: start,
                    reason: Reason::Volatile,
                });
            } else {
                // From where it first differs from what it last said or
                // from its last read, whichever is earlier.
                // The earlier is the longer rest of the text; what it last
                // said, when it is its last read, differs where that does.
                let from_read = (old_text != *text).then_some(changed);
                let from_said = (state.said != old_text && *state.said != **text)
                    .then(|| changed_from(&state.said, text));
                let first = from_read
                    .into_iter()
                    .chain(from_said)
                    .max_by_key(|from| from.len());
                if let Some(at) = first.and_then(|first| self.word_start(text, first)) {
                    items.push((
                        start,
                        Speech::Changed {
                            row: start,
                            text: part(at),
                        },
                    ));
                }
                state.said.clone_from(text);
                state.hold = Hold::default();
            }
            put(&mut screen, &line.rows, keep_from, state);
        }
        // Gained emphasis: a row whose colours changed while its text did
        // not ("Rows the keys own").
        if window_colours
            && !silent
            && let Some(new_colours) = &new_colours
            && let Some(row) = Self::emphasis(&emphasis_candidates, &screen, new_colours)
            && let Some(line) = screen.rows.get_mut(row).and_then(|row| row.line.as_mut())
        {
            key_speech.push(Speech::Answer {
                row,
                text: line.text.to_string(),
            });
            line.said.clone_from(&line.text);
        }
        if let Some(new_colours) = &new_colours {
            for (row, colours) in new_colours.iter().enumerate() {
                if let Some(colours) = colours
                    && let Some(row) = screen.rows.get_mut(row)
                {
                    row.colours = Some((*colours).clone());
                }
            }
        }
        // New output, every line in order, blank ones included, for Core's
        // flood policy, which counts them ("New text"); a blank row is a
        // line only once a row with text is below it. After a lost read,
        // the lines follow its mark, which a read that reports nothing, as
        // the focus's, does not give ("The focus").
        while fresh_lines.last().is_some_and(|(_, text)| text.is_none()) {
            fresh_lines.pop();
        }
        if report && let Some(lost) = outcome.lost {
            items.push((0, Speech::LostRead(lost)));
        }
        items.reserve(fresh_lines.len());
        // A blank line's text, the same empty string for each.
        let blank = Text::default();
        for (row, text) in fresh_lines {
            let text = text.unwrap_or_else(|| blank.clone());
            items.push((row, Speech::Line { row, text }));
        }
        // Mostly in order already: sorted only when they are not, which a
        // stable sort would leave as they are.
        if !items.is_sorted_by_key(|(row, _)| *row) {
            items.sort_by_key(|(row, _)| *row);
        }
        if resized && !outcome.first {
            // Resizing speaks nothing but the caret's line if it changed;
            // the memory finds the review position again ("Starting again").
            if let Some(caret) = &caret
                && old_caret.as_ref().is_none_or(|old| old.text != caret.text)
                && self.focused
            {
                key_speech.push(Speech::Caret {
                    row: caret.line,
                    unit: Unit::Line,
                    text: caret.text.clone(),
                });
            }
        }
        // A held line the rotation carried above the read's start, with no
        // line of the read carrying it, is spoken as it was last read,
        // before the read's output. What an overflow pushed out while held
        // is not heard ("Limits").
        let held: Vec<Speech> = if report {
            previous
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| (index.saturating_add(previous.skipped), row))
                .filter(|&(old, _)| previous.start(old) == Some(old) && !carried.contains(&old))
                .filter(|&(old, _)| {
                    matches!(outcome.old.get(old), Some(OldRow::Above | OldRow::Left))
                })
                .filter_map(|(_, row)| row.line.as_ref())
                .filter_map(|line| self.held(line))
                .map(|released| Speech::Held {
                    text: released.into_text(),
                })
                .collect()
        } else {
            Vec::new()
        };
        self.fresh = false;
        self.screen = screen;
        // The read's speech in the items' own space: the answers to keys
        // and the held lines go before them.
        step.speech = items.into_iter().map(|(_, speech)| speech).collect();
        step.speech.splice(0..0, key_speech.into_iter().chain(held));
        if report {
            self.release(now, &mut step.speech);
        }
        if self
            .keys
            .newest()
            .is_some_and(|newest| now > window_end(newest.at_ms))
        {
            self.keys.close();
        }
        // Of the read, only what "The memory" needs is kept.
        let dropped = memory.trim();
        self.screen.trim(dropped);
        step.timer = self.due();
        step.outcome = Some(outcome);
        step
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the cases of the caret's line rule in order, each short"
    )]
    /// The caret step ("The caret's line"), the one place the keys' kinds
    /// are read: the caret's line when the keys own the read, compared with
    /// the last read's caret `before` by the read's `movement`. The caret
    /// back where the keys started, on its line unchanged, says nothing;
    /// after Enter nothing either, its answer being only new output; on a
    /// new line, the line is output; on another line already there, that
    /// line is spoken, or the unit of a character or word key; along its
    /// line, typing echoed, the key's unit or the landing rule, text gained
    /// or lost, or the line changed some other way. Sets the caret's view
    /// of its line as the typing shows it.
    fn caret_step(
        &mut self,
        (caret, before, movement): (Option<&mut Caret>, Option<&Caret>, Move),
        (rows, colours): (&[Row], RowColours<'_>),
        speech: &mut Vec<Speech>,
    ) -> CaretAnswer {
        let (Some(caret), Some(keys)) = (caret, self.keys.open()) else {
            return CaretAnswer::default();
        };
        // The caret back where the keys found it, on its line unchanged,
        // from another line the last read left it on: the keys moved
        // nothing, and the program's cursor moves while it drew are not
        // spoken. A line the last read showed with other text under the
        // caret changed, and is answered against that read.
        if let Some(origin) = &keys.origin
            && caret.row == origin.row
            && caret.column == origin.typing
            && caret.text == origin.shown
            && before.is_none_or(|before| before.line != caret.line || before.shown == caret.text)
        {
            return CaretAnswer::default();
        }
        // In a terminal Enter's answer is only new output, never the caret's
        // line, as NVDA turns off its new-line announcement in terminals
        // (`docs/parity/terminals.md`, "Typing"): what Enter changed is read
        // as output, and a line the caret moved onto, such as the screen's
        // first row a clear homes it to before it erases, says nothing.
        if keys.kinds.last() == Some(&KeyKind::Enter) {
            return CaretAnswer::default();
        }
        let unit = keys.kinds.iter().rev().find_map(|kind| match kind {
            KeyKind::Caret(unit) => Some(*unit),
            KeyKind::Typed(_)
            | KeyKind::Enter
            | KeyKind::Forget
            | KeyKind::Delete
            | KeyKind::Other => None,
        });
        let line_key = keys.kinds.contains(&KeyKind::Caret(Unit::Line));
        let deleted = keys.kinds.last() == Some(&KeyKind::Delete);
        // A line key with a character typed at once after it: the recalled
        // line's change is spoken once with the character in it, "echo
        // onex", not the whole line ("Keys and their window").
        let typed_after = line_key
            && keys
                .kinds
                .iter()
                .rev()
                .take_while(|kind| **kind != KeyKind::Caret(Unit::Line))
                .any(|kind| matches!(kind, KeyKind::Typed(_)));
        // Everything typed since the keys began, which a suggestion follows.
        let typed_since: String = keys
            .kinds
            .iter()
            .filter_map(|kind| match kind {
                KeyKind::Typed(text) => Some(text.as_str()),
                KeyKind::Caret(_)
                | KeyKind::Enter
                | KeyKind::Forget
                | KeyKind::Delete
                | KeyKind::Other => None,
            })
            .collect();
        // Typing not yet shown.
        let typed: String = keys.typed.iter().map(|(text, _)| text.as_str()).collect();
        // A suggestion after the caret in other colours than the typing; in
        // a read without colours, the last suggestion where it still shows,
        // less what was typed along it ("Colours").
        let suggestion = match colours {
            Some(colours) => suggestion(caret, rows, colours),
            None => self.carried_suggestion(caret, &typed_since),
        };
        // The line as the typing shows it: the suggestion blanked where it
        // is, from the caret, whatever follows it.
        let mut shown = blanked(&caret.text, caret.column, suggestion.as_deref());
        let mut answer = None;
        let mut held = None;
        // Where the next character typed goes: the caret, but for a caret
        // held on the last cell of a row the typing filled, its wrap
        // pending, which the next character follows.
        let mut column = caret.column;
        if matches!(movement, Move::New | Move::RowShown) {
            // A new line at the caret is output (Enter, a new prompt); an
            // empty row appearing where the caret already is says nothing.
            return CaretAnswer::default();
        }
        if !matches!(movement, Move::Still | Move::Along) {
            // The caret ended on another line that was already there: that
            // line is spoken whatever changed on it ("The caret's line").
            if before.is_some() || unit.is_some() {
                let unit = unit.filter(|unit| *unit != Unit::Line && !line_key);
                speech.push(self.unit_at(caret, unit.unwrap_or(Unit::Line)));
                answer = Some(caret.line);
            }
        } else if let Some(before) = before {
            let (mut at, mut compared) = compare(before, &shown, caret.column, &typed);
            // Without colours, text after the caret on its row that was not
            // typed may be a suggestion: when the line with it blanked is
            // the typing or a move, it waits for a read with colours
            // ("Colours").
            if colours.is_none() && !compared.clean() {
                // The caret's line's rows to its row, both of the read.
                let row_end = rows
                    .iter()
                    .take(caret.row.saturating_add(1))
                    .skip(caret.line)
                    .map(|row| row.text.chars().count())
                    .sum();
                if let Some((cut, after)) = cut_after(&shown, caret.column, row_end) {
                    let (cut_at, cut_compared) = compare(before, &cut, caret.column, &typed);
                    if cut_compared.clean() {
                        (shown, at, compared, held) = (cut, cut_at, cut_compared, Some(after));
                        answer = Some(caret.line);
                    }
                }
            }
            column = at;
            match compared {
                Compared::Unchanged => {}
                Compared::Moved => {
                    let text = match unit {
                        Some(unit) => self.unit_at(caret, unit),
                        None => self.landing(caret, before),
                    };
                    speech.push(text);
                    answer = Some(caret.line);
                }
                Compared::Echo { echoed, rest } => {
                    if !echoed.is_empty() {
                        speech.push(Speech::Echo {
                            row: caret.line,
                            text: echoed.clone(),
                        });
                    }
                    if !rest.trim().is_empty() {
                        speech.push(Speech::Gained {
                            row: caret.line,
                            text: rest.trim().to_owned(),
                        });
                    }
                    if let Some(keys) = self.keys.open_mut() {
                        let mut count = echoed.chars().count();
                        keys.typed.retain(|(text, _)| {
                            let take = count >= text.chars().count();
                            if take {
                                count = count.saturating_sub(text.chars().count());
                            }
                            !take
                        });
                    }
                    answer = Some(caret.line);
                }
                Compared::Other(difference) => {
                    // A line changed some other way drops the held typing
                    // and speaks what it shows ("Typing echo").
                    if let Some(keys) = self.keys.open_mut() {
                        keys.typed.clear();
                    }
                    let (prefix, removed, inserted) = (
                        difference.start_chars(),
                        difference.removed(),
                        difference.inserted(),
                    );
                    if line_key && !typed_after {
                        speech.push(self.unit_at(caret, Unit::Line));
                    } else if removed.is_empty() && !inserted.trim().is_empty() {
                        speech.push(Speech::Gained {
                            row: caret.line,
                            text: inserted.trim().to_owned(),
                        });
                    } else if inserted.is_empty()
                        && prefix == caret.column
                        && !removed.trim().is_empty()
                    {
                        // Delete speaks what it leaves at the caret.
                        if deleted {
                            speech.push(self.unit_at(caret, Unit::Character));
                        } else {
                            speech.push(Speech::Lost {
                                row: caret.line,
                                text: removed.trim().to_owned(),
                            });
                        }
                    } else if let Some(changed) = self.changed_start(&before.shown, &shown) {
                        speech.push(Speech::Changed {
                            row: caret.line,
                            text: changed.to_owned(),
                        });
                    }
                    answer = Some(caret.line);
                }
            }
        }
        caret.shown = shown;
        caret.typing = column;
        if let Some(suggested) = suggestion {
            // A suggestion carried through a read without colours is the
            // last one still showing: nothing to say, nothing to keep.
            if colours.is_some() {
                let repeated = self.suggestion.as_ref().is_some_and(|last| {
                    *last == suggested
                        || last.strip_prefix(typed_since.as_str()) == Some(suggested.as_str())
                });
                if !repeated && !suggested.is_empty() {
                    speech.push(Speech::Suggestion {
                        row: caret.line,
                        text: suggested.clone(),
                    });
                }
                self.suggestion = Some(suggested);
            }
            answer = Some(caret.line);
        } else if colours.is_some() {
            self.suggestion = None;
        }
        CaretAnswer { line: answer, held }
    }

    /// The last suggestion as it still shows after the caret in a read
    /// without colours, less what was typed along it: its end that follows
    /// the caret, the rest of it the end of `typed` ("Colours").
    fn carried_suggestion(&self, caret: &Caret, typed: &str) -> Option<String> {
        let last = self.suggestion.as_deref()?;
        let after: String = caret.text.chars().skip(caret.column).collect();
        last.char_indices()
            .map(|(at, _)| at)
            .find(|&at| {
                last.get(..at).is_some_and(|head| typed.ends_with(head))
                    && last.get(at..).is_some_and(|tail| after.starts_with(tail))
            })
            .and_then(|at| last.get(at..))
            .map(str::to_owned)
    }

    /// The caret's line spoken in `unit` at the caret.
    fn unit_at(&self, caret: &Caret, unit: Unit) -> Speech {
        let text = match unit {
            Unit::Line => caret.text.clone(),
            Unit::Character => character_at(&caret.text, caret.column),
            Unit::Word => self.word_at(&caret.text, caret.column),
        };
        Speech::Caret {
            row: caret.line,
            unit,
            text,
        }
    }

    /// The word at character `column` of `text`, or empty past its end.
    fn word_at(&self, text: &str, column: usize) -> String {
        let Some(offset) = byte_offset(text, column) else {
            return String::new();
        };
        self.segmenter
            .word_at(text, offset, WordRules::for_text(text, None))
            .and_then(|word| text.get(word))
            .map_or_default(str::to_owned)
    }

    /// The landing rule ("The caret's line"): one character moved, that
    /// character; the start or end of the line, the character there; the
    /// start or end of a word, the word there; otherwise the character.
    fn landing(&self, caret: &Caret, before: &Caret) -> Speech {
        let length = caret.text.chars().count();
        let column = caret.column;
        let moved = column.abs_diff(before.typing);
        let unit = if moved == 1 || column == 0 || column >= length {
            Unit::Character
        } else {
            let chars: Vec<char> = caret.text.chars().collect();
            let word = |c: char| !is_space(c);
            // Within the line: 0 < column < length.
            let here = chars.get(column).copied().is_some_and(word);
            let before = column
                .checked_sub(1)
                .and_then(|before| chars.get(before))
                .copied()
                .is_some_and(word);
            let at_start = here && !before;
            let at_end = before && !here;
            if at_start || at_end {
                Unit::Word
            } else {
                Unit::Character
            }
        };
        let text = match unit {
            Unit::Word => {
                let chars: Vec<char> = caret.text.chars().collect();
                if chars.get(column).is_some_and(|&c| !is_space(c)) {
                    self.word_at(&caret.text, column)
                } else {
                    self.word_at(&caret.text, column.saturating_sub(1))
                }
            }
            Unit::Character | Unit::Line => character_at(&caret.text, column),
        };
        Speech::Caret {
            row: caret.line,
            unit,
            text,
        }
    }

    /// Whether the new line at the caret, `text` starting at row `start`,
    /// is the shell reprinting the input below new rows ("Reprinted input"): it
    /// equals the caret's line as last read, with any typing since, that
    /// line held input and is still above, and new rows lie between.
    fn reprinted(
        &self,
        text: &str,
        old: Option<&Caret>,
        previous: &Screen,
        outcome: &Outcome,
        start: usize,
    ) -> bool {
        let Some(old) = old else {
            return false;
        };
        let held = previous
            .row(old.line)
            .and_then(|row| row.line.as_ref())
            .is_some_and(|line| line.input);
        let above = match outcome.old.get(old.line) {
            Some(OldRow::Kept(to)) if *to < start => *to,
            _ => return false,
        };
        let between = outcome
            .rows
            .get(above.saturating_add(1)..start)
            .is_some_and(|between| between.contains(&NewRow::New));
        let typed: String = self
            .keys
            .open()
            .map_or_default(|keys| keys.typed.iter().map(|(text, _)| text.as_str()).collect());
        let with_typing = {
            let mut line = old.text.clone();
            line.extend(std::iter::repeat_n(
                ' ',
                old.column.saturating_sub(old.text.chars().count()),
            ));
            let at = byte_offset(&line, old.column).unwrap_or(line.len());
            line.insert_str(at, &typed);
            line.trim_end().to_owned()
        };
        held && between && (text == old.text || text == with_typing)
    }

    /// The row that gained emphasis among `candidates`, lines whose text
    /// did not change ("Rows the keys own"): of those whose colours changed,
    /// or were read for the first time, the one whose colours now differ
    /// from both its neighbours'.
    fn emphasis(
        candidates: &[usize],
        screen: &Screen,
        colours: &[Option<&Vec<ColourRun>>],
    ) -> Option<usize> {
        let now = |row: usize| colours.get(row).copied().flatten();
        let stands_out = |row: usize| {
            let Some(own) = now(row) else {
                return false;
            };
            row > 0
                && now(row.saturating_sub(1)).is_some_and(|above| above != own)
                && now(row.saturating_add(1)).is_some_and(|below| below != own)
        };
        let mut picked = candidates.iter().copied().filter(|&row| {
            now(row).is_some_and(|new| {
                screen
                    .rows
                    .get(row)
                    .is_some_and(|state| state.colours.as_ref().is_none_or(|old| old != new))
            }) && stands_out(row)
        });
        match (picked.next(), picked.next()) {
            (Some(row), None) => Some(row),
            _ => None,
        }
    }
}

/// The start of the line holding row `from` of `previous`, counted from
/// its read's first row, up to that row: the part of a line above a read
/// whose first row continues it.
fn above_read(previous: &Screen, from: usize) -> String {
    let Some(start) = previous.start(from) else {
        return String::new();
    };
    let own: String = (start..from)
        .filter_map(|row| previous.row(row))
        .map(|row| &*row.text)
        .collect();
    let earlier = previous
        .row(start)
        .and_then(|row| row.line.as_ref())
        .and_then(|line| line.text.get(..line.cut))
        .unwrap_or_default();
    format!("{earlier}{own}")
}

/// Puts `state` on the first of `rows`, unless the line is above the rows
/// kept once the read is handled, `keep_from` on, and holds nothing: its
/// history would be dropped unused.
fn put(screen: &mut Screen, rows: &std::ops::Range<usize>, keep_from: usize, state: LineState) {
    if (rows.end > keep_from || state.hold.holds())
        && let Some(row) = screen.rows.get_mut(rows.start)
    {
        row.line = Some(Box::new(state));
    }
}

/// How many graphemes `old` and `new`, each with its graphemes, share at
/// their start, and the bytes they make up.
fn shared_start(
    (old, old_graphemes): (&str, &[std::ops::Range<usize>]),
    (new, new_graphemes): (&str, &[std::ops::Range<usize>]),
) -> (usize, usize) {
    let shared = old_graphemes
        .iter()
        .zip(new_graphemes)
        .take_while(|(a, b)| old.get((*a).clone()) == new.get((*b).clone()))
        .count();
    let start = new_graphemes
        .get(..shared)
        .and_then(<[_]>::last)
        .map_or(0, |last| last.end);
    (shared, start)
}

/// The rest of `new` from where it first differs from `old`, by whole
/// graphemes: empty when it only lost text at its end.
fn changed_from<'a>(old: &str, new: &'a str) -> &'a str {
    let (_, start) = shared_start((old, &graphemes(old)), (new, &graphemes(new)));
    // The end of a grapheme of `new`, so on its character boundary.
    let (_, rest) = new.split_at(new.floor_char_boundary(start));
    rest
}

/// `part`, the rest of a line's text from some place in it, or `below`,
/// the rest of it below its cut, when `part` starts above the cut: a line
/// speaks nothing above the read.
fn below_cut<'a>(part: &'a str, below: &'a str) -> &'a str {
    if part.len() < below.len() {
        part
    } else {
        below
    }
}

/// How a line's text changed from `old` to `new`, computed once for a
/// rewritten line ("Changed rows", "The caret's line"): the start they
/// share, by whole graphemes; the end they share after it; what `old` had
/// between and what `new` has there; and, compared without spaces, whether
/// `new` gained text other than at its end and whether it only lost text.
struct Difference<'a> {
    old: Cow<'a, str>,
    new: Cow<'a, str>,
    /// The characters the two share at their start, by whole graphemes.
    start_chars: usize,
    /// What `old` had between the start and the end they share, by whole
    /// graphemes, the end not overlapping the start.
    removed: String,
    /// What `new` has there.
    inserted: String,
    /// Compared without spaces, `old` is a part of `new` in order and
    /// `new` adds more, not only after it: "[x]" for "[ ]", a marker before
    /// an entry ("Rows the keys own").
    gained: bool,
    /// Compared without spaces, `old` contains `new` and is longer: `new`
    /// only lost text ("New text").
    lost: bool,
}

impl<'a> Difference<'a> {
    /// The difference from `old` to `new`.
    fn new(old: &'a str, new: &'a str) -> Self {
        Self::of(Cow::Borrowed(old), Cow::Borrowed(new)).0
    }

    /// The difference from `old` to `new`, and the rest of `new` from
    /// where it first differs, as [`changed_from`] gives it.
    fn with_changed(old: &'a str, new: &'a str) -> (Self, &'a str) {
        let (difference, start) = Self::of(Cow::Borrowed(old), Cow::Borrowed(new));
        // The end of a grapheme of `new`, so on its character boundary.
        let (_, rest) = new.split_at(new.floor_char_boundary(start));
        (difference, rest)
    }

    /// The difference between the caret's line before and after keys, each
    /// with spaces after it up to its caret's column, so a caret past its
    /// end has its place.
    fn at_caret((old, old_column): (&str, usize), (new, new_column): (&str, usize)) -> Self {
        let padded = |text: &str, column: usize| {
            let length = text.chars().count();
            let mut padded = text.to_owned();
            padded.extend(std::iter::repeat_n(' ', column.saturating_sub(length)));
            padded
        };
        Self::of(
            Cow::Owned(padded(old, old_column)),
            Cow::Owned(padded(new, new_column)),
        )
        .0
    }

    /// The difference, and the bytes the two share at their start.
    fn of(old: Cow<'a, str>, new: Cow<'a, str>) -> (Self, usize) {
        let (old_graphemes, new_graphemes) = (graphemes(&old), graphemes(&new));
        let (shared, start) = shared_start((&old, &old_graphemes), (&new, &new_graphemes));
        let longest = old_graphemes
            .len()
            .min(new_graphemes.len())
            .saturating_sub(shared);
        let end_graphemes = old_graphemes
            .iter()
            .rev()
            .zip(new_graphemes.iter().rev())
            .take(longest)
            .take_while(|(a, b)| old.get((*a).clone()) == new.get((*b).clone()))
            .count();
        let end = new_graphemes
            .get(new_graphemes.len().saturating_sub(end_graphemes)..)
            .and_then(<[_]>::first)
            .map_or(0, |first| new.len().saturating_sub(first.start));
        let (old_squeezed, new_squeezed) = (squeezed(&old), squeezed(&new));
        let gained = new_squeezed.len() > old_squeezed.len()
            && !new_squeezed.starts_with(&old_squeezed)
            && {
                let mut rest = new_squeezed.chars();
                old_squeezed.chars().all(|c| rest.any(|n| n == c))
            };
        let lost = old_squeezed.len() > new_squeezed.len() && old_squeezed.contains(&new_squeezed);
        // What each has between the start and the end they share: the same
        // graphemes, so the same bytes, are at both ends of each, and each
        // split falls on a character boundary of both.
        let between = |text: &str| {
            let (_, rest) = text.split_at(text.floor_char_boundary(start));
            let (part, _) = rest.split_at(rest.floor_char_boundary(rest.len().saturating_sub(end)));
            part.to_owned()
        };
        let (removed, inserted) = (between(&old), between(&new));
        let (head, _) = new.split_at(new.floor_char_boundary(start));
        let start_chars = head.chars().count();
        let difference = Self {
            old,
            new,
            start_chars,
            removed,
            inserted,
            gained,
            lost,
        };
        (difference, start)
    }

    /// What `old` had between the shared start and end.
    fn removed(&self) -> &str {
        &self.removed
    }

    /// What `new` has there.
    fn inserted(&self) -> &str {
        &self.inserted
    }

    /// The characters the two share at their start.
    fn start_chars(&self) -> usize {
        self.start_chars
    }

    /// Whether exactly one character changed, neither a letter nor a
    /// digit: a spinner's step ("Changed rows").
    fn spinner(&self) -> bool {
        let mut removed = self.removed().chars();
        let mut inserted = self.inserted().chars();
        matches!(
            (removed.next(), removed.next(), inserted.next(), inserted.next()),
            (Some(a), None, Some(b), None) if !a.is_alphanumeric() && !b.is_alphanumeric()
        )
    }

    /// The typing shown ("Typing echo"): `new` is `old` with the start of
    /// `typed` written at character `from`, inserted or over text that
    /// showed it already, and the caret moved to `to` past it. Returns the
    /// typing shown and any text gained after it.
    fn typed(&self, from: usize, to: usize, typed: &str) -> Option<(String, String)> {
        let (old, new) = (&*self.old, &*self.new);
        if typed.is_empty() || to <= from {
            return None;
        }
        let count = to.saturating_sub(from);
        let typed: Vec<char> = typed.chars().collect();
        let old_chars: Vec<char> = old.chars().collect();
        let new_chars: Vec<char> = new.chars().collect();
        // The old line's characters before and from character `from`.
        let (old_head, old_tail) = old_chars.split_at(from.min(old_chars.len()));
        let shown: String = typed.iter().take(count).collect();
        if shown.chars().count() != count {
            // The caret moved past more than the typing: what follows it is
            // text gained.
            let all: String = typed.iter().collect();
            let mut expected: Vec<char> = old_head.to_vec();
            expected.extend(all.chars());
            if let Some(past) = new_chars.strip_prefix(expected.as_slice()) {
                // What follows the typing, to the caret and after it.
                let (rest, after) =
                    past.split_at(to.saturating_sub(expected.len()).min(past.len()));
                let rest: String = rest.iter().collect();
                let after: String = after.iter().collect();
                let old_after: String = old_tail.iter().collect();
                // Only a clean echo: text after the typing is not its echo,
                // so that a password prompt's reply beginning with the
                // character typed never speaks it.
                if after.trim_end() == old_after.trim_end() && rest.trim().is_empty() {
                    return Some((all, rest));
                }
            }
            return None;
        }
        let head: String = old_head.iter().collect();
        let tail: String = old_tail.iter().collect();
        let inserted = format!("{head}{shown}{tail}");
        let over: String = {
            let skip: String = tail.chars().skip(count).collect();
            format!("{head}{shown}{skip}")
        };
        (new.trim_end() == inserted.trim_end() || new.trim_end() == over.trim_end())
            .then(|| (shown, String::new()))
    }
}

/// How the caret's line, as the typing shows it, compares with the line
/// before the keys ("The caret's line").
enum Compared {
    /// No text changed and the caret did not move.
    Unchanged,
    /// No text changed and the caret moved along the line.
    Moved,
    /// The typing shown, and any text gained after it.
    Echo { echoed: String, rest: String },
    /// The line changed some other way, and how.
    Other(Difference<'static>),
}

impl Compared {
    /// Whether the line is the typing or a move alone.
    fn clean(&self) -> bool {
        match self {
            Self::Unchanged | Self::Moved => true,
            Self::Echo { rest, .. } => rest.trim().is_empty(),
            Self::Other(_) => false,
        }
    }
}

/// `shown`, the caret's line as the typing shows it with the caret at
/// `column`, against `before`, with `typed` not yet shown; and where the
/// next character typed goes: the caret, but for a caret held on the last
/// cell of a row the typing filled, its wrap pending, which the next
/// character follows ("Typing echo", typing past the margin).
fn compare(before: &Caret, shown: &str, column: usize, typed: &str) -> (usize, Compared) {
    let difference = Difference::at_caret((&before.shown, before.typing), (shown, column));
    let (old, new) = (&*difference.old, &*difference.new);
    let mut at = column;
    // At the right margin the terminal writes the character at the caret
    // and keeps the caret there, its wrap pending: the typing went in at
    // the caret.
    if column == before.typing
        && !typed.is_empty()
        && shown.chars().count() == column.saturating_add(1)
        && before.shown.chars().count() <= column
    {
        at = column.saturating_add(1);
    }
    // A caret read past typing other than spaces that the line does not
    // show yet: the caret and its line are read after the screen's text,
    // by another call, and the terminal wrote between. Nothing changed
    // yet, and the typing still goes where it went ("Typing echo").
    if old.trim_end() == new.trim_end()
        && column > before.typing
        && new.chars().skip(before.typing).all(char::is_whitespace)
        && typed
            .chars()
            .take(column.saturating_sub(before.typing))
            .any(|c| !c.is_whitespace())
    {
        return (before.typing, Compared::Unchanged);
    }
    // Typing that moved the caret over text already shown is matched as
    // typing, below.
    let typing_over = at > before.typing && !typed.is_empty();
    let compared = if old.trim_end() == new.trim_end() && !typing_over {
        if column == before.typing {
            Compared::Unchanged
        } else {
            Compared::Moved
        }
    } else if let Some((echoed, rest)) = difference.typed(before.typing, at, typed) {
        Compared::Echo { echoed, rest }
    } else {
        Compared::Other(difference)
    };
    (at, compared)
}

/// `text` with `suggestion`, when there is one, blanked from character
/// `column` on, whatever follows it, and no spaces at its end.
fn blanked(text: &str, column: usize, suggestion: Option<&str>) -> String {
    let Some(suggested) = suggestion else {
        return text.to_owned();
    };
    let chars: Vec<char> = text.chars().collect();
    let end = column
        .saturating_add(suggested.chars().count())
        .min(chars.len());
    let (head, _) = chars.split_at(column.min(chars.len()));
    let (_, tail) = chars.split_at(end);
    let mut shown: String = head.iter().collect();
    shown.extend(std::iter::repeat_n(' ', end.saturating_sub(column)));
    shown.extend(tail);
    shown.trim_end().to_owned()
}

/// `text` with its characters from `column` to `end` blanked, and those
/// characters without the spaces around them; `None` when they are all
/// spaces.
fn cut_after(text: &str, column: usize, end: usize) -> Option<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let end = end.min(chars.len());
    let after: String = chars.get(column..end)?.iter().collect();
    let after = after.trim();
    if after.is_empty() {
        return None;
    }
    // `column..end` is within the characters, as `after` found.
    let (head, _) = chars.split_at(column);
    let (_, tail) = chars.split_at(end);
    let mut cut: String = head.iter().collect();
    cut.extend(std::iter::repeat_n(' ', end.saturating_sub(column)));
    cut.extend(tail);
    Some((cut.trim_end().to_owned(), after.to_owned()))
}

/// The byte offset of character `column` of `text`, or `None` past its
/// end.
fn byte_offset(text: &str, column: usize) -> Option<usize> {
    text.char_indices().nth(column).map(|(at, _)| at)
}

/// The character at `column` of `text`, or empty past its end.
fn character_at(text: &str, column: usize) -> String {
    byte_offset(text, column)
        .and_then(|at| crate::grapheme_at(text, at))
        .and_then(|range| text.get(range))
        .map_or_default(str::to_owned)
}

/// The suggestion on the caret's row: its text after the caret in colours
/// other than the cell before the caret's, the typing's ("Suggestions").
fn suggestion(caret: &Caret, rows: &[Row], colours: &[Option<&Vec<ColourRun>>]) -> Option<String> {
    let runs = colours.get(caret.row).copied().flatten()?;
    let row = rows.get(caret.row)?;
    let column = caret.column.saturating_sub(
        rows.get(caret.line..caret.row)?
            .iter()
            .map(|row| row.text.chars().count())
            .sum::<usize>(),
    );
    if column == 0 {
        return None;
    }
    let at = |cell: usize| {
        runs.iter()
            .find(|run| cell >= run.column && cell < run.column.saturating_add(run.length))
            .map(|run| (run.foreground, run.background))
    };
    let typing = at(column.saturating_sub(1))?;
    let chars: Vec<char> = row.text.chars().collect();
    let end = (column..chars.len())
        .take_while(|&cell| at(cell).is_some_and(|colour| colour != typing))
        .last()?;
    let text: String = chars.get(column..=end)?.iter().collect();
    let text = text.trim_end().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests;
