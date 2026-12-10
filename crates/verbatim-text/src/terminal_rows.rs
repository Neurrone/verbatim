//! The memory of a terminal's rows and the alignment of each read against
//! it (`books/dev/src/explanation/design/terminal-model.md`, "The model", "The read" and "The
//! alignment"): what each row of a read is (new, kept and from where, grown,
//! rewritten and from which row, a lingering row returned, or a row shown
//! before that carries no history), where each row of the last read went,
//! how far its rows moved up, and where the anchors (the places Core keeps
//! and the command marks) are now. This is classification, not speech: the
//! reading rules are built on [`Outcome`].
//!
//! A read gives no coordinates, only text, so a row's position is its
//! index in the read that found it. Each read starts one screen above the
//! top of the last read's screen, at the provider range the last read kept.
//! While the read's rows above the last read's screen read as the last
//! read's history block did, with at least one row with text among them,
//! the last read's rows are where they were ("Positions"); otherwise they
//! are found by their text ("The alignment"). A read that keeps nothing the
//! last read had at or above the caret, or keeps it equally well at more
//! than one place, with positions not trusted and its start not refused, is
//! lost, and handled within itself ("A lost read"). A read that keeps and
//! pairs nothing is a new screen when its own screen starts at the
//! document's start or the aside screen is found in it ("Screens", "The
//! aside screen"), and otherwise lost too; after a start that shrank, a
//! count read then counts the rows above it.
//!
//! The memory holds only the last read: once a read is handled, its rows
//! from a screen above the next read's start on. Rows keep their places,
//! counted from the read's first row, so what refers to a row of the last
//! read is unchanged by the trim.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

mod align;

use align::{Candidate, Likeness};

/// How long a gone row lingers ("Lingering"), in milliseconds.
pub const LINGERING_MS: u64 = 2000;

/// How many command marks a terminal keeps, the oldest dropped first
/// ("Features and settings").
pub const MARKS: usize = 1_000;

/// What one read of a terminal returned, as the read program gives it
/// (`verbatim_uia_rops::Snapshot`), with its text as UTF-8 and the time
/// of the read. The start for the next read is the outpost's to keep.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    /// The text from the read's start to the document's end, line breaks
    /// included, without its lines' padding and with each line's length
    /// with it.
    pub text: ReadText,
    /// The screen's text, for its width and height.
    pub screen: String,
    /// What the read was asked to start from, and what became of it.
    pub start: ReadStart,
    /// Whether the read started at the document's start.
    pub at_document_start: bool,
    /// Whether the screen starts at the document's start: no history
    /// above it.
    pub alternate: bool,
    /// The document's first row.
    pub first_row: String,
    /// How many rows the caret's row and those below it hold, to the
    /// document's end; 0 when there is no caret.
    pub caret_rows_to_end: u32,
    /// The caret's row.
    pub caret_line: String,
    /// The caret's column in its row.
    pub caret_column: usize,
    /// When the read was taken, in milliseconds on the reader's clock.
    pub at_ms: u64,
    /// How many rows the read holds above the start it was asked for
    /// ([`TerminalMemory::above`]): fewer than asked when the document's
    /// start came first.
    pub above: usize,
}

/// What a read was asked to start from and what became of it ("The read"),
/// parsed once from the request its reader sent and the reader's answer, so
/// that the memory never judges a read by what the next read is asked as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadStart {
    /// The screen alone, before the screen's height is known: a terminal's
    /// first read.
    #[default]
    First,
    /// A first read again with its history block, the screen's worth of
    /// rows above the screen of `height` rows it was asked with.
    HistoryBlock {
        /// The screen's height the read was asked with.
        height: std::num::NonZeroUsize,
    },
    /// From the start the memory's last read placed, accepted.
    Kept,
    /// From a start other than the one the memory's last read placed,
    /// accepted: its rows are found by their text.
    Other,
    /// From a start that was refused: the text shrank, or the screen
    /// switched.
    Refused,
    /// A count read, its start refused, with how many rows lie above it
    /// ([`Outcome::count_read`]).
    Counted {
        /// The rows above the read.
        rows_above: u32,
    },
}

impl ReadStart {
    /// The start of a read made as a reader that keeps the memory's start
    /// answers it: asked from that start when `named`, else a first read,
    /// again with its history block when `history_rows` rows were asked
    /// above the screen; whether the start was kept (`from_start`), and the
    /// rows a count read counted above a refused start.
    #[must_use]
    pub fn answered(
        named: bool,
        history_rows: usize,
        from_start: bool,
        rows_above: Option<u32>,
    ) -> Self {
        match (named, from_start, rows_above) {
            (false, _, _) => std::num::NonZeroUsize::new(history_rows)
                .map_or(Self::First, |height| Self::HistoryBlock { height }),
            (true, true, _) => Self::Kept,
            (true, false, Some(rows_above)) => Self::Counted { rows_above },
            (true, false, None) => Self::Refused,
        }
    }

    /// Whether the read started where the memory's last read placed its
    /// start: its positions may be trusted.
    #[must_use]
    pub fn kept(self) -> bool {
        self == Self::Kept
    }

    /// Whether the start the read named was refused.
    #[must_use]
    pub fn shrank(self) -> bool {
        matches!(self, Self::Refused | Self::Counted { .. })
    }

    /// Whether a reader answering the read reports it began at a start it
    /// was asked to begin from: a first read names none.
    #[must_use]
    pub fn from_start(self) -> bool {
        matches!(self, Self::Kept | Self::Other)
    }

    /// The rows a count read counted above its refused start.
    #[must_use]
    pub fn rows_above(self) -> Option<u32> {
        match self {
            Self::Counted { rows_above } => Some(rows_above),
            Self::First | Self::HistoryBlock { .. } | Self::Kept | Self::Other | Self::Refused => {
                None
            }
        }
    }
}

/// A read's text without the spaces that pad its lines, and how long each
/// line was with them, in characters, as runs of lines of one length: how
/// many lines, and their length ("Rows"). Splitting a read into rows
/// ([`TerminalMemory::read`]) takes each line's padding as that many
/// spaces after its text, which it never copies, so a read of a full
/// history of short lines is split from its text alone, about a tenth of
/// the padded size. A line with no length given has no padding.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadText {
    /// The text, lines parted by a carriage return and line feed, each
    /// without the spaces at its end.
    pub text: String,
    /// Each line's length with its padding, in characters, as runs of
    /// lines of one length: how many lines, and their length.
    pub lengths: Vec<(u32, u32)>,
}

impl ReadText {
    /// `padded` without the spaces at the end of each of its lines.
    #[must_use]
    pub fn unpadded(padded: &str) -> Self {
        let mut text = String::with_capacity(padded.len());
        let mut lengths: Vec<(u32, u32)> = Vec::new();
        for (index, line) in padded.split("\r\n").enumerate() {
            if index > 0 {
                text.push_str("\r\n");
            }
            let length = u32::try_from(characters(line)).unwrap_or(u32::MAX);
            text.push_str(line.trim_end_matches(' '));
            match lengths.last_mut() {
                Some((count, last)) if *last == length => *count = count.saturating_add(1),
                _ => lengths.push((1, length)),
            }
        }
        Self { text, lengths }
    }

    /// The text with each line padded again to its length.
    #[must_use]
    pub fn padded(&self) -> String {
        let mut padded = String::new();
        for (index, (line, spaces)) in self.lines().enumerate() {
            if index > 0 {
                padded.push_str("\r\n");
            }
            padded.push_str(line);
            padded.extend(std::iter::repeat_n(' ', spaces));
        }
        padded
    }

    /// Each line, split at line breaks as `str::split("\r\n")` splits it,
    /// with how many spaces padded it.
    fn lines(&self) -> impl Iterator<Item = (&str, usize)> {
        let mut lengths = self.lengths.iter().flat_map(|&(count, length)| {
            std::iter::repeat_n(
                usize::try_from(length).unwrap_or(usize::MAX),
                usize::try_from(count).unwrap_or(usize::MAX),
            )
        });
        crlf_lines(&self.text).map(move |line| {
            let length = lengths.next().unwrap_or(0);
            (line, length.saturating_sub(characters(line)))
        })
    }
}

/// How many characters `line` holds: its bytes when it is ASCII.
fn characters(line: &str) -> usize {
    if line.is_ascii() {
        line.len()
    } else {
        line.chars().count()
    }
}

/// The text of a row or a line: a stretch of a shared string, compared,
/// shown and read as that stretch alone ([`Text::as_str`], and through
/// `Deref` to `str`). The rows of one read share one string, so splitting a
/// read allocates once however many rows it holds, and a wrapped line's
/// text is the stretch its rows make up together. The rows the memory
/// keeps after a read, and the text the reading rules keep of their lines,
/// hold strings of their own ([`Text::owned`]), so nothing kept holds a
/// whole read.
#[derive(Clone, Default)]
pub struct Text {
    whole: Arc<str>,
    start: usize,
    end: usize,
}

impl Text {
    /// The stretch `range` of `whole`.
    fn within(whole: &Arc<str>, range: Range<usize>) -> Self {
        Self {
            whole: Arc::clone(whole),
            start: range.start,
            end: range.end,
        }
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // `Text`'s one checked slice (`docs/design/lints-and-unsafe.md`,
        // section 3): a string and a range into it cannot be one type in
        // safe Rust, so each constructor makes `start..end` a range of
        // `whole` on character boundaries instead, and none is changed
        // after.
        let Some(text) = self.whole.get(self.start..self.end) else {
            debug_assert!(
                false,
                "range {}..{} outside a text of {} bytes, or off its character boundaries",
                self.start,
                self.end,
                self.whole.len()
            );
            return "";
        };
        text
    }

    /// Its length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Whether it is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Its first `length` bytes, or as many fewer as end on a character
    /// boundary, sharing its string.
    #[must_use]
    pub(crate) fn prefix(&self, length: usize) -> Self {
        Self {
            whole: Arc::clone(&self.whole),
            start: self.start,
            end: self
                .start
                .saturating_add(self.as_str().floor_char_boundary(length)),
        }
    }

    /// Its text from byte `at` on, or from as many more as start on a
    /// character boundary, sharing its string.
    #[must_use]
    pub(crate) fn after(&self, at: usize) -> Self {
        Self {
            whole: Arc::clone(&self.whole),
            start: self
                .start
                .saturating_add(self.as_str().ceil_char_boundary(at)),
            end: self.end,
        }
    }

    /// The same text in a string of its own, unless it already is all of
    /// the string it is in.
    #[must_use]
    pub(crate) fn owned(&self) -> Self {
        if self.start == 0 && self.end == self.whole.len() {
            self.clone()
        } else {
            Self::from(self.as_str())
        }
    }

    /// The text from this one's start to `last`'s end, when `last` and the
    /// texts between are the stretches that follow this one in the same
    /// string, as a wrapped line's rows split from one read are.
    fn through<'a>(&self, rest: impl IntoIterator<Item = &'a Self>) -> Option<Self> {
        let mut end = self.end;
        for text in rest {
            if !Arc::ptr_eq(&text.whole, &self.whole) || text.start != end {
                return None;
            }
            end = text.end;
        }
        Some(Self {
            whole: Arc::clone(&self.whole),
            start: self.start,
            end,
        })
    }
}

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Text {}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), f)
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self.as_str(), f)
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self {
            whole: Arc::from(text),
            start: 0,
            end: text.len(),
        }
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        let end = text.len();
        Self {
            whole: Arc::from(text),
            start: 0,
            end,
        }
    }
}

/// Written as its text alone, so a row restored holds a string of its own.
#[cfg(feature = "serde")]
impl serde::Serialize for Text {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Text {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

/// A row of the memory: one row of the last read.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Row {
    /// Its text, padding left out ("Rows"): only a line's last row has
    /// padding, so the earlier rows of a wrapped line keep the spaces at
    /// their end. Shared, so the line it makes up and the reading rules'
    /// state of that line hold no copy of it.
    pub text: Text,
    /// A 64-bit hash of `text`.
    pub hash: u64,
    /// Whether its line continues onto the next row.
    pub wraps: bool,
    /// The hash of the whole line it belongs to, its rows joined.
    pub line_hash: u64,
    /// Whether a program has rewritten it, or it was taken back while
    /// lingering ("Lingering").
    pub redrawn: bool,
}

impl Row {
    /// Whether the row shows nothing: no text, or only the spaces of a
    /// wrapped line's row.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        // A line's last row has no padding, so it is blank only when empty,
        // which its length tells without reading its text.
        self.text.is_empty() || (self.wraps && crate::trim_padding(&self.text).is_empty())
    }
}

/// A remembered place ("The memory"): a place Core keeps, such as the
/// review position, or a command mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Anchor {
    /// Its row, counted from the last read's first row; negative above
    /// it, in the history.
    pub row: isize,
    /// Its column, in characters of the row's text.
    pub column: usize,
    /// The hash of its line.
    pub line_hash: u64,
}

/// What a row of a read is, against the memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewRow {
    /// Not in the memory: new output, or a row whose text no old row had.
    New,
    /// An old row, its text unchanged.
    Kept {
        /// The old row's index.
        from: usize,
        /// Whether it moved other than with the history: drawn again
        /// elsewhere by its program.
        moved: bool,
    },
    /// An old row whose text grew where it was: its new text starts with
    /// its old ("The alignment"), and it counts as kept.
    Grown {
        /// The old row's index.
        from: usize,
    },
    /// An old row rewritten with other text, paired by likeness.
    Rewritten {
        /// The old row's index.
        from: usize,
        /// Whether it moved other than with the history, as a status row
        /// drawn a row lower with its spinner changed.
        moved: bool,
        /// Whether it moved alone, with no neighbour kept in the same move,
        /// so its change history starts afresh ("The alignment").
        alone: bool,
    },
    /// A lingering row taken back: a row a read found gone, back with its
    /// text ("Lingering").
    Returned {
        /// Whether it came back elsewhere than where it was.
        moved: bool,
    },
    /// A row that is history and carries no row of the last read: a row of
    /// the history above where the last read's rows are now; after a lost
    /// read whose rows fit at more than one place, a row above the visible
    /// screen, which alone was aligned ("A lost read"); or, on a new screen, a row
    /// above the visible screen ("Screens").
    Shown,
}

/// What became of a row of the last read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldRow {
    /// Kept, or grown, now the read's row at this index.
    Kept(usize),
    /// Rewritten, now the read's row at this index.
    Rewritten(usize),
    /// Gone: erased or written over.
    Gone {
        /// Whether it lingers ("Lingering").
        lingering: bool,
    },
    /// Above the read: the rotation carried it past the read's start.
    Above,
    /// Out of the buffer: the rotation carried it past the read's start,
    /// which is the document's start.
    Left,
}

/// A change of screens ("Screens").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Switch {
    /// No change of screens.
    #[default]
    None,
    /// A new screen: nothing of the last read survives, as a full-screen
    /// program opening or closing, or Windows Terminal's clear leaving a
    /// prompt. The visible screen's rows are new; the rows above it are
    /// history, unspoken.
    New,
}

/// A line of a read: rows joined while each wraps onto the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Its rows.
    pub rows: Range<usize>,
    /// Its text, padding left out: a one-row line's is its row's, shared.
    pub text: Text,
    /// The hash of `text`.
    pub hash: u64,
    /// When the line only gained at its end since the last read, rows
    /// wrapped onto it included, and did not move ("Growing lines"): the
    /// length in bytes of what it was, so `text[from..]` is what it gained.
    pub grew_from: Option<usize>,
}

/// The rows of the last read ([`TerminalMemory::rows`]), counted from its
/// first row: those from [`Rows::first_kept`] on are kept, and those above
/// it were trimmed and are not held ([`TerminalMemory::trim`]).
#[derive(Clone, Copy, Debug)]
pub struct Rows<'a> {
    above: usize,
    kept: &'a [Row],
}

impl<'a> Rows<'a> {
    /// How many rows the last read held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.above.saturating_add(self.kept.len())
    }

    /// Whether the last read held no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first row kept.
    #[must_use]
    pub fn first_kept(&self) -> usize {
        self.above
    }

    /// The rows kept, from [`Rows::first_kept`] on.
    #[must_use]
    pub fn kept(&self) -> &'a [Row] {
        self.kept
    }

    /// Row `row` of the last read, when it is kept.
    #[must_use]
    pub fn get(&self, row: usize) -> Option<&'a Row> {
        self.kept.get(row.checked_sub(self.above)?)
    }
}

/// What the memory made of one read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent findings of one read"
)]
pub struct Outcome {
    /// The read is lost and left to the caller ("A lost read"): with new
    /// output reported, it kept and paired nothing of the last read after
    /// a start that shrank, as after a clear, so the caller reads again
    /// from the same start as a count read, which counts the rows above it,
    /// and gives that read instead; with new output not reported, any lost
    /// read, from which the caller starts the memory again
    /// ([`TerminalMemory::restart`]). Nothing else is set, and the memory
    /// is unchanged.
    pub count_read: bool,
    /// The memory's first read holds no rows above its screen though the
    /// document goes on above it, so the caller reads again from a screen
    /// above the screen, the screen counted up from the document's end as
    /// every later read counts it, and gives that read instead ("The
    /// read"): every read holds its history block, which the next read's
    /// positions compare. Nothing else is set, and the memory is unchanged.
    pub history_block: bool,
    /// The memory's first read: every row is new, and nothing was heard
    /// before it.
    pub first: bool,
    /// The read's screen shows no text where the last read's had text ("A
    /// read with no text"): nothing else is set, and the memory is
    /// unchanged.
    pub blank: bool,
    /// What each row of the read is.
    pub rows: Vec<NewRow>,
    /// What became of each row of the last read.
    pub old: Vec<OldRow>,
    /// The read's lines.
    pub lines: Vec<Line>,
    /// How many rows the last read's rows moved up, as the alignment found
    /// them.
    pub rotation: usize,
    /// A lost read ("A lost read"): how what went by is counted.
    pub lost: Option<Lost>,
    /// Whether the last read's rows were found by their text, positions not
    /// trusted ("Positions").
    pub by_text: bool,
    /// Whether a program may have erased the history and printed it again:
    /// the start was refused with something of the last read kept, or,
    /// found by text, the last read's rows went lower than their places.
    /// What it printed above the last read's reach is not heard ("Limits").
    pub rewritten: bool,
    /// A change of screens.
    pub switch: Switch,
    /// The caret's row, when it is in the read.
    pub caret: Option<usize>,
    /// Whether the read's first row continues a line that starts above the
    /// read, so the first of [`Outcome::lines`] is that line's rest.
    pub continued: bool,
    /// The rows of the last read that started to linger, each by its index
    /// in [`Outcome::old`], with the number the memory gave it.
    pub lingered: Vec<(usize, LingerId)>,
    /// The rows of the read that are lingering rows come back
    /// ([`NewRow::Returned`]), each by its index in [`Outcome::rows`],
    /// with the number of the lingering row it is.
    pub returned: Vec<(usize, LingerId)>,
    /// The screen's width in cells.
    pub width: usize,
    /// The screen's height in rows.
    pub height: usize,
}

/// How the lines of a lost read that went by are counted ("A lost read").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// A count read after a start that shrank, as after a clear, kept
    /// nothing of the last read: every row of the document is new, the
    /// rows above the read counted, not read, and the count is "about",
    /// since it counts rows, not lines.
    About {
        /// How many rows lie above the read.
        above: u32,
    },
    /// Nothing the last read had at or above the caret was kept: every row
    /// of the read not kept is new, and more went by than it shows.
    MoreThan,
    /// The last read's rows fit at more than one place: only the visible
    /// screen is aligned, and what went by has no count.
    Uncounted,
}

/// The number the memory gives a row as it starts to linger, by which the
/// caller knows which lingering row came back ([`Outcome::lingered`],
/// [`Outcome::returned`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LingerId(u64);

/// A row that lingers: gone, kept for a while with its history.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Lingering {
    id: LingerId,
    row: Row,
    /// When it was found gone.
    since_ms: u64,
    /// Where it would be now had it stayed, counted as the last read's
    /// rows are.
    at: isize,
}

/// The caret as the last read the memory took found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ReadCaret {
    /// Its row of the last read.
    pub row: usize,
    /// Its column in its row, in characters.
    pub column: usize,
    /// Its column along its line, in characters from the line's start, as
    /// the reading rules count it, which tells a line written where the
    /// caret's line started from that line rewritten ("The alignment").
    /// Counted when the read is taken, before a trim can drop the line's
    /// start.
    line_column: usize,
}

impl ReadCaret {
    /// The caret of `read`, split into `rows`, on row `row`.
    fn of(rows: &[Row], row: Option<usize>, read: &Read) -> Option<Self> {
        row.map(|row| Self {
            row,
            column: read.caret_column,
            line_column: line_column(rows, row, read.caret_column),
        })
    }
}

/// One screen's memory. Its rows are the last read's from `skipped` on;
/// the next read's start, the caret, lingering rows and the anchors are
/// counted as the last read's rows are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Screen {
    rows: Vec<Row>,
    /// How many of the last read's rows lie above `rows`, trimmed once the
    /// read was handled.
    skipped: usize,
    /// The screen's width and height at the last read.
    width: usize,
    height: usize,
    /// The last read's row at which the next read starts, the top of its
    /// screen.
    next: usize,
    /// Whether the last read started at the document's start.
    at_document_start: bool,
    caret: Option<ReadCaret>,
    /// Whether the last read's screen showed text.
    shows_text: bool,
    lingering: Vec<Lingering>,
    /// The command marks, oldest first, at most [`MARKS`] ("Features and
    /// settings").
    marks: Vec<Anchor>,
    /// The command mark set last, followed as the marks are, `None` once
    /// it is dropped ([`TerminalMemory::newest_mark`]).
    newest_mark: Option<Anchor>,
    /// The places the caller keeps, each by its number
    /// ([`TerminalMemory::add_place`]).
    places: Vec<(u64, Anchor)>,
    /// Whether the first row continues a line that starts above it.
    continued: bool,
}

impl Screen {
    /// The index in `rows` of the last read's row `row`, when it is kept.
    fn index(&self, row: usize) -> Option<usize> {
        row.checked_sub(self.skipped)
            .filter(|&index| index < self.rows.len())
    }

    /// The last read's row `row`, when it is kept.
    fn row(&self, row: usize) -> Option<&Row> {
        self.index(row).and_then(|index| self.rows.get(index))
    }

    /// How many rows the last read held.
    fn total(&self) -> usize {
        self.skipped.saturating_add(self.rows.len())
    }

    /// The index in `rows` of the first row kept once the read is trimmed:
    /// a screen above the next read's start.
    fn trim_point(&self) -> usize {
        self.next
            .saturating_sub(self.skipped)
            .saturating_sub(self.height)
            .min(self.rows.len())
    }

    /// The index in `rows` of the screen's first row as the next read
    /// counts it: the rows above are history.
    fn screen_start(&self) -> usize {
        self.rows.len().saturating_sub(self.height)
    }

    /// The command marks of `marks`, from a read of `total` rows, in this
    /// read: each found again by its line's text nearest its old place,
    /// counted from the read's end ("Starting again"), or else kept at that
    /// place, to be found by its text when a command looks for it
    /// ("Features and settings"); a mark that would lie above the
    /// document's start, when this read starts there, is dropped; the
    /// newest mark, `newest`, likewise.
    fn keep_marks(&mut self, marks: &[Anchor], newest: Option<Anchor>, total: usize) {
        let shift = isize_of(self.total()).saturating_sub(isize_of(total));
        let at_start = self.at_document_start;
        let kept = |mark: &Anchor| {
            Some(refind(*mark, total, 0, &self.rows).unwrap_or(Anchor {
                row: mark.row.saturating_add(shift),
                ..*mark
            }))
            .filter(|mark| !at_start || mark.row >= 0)
        };
        let marks = marks.iter().filter_map(kept).collect();
        self.newest_mark = newest.as_ref().and_then(kept);
        self.marks = marks;
    }

    /// Keeps only a screen above the next read's start and the rows below
    /// it. Returns how many rows it dropped.
    fn trim(&mut self) -> usize {
        let dropped = self.trim_point();
        if dropped == 0 {
            return 0;
        }
        self.continued = self
            .rows
            .get(dropped.saturating_sub(1))
            .is_some_and(|row| row.wraps);
        self.rows = self.rows.split_off(dropped);
        self.skipped = self.skipped.saturating_add(dropped);
        dropped
    }

    /// The rows lingering at `now`: found gone within [`LINGERING_MS`]
    /// before it ("Lingering"), the one test of a lingering row's age.
    fn lingering_at(&self, now: u64) -> impl Iterator<Item = &Lingering> {
        self.lingering
            .iter()
            .filter(move |row| now.saturating_sub(row.since_ms) <= LINGERING_MS)
    }

    /// A memory of `rows`, a read whose query gave the screen's height as
    /// `asked`, 0 for a first read, with no history of its own.
    fn fresh(rows: Vec<Row>, read: &Read, (width, height): (usize, usize), asked: usize) -> Self {
        let caret = ReadCaret::of(&rows, caret_row(&rows, read), read);
        let mut fresh = Self {
            next: next_of(rows.len(), read.above, asked),
            rows,
            width,
            height,
            at_document_start: read.at_document_start,
            caret,
            shows_text: shows_text(&read.screen),
            ..Self::default()
        };
        fresh.own_kept();
        fresh
    }

    /// Gives each row kept once the read is trimmed a string of its own
    /// ([`Text`]), before anything takes its text, so that what the memory
    /// and the reading rules keep holds none of the read's string.
    fn own_kept(&mut self) {
        let kept = self.trim_point();
        for row in self.rows.iter_mut().skip(kept) {
            row.text = row.text.owned();
        }
    }
}

/// The last read's row at which the next read starts, for a read of `rows`
/// rows, `above` of them above its start, asked with the screen's height
/// `asked`: the read program places it the screen's height up from the
/// document's end, or, with no height known, at the screen's top, where the
/// read started.
fn next_of(rows: usize, above: usize, asked: usize) -> usize {
    if asked == 0 {
        above
    } else {
        rows.saturating_sub(asked)
    }
}

/// The screen a new screen replaced ("The aside screen"): for each text of
/// its rows with text, the hash and the least distance from the document's
/// end a row with it had at that read, 1 for the last row. Kept for
/// recognition only, to tell that screen coming back from a flood; never
/// spoken. Its command marks are set aside with it, each by its place
/// counted from that read's end, and come back at those places when the
/// screen does ("Features and settings"): the screen that replaced it,
/// such as a full-screen program's, starts at the document's start, where
/// a mark kept at its place would lie above that start and be dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Aside {
    rows: BTreeMap<u64, usize>,
    marks: Vec<Anchor>,
    /// How many rows the read the marks are counted in held.
    total: usize,
}

impl Aside {
    /// The aside screen of `memory`, the last read's screen and history
    /// block, which a new screen replaced.
    fn of(memory: &Screen) -> Self {
        let total = memory.rows.len();
        let mut rows = BTreeMap::new();
        for (at, row) in memory.rows.iter().enumerate() {
            if !row.is_blank() {
                let distance = total.saturating_sub(at);
                rows.entry(row.hash)
                    .and_modify(|kept: &mut usize| *kept = (*kept).min(distance))
                    .or_insert(distance);
            }
        }
        Self {
            rows,
            marks: memory.marks.clone(),
            total: memory.total(),
        }
    }

    /// Whether a row with text of the aside screen is in `rows`, a read to
    /// the document's end, at its place or higher: no nearer the
    /// document's end than it was, since rows move only up and the end
    /// only down.
    fn found(&self, rows: &[Row]) -> bool {
        let total = rows.len();
        rows.iter().enumerate().any(|(at, row)| {
            !row.is_blank()
                && self
                    .rows
                    .get(&row.hash)
                    .is_some_and(|&distance| total.saturating_sub(at) >= distance)
        })
    }
}

/// The memory of one terminal ("The memory"), kept while the terminal
/// exists, across focus changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TerminalMemory {
    screen: Option<Screen>,
    /// The screen the last new screen replaced ("The aside screen"), until
    /// a read keeps something of the last read with its own screen below
    /// the document's start, or another new screen replaces it.
    aside: Option<Aside>,
    /// The number the next row to linger gets ([`LingerId`]).
    next_linger: u64,
    /// The number the next place gets ([`TerminalMemory::add_place`]).
    next_place: u64,
}

impl TerminalMemory {
    /// An empty memory, before the terminal's first read.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many rows the next read takes above its start ("The read"): one
    /// screen, as the last read found it; none before the first.
    #[must_use]
    pub fn above(&self) -> usize {
        self.height()
    }

    /// The screen's height in rows as the last read the memory took found
    /// it; 0 before the first.
    #[must_use]
    pub fn height(&self) -> usize {
        self.screen.as_ref().map_or(0, |screen| screen.height)
    }

    /// The screen's width in cells as the last read the memory took found
    /// it; 0 before the first.
    #[must_use]
    pub fn width(&self) -> usize {
        self.screen.as_ref().map_or(0, |screen| screen.width)
    }

    /// The caret as the last read the memory took found it, when it was in
    /// that read: a read with no text leaves it, as it leaves the rows.
    #[must_use]
    pub fn caret(&self) -> Option<ReadCaret> {
        self.screen.as_ref().and_then(|screen| screen.caret)
    }

    /// Whether the last read the memory took started at the document's
    /// start.
    #[must_use]
    pub fn at_document_start(&self) -> bool {
        self.screen
            .as_ref()
            .is_some_and(|screen| screen.at_document_start)
    }

    /// The rows of the last read, counted from its first row, of which
    /// the memory keeps those from a screen above the next read's start on
    /// once the read is trimmed ([`TerminalMemory::trim`]).
    #[must_use]
    pub fn rows(&self) -> Rows<'_> {
        self.screen.as_ref().map_or(
            Rows {
                above: 0,
                kept: &[],
            },
            |screen| Rows {
                above: screen.skipped,
                kept: &screen.rows,
            },
        )
    }

    /// The row of the last read from which the memory keeps rows once the
    /// read is trimmed: a screen above the next read's start.
    #[must_use]
    pub fn first_kept(&self) -> usize {
        self.screen.as_ref().map_or(0, |screen| {
            screen.skipped.saturating_add(screen.trim_point())
        })
    }

    /// Keeps of the last read only what the next read needs: a screen above
    /// the next read's start and the rows below it. The reading rules call
    /// it once
    /// they have handled a read, and every read first trims what the last
    /// left; the rows keep their places, so nothing counted from the last
    /// read's first row moves. Returns how many rows it dropped.
    pub fn trim(&mut self) -> usize {
        self.screen.as_mut().map_or(0, Screen::trim)
    }

    /// An anchor on row `row` of the last read at `column`, clamped to the
    /// row's text, when the memory keeps the row.
    #[must_use]
    pub fn anchor(&self, row: usize, column: usize) -> Option<Anchor> {
        let screen = self.screen.as_ref()?;
        let found = screen.row(row)?;
        Some(Anchor {
            row: isize_of(row),
            column: column.min(found.text.chars().count()),
            line_hash: found.line_hash,
        })
    }

    /// Keeps a place at `anchor`, a position the caller holds in the
    /// terminal's text, such as the start of a row of text it sent on, and
    /// returns its number. A place moves with its row, and is dropped on a
    /// new screen or when its row cannot be followed, as when the history
    /// overflowed and its line was not found again. Before the first read
    /// it is only numbered.
    pub fn add_place(&mut self, anchor: Anchor) -> u64 {
        self.next_place = self.next_place.saturating_add(1);
        let number = self.next_place;
        if let Some(screen) = &mut self.screen {
            screen.places.push((number, anchor));
        }
        number
    }

    /// Where place `number` is now, `None` once it was dropped
    /// ([`TerminalMemory::add_place`]).
    #[must_use]
    pub fn place(&self, number: u64) -> Option<Anchor> {
        let screen = self.screen.as_ref()?;
        screen
            .places
            .iter()
            .find(|(kept, _)| *kept == number)
            .map(|(_, anchor)| *anchor)
    }

    /// Forgets place `number`.
    pub fn drop_place(&mut self, number: u64) {
        if let Some(screen) = &mut self.screen {
            screen.places.retain(|(kept, _)| *kept != number);
        }
    }

    /// The command marks, in the order they were set.
    #[must_use]
    pub fn marks(&self) -> &[Anchor] {
        self.screen.as_ref().map_or(&[], |screen| &screen.marks)
    }

    /// Sets a command mark on the line holding row `row` of the last read,
    /// at the line's first row, or the first row kept of it, unless one is
    /// there already, and returns the mark there. The oldest mark goes past
    /// [`MARKS`]. Does nothing before the first read or on a row the memory
    /// does not keep.
    pub fn add_mark(&mut self, row: usize) -> Option<Anchor> {
        let screen = self.screen.as_mut()?;
        let index = screen.index(row)?;
        let first = line_start(&screen.rows, index);
        let mark = Anchor {
            row: isize_of(screen.skipped.saturating_add(first)),
            column: 0,
            line_hash: screen.rows.get(first)?.line_hash,
        };
        if !screen.marks.contains(&mark) {
            if screen.marks.len() >= MARKS {
                screen.marks.remove(0);
            }
            screen.marks.push(mark);
        }
        screen.newest_mark = Some(mark);
        Some(mark)
    }

    /// The rows lingering as the last read left them, by their numbers:
    /// none before a first read ("Lingering").
    #[must_use]
    pub fn lingering_ids(&self) -> Vec<LingerId> {
        self.screen
            .as_ref()
            .map_or_default(|screen| screen.lingering.iter().map(|row| row.id).collect())
    }

    /// The command mark [`TerminalMemory::add_mark`] set or returned last,
    /// where it is now: followed across reads as every mark is, and `None`
    /// once it is dropped, by a read or [`TerminalMemory::replace_mark`].
    #[must_use]
    pub fn newest_mark(&self) -> Option<Anchor> {
        self.screen.as_ref()?.newest_mark
    }

    /// Puts command mark `mark` at `to`, where its line was found when a
    /// command looked for it, or drops it with `None` ("Features and
    /// settings"). Does nothing when there is no such mark.
    pub fn replace_mark(&mut self, mark: Anchor, to: Option<Anchor>) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        let Some(at) = screen.marks.iter().position(|kept| *kept == mark) else {
            return;
        };
        if screen.newest_mark == Some(mark) {
            screen.newest_mark = to;
        }
        match to {
            Some(to) => {
                if let Some(kept) = screen.marks.get_mut(at) {
                    *kept = to;
                }
            }
            None => {
                screen.marks.remove(at);
            }
        }
    }

    /// Aligns `read` with the memory, and takes it as the memory's last
    /// read, unless [`Outcome::count_read`] leaves it to the caller or
    /// [`Outcome::blank`] says its screen shows no text; `report` is
    /// whether new output is reported, without which a lost read is left to
    /// the caller to start the memory again. What the last read left
    /// untrimmed is trimmed first ([`TerminalMemory::trim`]).
    pub fn read(&mut self, read: &Read, report: bool) -> Outcome {
        self.trim();
        let last_height = self.screen.as_ref().map(|screen| screen.height);
        let (width, height) = measure(&read.screen, &read.caret_line, last_height);
        let rows = split_rows(&read.text, width);
        let caret = caret_row(&rows, read);
        let shape = Outcome {
            caret,
            width,
            height,
            ..Outcome::default()
        };
        let Some(current) = self.screen.take() else {
            // A first read takes only the screen: when the document goes on
            // above it, it is read again with its history block, as the
            // read says it was asked, however many reads were lost between.
            let asked = match read.start {
                ReadStart::HistoryBlock { height } => height.get(),
                _ if read.above == 0 && !read.at_document_start => {
                    return Outcome {
                        history_block: true,
                        ..shape
                    };
                }
                ReadStart::First
                | ReadStart::Kept
                | ReadStart::Other
                | ReadStart::Refused
                | ReadStart::Counted { .. } => 0,
            };
            let next = Screen::fresh(rows, read, (width, height), asked);
            let outcome = Outcome {
                first: true,
                rows: vec![NewRow::New; next.rows.len()],
                lines: lines(&next.rows),
                ..shape
            };
            self.screen = Some(next);
            return outcome;
        };
        // A changed width or height rewraps every row: the memory starts
        // again ("Starting again").
        if (width, height) != (current.width, current.height) {
            return self.start_again(&current, rows, read, &shape);
        }
        // A read whose screen shows no text where the last read's had text
        // is a read between a program's clear and its reprint: it changes
        // nothing ("A read with no text"), where the next read starts
        // included, which the caller keeps as the last read placed it.
        if current.shows_text && !shows_text(&read.screen) {
            self.screen = Some(current);
            return Outcome {
                blank: true,
                ..shape
            };
        }
        let had_text = current.rows.iter().any(|row| !row.is_blank());
        let refused = !read.start.kept();
        let trusted = !refused && positions(&current, &rows, read);
        let aligned = align_read(&current, &rows, read, caret, trusted);
        let shape = Outcome {
            by_text: !trusted,
            rewritten: if refused {
                aligned.kept_text || aligned.paired
            } else {
                !trusted && aligned.fixed > aligned.place
            },
            ..shape
        };
        // Whether this is a different screen: nothing of the last read
        // survives, rows below the caret included, and the read's own screen
        // starts at the document's start, or the screen a new screen
        // replaced is back ("Screens", "The aside screen"). With neither,
        // it is a clear followed by more than a screen of output, a flood
        // past the buffer, or a program closing over history whose page kept
        // no row of the aside screen: a lost read.
        let nothing = had_text && !aligned.kept_text && !aligned.paired;
        if nothing && (read.alternate || self.aside_found(&rows)) {
            return self.screens(&current, rows, read, &shape);
        }
        // A lost read: a read that keeps nothing in any other case, or
        // positions not trusted, the start not refused, and nothing the
        // last read had at or above the caret kept, or kept equally well at
        // more than one place ("A lost read"). With new output reported, it
        // is handled within itself, but after a start that shrank, whose
        // rows above the read a count read counts first; without, the
        // caller starts the memory again.
        let lost = !trusted && !refused && had_text && (aligned.lost() || aligned.ambiguous);
        let at = ((width, height), caret);
        if nothing || lost {
            let (aligned, lost) = match read.start {
                _ if lost && aligned.ambiguous && report => (
                    align_screen(&current, (&rows, height), read, caret),
                    Lost::Uncounted,
                ),
                ReadStart::Counted { rows_above } => {
                    (all_new(aligned), Lost::About { above: rows_above })
                }
                _ if read.start == ReadStart::Refused || !report => {
                    self.screen = Some(current);
                    return Outcome {
                        count_read: true,
                        ..shape
                    };
                }
                ReadStart::First
                | ReadStart::HistoryBlock { .. }
                | ReadStart::Kept
                | ReadStart::Other
                | ReadStart::Refused => (all_new(aligned), Lost::MoreThan),
            };
            self.drop_aside(&aligned, read);
            let shape = Outcome {
                lost: Some(lost),
                by_text: true,
                ..shape
            };
            let (mut next, lingered) =
                remember(&current, (rows, &aligned, read), at, &mut self.next_linger);
            if !refused {
                keep_places(&mut next, &current, &aligned);
            }
            return self.finish(&current, (next, lingered), &aligned, &shape, Switch::None);
        }
        self.drop_aside(&aligned, read);
        let (next, lingered) =
            remember(&current, (rows, &aligned, read), at, &mut self.next_linger);
        self.finish(&current, (next, lingered), &aligned, &shape, Switch::None)
    }

    /// Whether the aside screen is in `rows` ([`Aside::found`]).
    fn aside_found(&self, rows: &[Row]) -> bool {
        self.aside.as_ref().is_some_and(|aside| aside.found(rows))
    }

    /// Drops the aside screen when `read`, aligned as `aligned`, kept
    /// something of the last read and its own screen does not start at the
    /// document's start: back in a shell with history, the screen it
    /// replaced is not coming back ("The aside screen").
    fn drop_aside(&mut self, aligned: &Aligned, read: &Read) {
        if (aligned.kept_text || aligned.paired) && !read.alternate {
            self.aside = None;
        }
    }

    /// Takes `read`, for which [`TerminalMemory::read`] asked for a count
    /// read, without that read, as when "report new output" is off and
    /// nothing is read that is not needed ("The read"): the memory starts
    /// again from it ("Starting again").
    pub fn restart(&mut self, read: &Read) -> Outcome {
        let last_height = self.screen.as_ref().map(|screen| screen.height);
        let (width, height) = measure(&read.screen, &read.caret_line, last_height);
        let rows = split_rows(&read.text, width);
        let caret = caret_row(&rows, read);
        let shape = Outcome {
            caret,
            width,
            height,
            ..Outcome::default()
        };
        if let Some(current) = self.screen.take() {
            return self.start_again(&current, rows, read, &shape);
        }
        let next = Screen::fresh(rows, read, (width, height), 0);
        let outcome = Outcome {
            first: true,
            rows: vec![NewRow::New; next.rows.len()],
            lines: lines(&next.rows),
            ..shape
        };
        self.screen = Some(next);
        outcome
    }

    /// The memory after a read aligned with `current`, as `next`, with the
    /// rows that started to linger, `lingered`, and the outcome.
    fn finish(
        &mut self,
        current: &Screen,
        (mut next, lingered): (Screen, Vec<(usize, LingerId)>),
        aligned: &Aligned,
        shape: &Outcome,
        switch: Switch,
    ) -> Outcome {
        // The read's first row continues a line from above it when the old
        // row it was did.
        let continued = match aligned.new.first() {
            Some(
                NewRow::Kept { from, .. } | NewRow::Grown { from } | NewRow::Rewritten { from, .. },
            ) => match *from {
                0 => current.continued,
                index => current
                    .rows
                    .get(index.saturating_sub(1))
                    .is_some_and(|row| row.wraps),
            },
            _ => false,
        };
        next.continued = continued;
        let skip = current.skipped;
        let kinds: Vec<NewRow> = aligned
            .new
            .iter()
            .map(|kind| match *kind {
                NewRow::Kept { from, moved } => NewRow::Kept {
                    from: from.saturating_add(skip),
                    moved,
                },
                NewRow::Grown { from } => NewRow::Grown {
                    from: from.saturating_add(skip),
                },
                NewRow::Rewritten { from, moved, alone } => NewRow::Rewritten {
                    from: from.saturating_add(skip),
                    moved,
                    alone,
                },
                other @ (NewRow::New | NewRow::Returned { .. } | NewRow::Shown) => other,
            })
            .collect();
        let lines = lines(&next.rows)
            .into_iter()
            .map(|mut line| {
                line.grew_from = grew_from(&line, &aligned.new, current, continued);
                line
            })
            .collect();
        let outcome = Outcome {
            rows: kinds,
            old: aligned.fates(current),
            lines,
            rotation: aligned.rotation,
            switch,
            continued,
            lingered,
            returned: aligned.returned.clone(),
            ..*shape
        };
        self.screen = Some(next);
        outcome
    }

    /// A read that keeps nothing of the last read and pairs nothing, a new
    /// screen ("Screens"): its visible rows are new and its rows above them
    /// silent. The places are dropped, and the last read's
    /// screen and history block are set aside with its command marks in
    /// place of any earlier aside screen, whose marks come back at their
    /// places when this read is that screen coming back ("The aside
    /// screen").
    fn screens(
        &mut self,
        current: &Screen,
        rows: Vec<Row>,
        read: &Read,
        shape: &Outcome,
    ) -> Outcome {
        let (width, height) = (shape.width, shape.height);
        let back = self.aside.take().filter(|aside| aside.found(&rows));
        self.aside = Some(Aside::of(current));
        let old = vec![OldRow::Gone { lingering: false }; current.total()];
        let mut next = Screen::fresh(rows, read, (width, height), current.height);
        if let Some(back) = back {
            next.keep_marks(&back.marks, None, back.total);
        }
        let screen = next.screen_start();
        let kinds = (0..next.rows.len())
            .map(|row| {
                if row < screen {
                    NewRow::Shown
                } else {
                    NewRow::New
                }
            })
            .collect();
        let outcome = Outcome {
            rows: kinds,
            old,
            lines: lines(&next.rows),
            switch: Switch::New,
            lost: None,
            // A new screen keeps no lingering row.
            lingered: Vec::new(),
            returned: Vec::new(),
            ..*shape
        };
        self.screen = Some(next);
        outcome
    }

    /// The memory started again from `read` ("Starting again"): every row's
    /// history begins afresh and nothing is aligned; each anchor is found
    /// by its line's text nearest its old place, or else a place is
    /// dropped, and a command mark
    /// keeps its place, counted from the read's end, to be found by its
    /// text when a command looks for it.
    fn start_again(
        &mut self,
        current: &Screen,
        rows: Vec<Row>,
        read: &Read,
        shape: &Outcome,
    ) -> Outcome {
        let mut next = Screen::fresh(rows, read, (shape.width, shape.height), current.height);
        let total = current.total();
        let found =
            |anchor: &Anchor| refind(*anchor, total, line_offset(current, anchor), &next.rows);
        next.places = current
            .places
            .iter()
            .filter_map(|(number, anchor)| Some((*number, found(anchor)?)))
            .collect();
        next.keep_marks(&current.marks, current.newest_mark, total);
        let outcome = Outcome {
            rows: vec![NewRow::New; next.rows.len()],
            old: vec![OldRow::Gone { lingering: false }; total],
            lines: lines(&next.rows),
            // Starting again keeps no lingering row.
            lingered: Vec::new(),
            returned: Vec::new(),
            ..*shape
        };
        self.screen = Some(next);
        outcome
    }
}

/// An anchor found again by its line's hash, on the line with it whose
/// first row is nearest its old place, counted from the end of a read of
/// `total` rows, in `rows`, at `offset`, its character position within its
/// line, which a resize keeps ("Starting again").
fn refind(anchor: Anchor, total: usize, offset: usize, rows: &[Row]) -> Option<Anchor> {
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
fn line_offset(memory: &Screen, anchor: &Anchor) -> usize {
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
type Pair = (usize, usize);

/// What aligning a read with one screen's memory gave. Old rows are counted
/// as the memory's rows are, from its first kept row.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent findings of one alignment"
)]
struct Aligned {
    new: Vec<NewRow>,
    old: Vec<OldRow>,
    /// Where a memory row that did not move is in the read: its index there
    /// less its index in the memory.
    fixed: isize,
    /// Where a memory row's place is in the read, as the read's start was
    /// placed: what an anchor above the last read keeps ("The review
    /// anchor").
    place: isize,
    rotation: usize,
    /// Whether a row with text the last read had at or above the caret was
    /// kept.
    kept_caret: bool,
    /// Whether a row with text of the memory was kept.
    kept_text: bool,
    /// Whether a row of the memory was paired as rewritten.
    paired: bool,
    /// Whether the last read's rows at or above the caret with text fit the
    /// read equally well at more than one place ("A lost read").
    ambiguous: bool,
    /// Whether the read started at the document's start, so a row the
    /// rotation carried above it left the buffer.
    left: bool,
    /// Whether the read's start was refused: the document shrank beneath the
    /// rows above the read, so an anchor there is found by its text ("The
    /// review cursor").
    refused: bool,
    /// Each row of the read that is a lingering row come back, by its
    /// index, with the number of the lingering row it is: the nearest with
    /// its text, chosen once ("Lingering").
    returned: Vec<(usize, LingerId)>,
}

impl Aligned {
    /// Whether the read keeps no row with text that the last read had at or
    /// above the caret ("The read"), which holds too when the last read had
    /// none.
    fn lost(&self) -> bool {
        !self.kept_caret
    }

    /// What became of each row of the last read, counted from its first:
    /// those `current` trimmed, held as hashes, moved by the rotation like
    /// any history row.
    fn fates(&self, current: &Screen) -> Vec<OldRow> {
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
struct How {
    /// Where a memory row that did not move is in the read.
    fixed: isize,
    /// Where a memory row's place is in the read.
    place: isize,
    rotation: usize,
    /// The memory's rows from which on rows are not history.
    history: usize,
    /// Whether the old rows' places in the read are free: found by their
    /// text, not by position ("Positions").
    free: bool,
    /// When only the visible screen is aligned, its first row in the read:
    /// the rows above it are history, not new ("A lost read").
    screen: Option<usize>,
}

/// Whether positions are trusted ("Positions"): the read's rows above the
/// last read's screen read exactly as the last read's history block did in
/// the same places, and at least one of them has text. When no row can be
/// compared, because the read has none above the last read's screen or the
/// last read had none there (a first read takes only the screen), they are
/// trusted.
fn positions(memory: &Screen, rows: &[Row], read: &Read) -> bool {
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
fn align_read(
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
fn commonest_shift(pairs: &[(usize, usize)], base: isize) -> isize {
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
fn keep_places(next: &mut Screen, memory: &Screen, aligned: &Aligned) {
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
fn all_new(mut aligned: Aligned) -> Aligned {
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
fn align_screen(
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
fn classify(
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
    // where a homed caret was (Dickson, 2026-10-25).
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
/// started to linger, each by its index in [`Outcome::old`] with the
/// number `next_linger` gave it.
fn remember(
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

/// An anchor on row `row` of `rows`, at `column` clamped to its text;
/// `None` when there is no such row.
fn anchor_at(rows: &[Row], row: usize, column: usize) -> Option<Anchor> {
    let found = rows.get(row)?;
    Some(Anchor {
        row: isize_of(row),
        column: column.min(found.text.chars().count()),
        line_hash: found.line_hash,
    })
}

/// A place after a read ("The review anchor and
/// following"): a kept row carries it to the row's new place, a rewritten
/// row keeps it with its column clamped to the row's text, and so does a
/// blank row written over in place, which the alignment, pairing no blank
/// row, finds gone; a gone row moves it to the nearest surviving row above,
/// or to the caret when nothing above survived; above the read, it moves
/// with the history, and a row there survives only while the buffer holds
/// it: not above a last read, `memory`'s, that started at the document's
/// start, nor above as many rows as the buffer holds above the read, when
/// `next`, the memory after the read, knows how many.
fn map_anchor(
    anchor: Anchor,
    memory: &Screen,
    aligned: &Aligned,
    fates: &[OldRow],
    next: &Screen,
    read: &Read,
) -> Option<Anchor> {
    let rows = &next.rows;
    let shift = aligned.fixed.saturating_sub(isize_of(memory.skipped));
    // Above the last read an anchor keeps its place ("The review anchor").
    let place = aligned.place.saturating_sub(isize_of(memory.skipped));
    // Above a refused start the rows are gone, the document having shrunk
    // beneath them: an anchor there is found again by its line's text
    // nearest its old place, or else goes to the caret ("The review
    // cursor").
    let above = |row: isize| row < isize_of(memory.skipped) || row.saturating_add(shift) < 0;
    if aligned.refused && above(anchor.row) {
        return refind(anchor, memory.total(), line_offset(memory, &anchor), rows).or_else(|| {
            next.caret
                .and_then(|caret| anchor_at(rows, caret.row, caret.column))
        });
    }
    // Where row `row` of the last read is now, when it survived.
    let surviving = |row: isize| -> Option<isize> {
        if aligned.refused && above(row) {
            return None;
        }
        let to = match placed(row) {
            Placed::Above if memory.at_document_start => return None,
            Placed::Above => row.saturating_add(place),
            Placed::Row(from) => match fates.get(from)? {
                OldRow::Kept(to) | OldRow::Rewritten(to) => return Some(isize_of(*to)),
                OldRow::Above => row.saturating_add(place),
                OldRow::Gone { .. } => {
                    let to = row.saturating_add(shift);
                    let written = memory.row(from).is_some_and(Row::is_blank)
                        && usize::try_from(to)
                            .is_ok_and(|to| aligned.new.get(to) == Some(&NewRow::New));
                    return written.then_some(to);
                }
                OldRow::Left => return None,
            },
        };
        // A read from the document's start holds every place there is: a
        // place above it left the buffer, and the nearest is its first row.
        Some(if read.at_document_start {
            to.max(0)
        } else {
            to
        })
    };
    let mut row = anchor.row;
    let found = loop {
        if let Some(to) = surviving(row) {
            break Some(to);
        }
        // Rows further above the read than one that left are gone too.
        if row < 0 {
            break None;
        }
        row = row.saturating_sub(1);
    };
    match found {
        Some(to) => match placed(to) {
            Placed::Row(row) if row < rows.len() => anchor_at(rows, row, anchor.column),
            Placed::Row(_) | Placed::Above => Some(Anchor { row: to, ..anchor }),
        },
        None => next
            .caret
            .and_then(|caret| anchor_at(rows, caret.row, caret.column)),
    }
}

/// A command mark after a read ("Features and settings"): within the read
/// it moves with its row, onto its line's first row when the row still
/// holds its line, and is dropped when its row is gone or rewritten; above
/// the read it keeps its place, `place` rows from where it was, unless the
/// read starts at the document's start and the place lies above it. A mark
/// kept by its place, after a new screen or the memory starting again, may
/// lie on a row of another line, and is found by its line's text when a
/// command looks for it.
fn map_mark(
    mark: Anchor,
    fates: &[OldRow],
    place: isize,
    (rows, at_document_start): (&[Row], bool),
) -> Option<Anchor> {
    let kept = |row: isize| (!at_document_start || row >= 0).then_some(Anchor { row, ..mark });
    let to = match placed(mark.row) {
        Placed::Above => return kept(mark.row.saturating_add(place)),
        Placed::Row(from) => match fates.get(from)? {
            OldRow::Kept(to) => *to,
            OldRow::Above => return kept(mark.row.saturating_add(place)),
            OldRow::Rewritten(_) | OldRow::Gone { .. } | OldRow::Left => return None,
        },
    };
    let first = line_start(rows, to);
    Some(if rows.get(first)?.line_hash == mark.line_hash {
        Anchor {
            row: isize_of(first),
            column: 0,
            line_hash: mark.line_hash,
        }
    } else {
        Anchor {
            row: isize_of(to),
            ..mark
        }
    })
}

/// The first row of the line holding row `row`.
fn line_start(rows: &[Row], row: usize) -> usize {
    let mut first = row;
    while let Some(above) = first.checked_sub(1)
        && rows.get(above).is_some_and(|row| row.wraps)
    {
        first = above;
    }
    first
}

/// The rows of row `row`'s line above it, nearest first, for a row of
/// `rows`.
fn line_above(rows: &[Row], row: usize) -> impl Iterator<Item = &Row> {
    rows.iter().take(row).rev().take_while(|row| row.wraps)
}

/// The rows of the line whose first row is row `first` of `rows`: those
/// up to the first that does not wrap, or to the last.
fn line_from(rows: &[Row], first: usize) -> impl Iterator<Item = &Row> + Clone {
    let mut wrapped = true;
    rows.iter().skip(first).take_while(move |row| {
        let in_line = wrapped;
        wrapped = row.wraps;
        in_line
    })
}

/// The column along its line of `column` in row `row` of `rows`, in
/// characters from the line's first row, as the reading rules count a
/// caret.
fn line_column(rows: &[Row], row: usize, column: usize) -> usize {
    line_above(rows, row)
        .map(|row| row.text.chars().count())
        .sum::<usize>()
        .saturating_add(column)
}

/// Whether the line whose first row is new row `to`, with the caret at
/// `column` along it, was written where the line whose first row is old
/// row `first` was, with the caret at `from` along it, rather than being
/// that line rewritten: it only lost text, compared whole without spaces,
/// while the caret moved forward over text both lines show unchanged in
/// the same columns, as a clear writes its prompt where a homed caret was
/// ("The alignment"; Dickson, 2026-10-25).
fn written_past(
    (old, first, from): (&[Row], usize, usize),
    (rows, to, column): (&[Row], usize, usize),
) -> bool {
    if column <= from {
        return false;
    }
    let old_text = line_text(line_from(old, first));
    let new_text = line_text(line_from(rows, to));
    let cells = |text: &str| {
        text.chars()
            .chain(std::iter::repeat(' '))
            .skip(from)
            .take(column.saturating_sub(from))
            .collect::<String>()
    };
    crate::lost_text(&old_text, &new_text) && cells(&old_text) == cells(&new_text)
}

/// The lines of `rows`, without their growth, which [`grew_from`] adds.
fn lines(rows: &[Row]) -> Vec<Line> {
    let mut lines = Vec::with_capacity(
        rows.iter()
            .filter(|row| !row.wraps)
            .count()
            .saturating_add(1),
    );
    let mut first = 0;
    // The first row of the line the loop is in.
    let mut start = None;
    for (at, row) in rows.iter().enumerate() {
        let line_start = *start.get_or_insert(row);
        let end = at.saturating_add(1);
        if row.wraps && end < rows.len() {
            continue;
        }
        start = None;
        // A line's last row has no padding, so a one-row line's text is
        // its row's; a longer line's is its rows' joined, the stretch they
        // make up together while they are still in the string they were
        // split into, and its hash is the one each row has as its line's.
        let (text, line_hash) = if at > first {
            let line_rows = rows.iter().take(end).skip(first);
            let text = line_start
                .text
                .through(line_rows.clone().skip(1).map(|row| &row.text))
                .filter(|text| crate::trim_padding(text).len() == text.len())
                .unwrap_or_else(|| Text::from(line_text(line_rows)));
            (text, line_start.line_hash)
        } else {
            (row.text.clone(), row.hash)
        };
        lines.push(Line {
            rows: first..end,
            hash: line_hash,
            text,
            grew_from: None,
        });
        first = end;
    }
    lines
}

/// The text of a line's rows, joined, padding left out.
fn line_text<'a>(rows: impl Iterator<Item = &'a Row> + Clone) -> String {
    let mut joined = String::with_capacity(rows.clone().map(|row| row.text.len()).sum());
    for row in rows {
        joined.push_str(&row.text);
    }
    joined.truncate(crate::trim_padding(&joined).len());
    joined
}

/// Whether `line` only gained at its end since the last read: its first
/// row is an old row that started a line, or for a line continued from
/// above the read the row that started its part in the old read, kept or
/// grown where it was, and its text begins with that line's and is longer.
/// `kinds` count old rows as `memory`'s rows are.
fn grew_from(line: &Line, kinds: &[NewRow], memory: &Screen, continued: bool) -> Option<usize> {
    let old = &memory.rows;
    let (NewRow::Kept { from, moved: false }
    | NewRow::Grown { from }
    | NewRow::Rewritten {
        from, moved: false, ..
    }) = *kinds.get(line.rows.start)?
    else {
        return None;
    };
    let starts = match from.checked_sub(1) {
        None => !memory.continued,
        Some(above) => !old.get(above)?.wraps,
    };
    if !(starts || continued && line.rows.start == 0) {
        return None;
    }
    let end = (from..old.len())
        .find(|&at| old.get(at).is_some_and(|row| !row.wraps))
        .unwrap_or(old.len().saturating_sub(1));
    let was = line_text(old.get(from..=end)?.iter());
    (!was.is_empty() && line.text.len() > was.len() && line.text.starts_with(&was))
        .then_some(was.len())
}

/// The screen's width and height ("Rows and the width"). Every line's
/// padded length is a whole number of rows, except Windows Terminal's last
/// row of the buffer, cut one cell short ("The terminals"), so the width
/// is the narrowest of the screen's lines but its last, in cells. When each
/// of those lines wraps, the narrowest is more than a row, so the caret's
/// row, which the read gives as one row, is taken instead when its length,
/// or one cell more if it is the row Windows Terminal cuts, fits every
/// line; when both fit, the one that gives the screen the height it had
/// at the last read.
fn measure(screen: &str, caret_row: &str, last_height: Option<usize>) -> (usize, usize) {
    let screen = screen.strip_suffix("\r\n").unwrap_or(screen);
    let lines: Vec<usize> = screen.split("\r\n").map(crate::cell_width).collect();
    let (last, others) = lines
        .split_last()
        .map_or((0, &[][..]), |(last, others)| (*last, others));
    let height = |width: usize| -> usize {
        lines
            .iter()
            .map(|&cells| cells.div_ceil(width).max(1))
            .sum()
    };
    let fits = |width: usize| {
        width > 0
            && others
                .iter()
                .all(|cells| cells.checked_rem(width) == Some(0))
            && (last.checked_rem(width) == Some(0)
                || last.saturating_add(1).checked_rem(width) == Some(0))
    };
    let caret = crate::cell_width(caret_row.strip_suffix("\r\n").unwrap_or(caret_row));
    let fitting: Vec<usize> = [caret, caret.saturating_add(1)]
        .into_iter()
        .filter(|&width| caret > 0 && fits(width))
        .collect();
    let width = fitting
        .iter()
        .copied()
        .find(|&width| Some(height(width)) == last_height)
        .or_else(|| fitting.first().copied())
        .or_else(|| others.iter().copied().filter(|&cells| cells > 0).min())
        .unwrap_or(last);
    if width == 0 {
        return (0, lines.len());
    }
    (width, height(width))
}

/// The rows of a read's text: its lines split at line breaks, each into
/// rows of `width` cells as it was padded, padding left out ("Rows").
fn split_rows(text: &ReadText, width: usize) -> Vec<Row> {
    // A text ending in a line break ends with an empty line of no padding,
    // which is not a row.
    let mut lines = text.lines().peekable();
    let mut first = true;
    let lines = std::iter::from_fn(move || {
        let line = lines.next()?;
        if !first && line == ("", 0) && lines.peek().is_none() {
            return None;
        }
        first = false;
        Some(line)
    });
    let rows = text
        .lengths
        .iter()
        .map(|&(count, length)| {
            let (count, length) = (
                usize::try_from(count).unwrap_or(usize::MAX),
                usize::try_from(length).unwrap_or(usize::MAX),
            );
            count.saturating_mul(length.div_ceil(width.max(1)).max(1))
        })
        .fold(0usize, usize::saturating_add);
    split_lines(lines, rows, width)
}

/// The rows of `lines`, each a line's text and how many spaces padded it,
/// with room for about `rows` of them: each line split into rows of
/// `width` cells, padding trimmed from each line's last row only ("Rows").
fn split_lines<'a>(
    lines: impl Iterator<Item = (&'a str, usize)>,
    rows: usize,
    width: usize,
) -> Vec<Row> {
    let mut rows = Vec::with_capacity(rows);
    // The texts of the rows split since the last string was made, one
    // after another, and each such row as where its text is in them, its
    // hash, whether it wraps, and its line's hash; made into a string
    // shared by those rows once they hold about `SHARED` bytes or are
    // `SHARED_ROWS` rows, at the end of a line.
    let mut joined = String::with_capacity(SHARED);
    let mut pending: Vec<(Range<usize>, u64, bool, u64)> = Vec::with_capacity(SHARED_ROWS);
    let mut pieces = Vec::new();
    let mut flush = |joined: &mut String, pending: &mut Vec<(Range<usize>, u64, bool, u64)>| {
        let whole: Arc<str> = Arc::from(joined.as_str());
        rows.extend(
            pending
                .drain(..)
                .map(|(range, hash, wraps, line_hash)| Row {
                    text: Text::within(&whole, range),
                    hash,
                    wraps,
                    line_hash,
                    redrawn: false,
                }),
        );
        joined.clear();
    };
    for (line, spaces) in lines {
        // Padding is the spaces after the line's last character ("Rows"):
        // a wrapped row keeps the spaces where it wrapped, but not those
        // after the line's last character, so each row ends at the first of
        // them at the latest.
        let text = crate::trim_padding(line);
        row_pieces(line, text, spaces, width, &mut pieces);
        // At least one piece, as `row_pieces` makes.
        let last = pieces.len().saturating_sub(1);
        let line_hash = hash(text);
        for (at, &piece) in pieces.iter().enumerate() {
            // A line of one row is that row's text.
            let row_hash = if last == 0 { line_hash } else { hash(piece) };
            let start = joined.len();
            joined.push_str(piece);
            pending.push((start..joined.len(), row_hash, at < last, line_hash));
        }
        if joined.len() >= SHARED || pending.len() >= SHARED_ROWS {
            flush(&mut joined, &mut pending);
        }
    }
    if !pending.is_empty() {
        flush(&mut joined, &mut pending);
    }
    rows
}

/// About how many bytes of rows' text one string holds when a read is
/// split ([`split_rows`]): enough that a read of a full history is a few
/// dozen allocations, and few enough that none is so large that the heap
/// gives it pages of its own, which it then fills and frees at a cost of
/// about 120 microseconds for each megabyte (measured on 2026-10-25).
const SHARED: usize = 1 << 16;

/// About how many rows one string holds when a read is split
/// ([`split_rows`]): a read of short rows makes a string for each of these,
/// so that the rows waiting for their string stay a few tens of kilobytes,
/// which the heap does not hand back to the system between reads.
const SHARED_ROWS: usize = 1 << 10;

/// The lines of `text`, split at each line break (`\r\n`) as
/// `str::split("\r\n")` splits it, each break found by searching for its
/// line feed, which is faster than searching for the pair; past a line feed
/// alone, which a terminal's text rarely holds, the pair is searched for.
fn crlf_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let whole = rest?;
        let crlf = whole
            .split_once('\n')
            .and_then(|(before, after)| Some((before.strip_suffix('\r')?, after)));
        let (line, after) = match crlf.or_else(|| whole.split_once("\r\n")) {
            Some((line, after)) => (line, Some(after)),
            None => (whole, None),
        };
        rest = after;
        Some(line)
    })
}

/// One line of a read, `line` followed by `spaces` spaces of padding,
/// split into rows of `width` cells, padding kept, as the text of each row
/// in `text`, the line without its padding, into `pieces`: at least one
/// row, empty for an empty line. The padding is counted, never copied: a
/// row in it holds nothing of `text`.
fn row_pieces<'a>(
    line: &str,
    text: &'a str,
    spaces: usize,
    width: usize,
    pieces: &mut Vec<&'a str>,
) {
    pieces.clear();
    // Each row is the next `length` bytes of the padded line: as many of
    // them as `text` still holds, which ends on a character boundary of
    // the line, so only a row reaching into the padding is cut short.
    let mut rest = text;
    let mut row = |length: usize| {
        let (piece, after) = rest.split_at(rest.floor_char_boundary(length));
        pieces.push(piece);
        rest = after;
    };
    let length = line.len().saturating_add(spaces);
    // No character takes more cells than its UTF-8 bytes (only ASCII takes
    // one byte, and none takes more than two cells), so a line of no more
    // bytes than the width is one row, as a padded line is.
    if length <= width || width == 0 {
        row(length);
    } else if line.is_ascii() {
        // Every printable ASCII character takes one cell, as does a space.
        let mut at: usize = 0;
        loop {
            let end = at.saturating_add(width).min(length);
            row(end.saturating_sub(at));
            at = end;
            if at >= length {
                break;
            }
        }
    } else if line.bytes().max().is_some_and(|byte| byte < 0xe0)
        && line.chars().count().saturating_add(spaces) <= width
    {
        // Every character below U+0800, which UTF-8 writes with no byte of
        // 0xE0 or more, takes at most one cell, so a line of no more such
        // characters than the width is one row: Latin, Greek, Cyrillic,
        // Hebrew and Arabic text.
        row(length);
    } else {
        let (mut start, mut cells): (usize, usize) = (0, 0);
        let padding = (line.len()..length).map(|at| (at, ' '));
        for (at, c) in line.char_indices().chain(padding) {
            let cell = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if width > 0 && cells.saturating_add(cell) > width && at > start {
                row(at.saturating_sub(start));
                (start, cells) = (at, 0);
            }
            cells = cells.saturating_add(cell);
        }
        row(length.saturating_sub(start));
    }
}

/// The caret's row in `read`, split into `rows`: from how many rows the
/// caret's row and those below it hold, unless that row is another row
/// than the caret's as the read gave it, neither text starting with the
/// other. A read is several calls, so a program writing between the
/// text's and the caret's leaves the caret counted from a document end
/// the text does not reach, and such a read has no caret; the same row
/// grown or cut at its end between them, or the console host's empty row
/// past a pending wrap, is still the caret's ("The read").
fn caret_row(rows: &[Row], read: &Read) -> Option<usize> {
    let to_end = usize::try_from(read.caret_rows_to_end).ok()?;
    let row = rows.len().checked_sub(to_end).filter(|_| to_end > 0)?;
    let (counted, shown) = (
        crate::trim_padding(&rows.get(row)?.text),
        crate::trim_padding(&read.caret_line),
    );
    (counted.starts_with(shown) || shown.starts_with(counted)).then_some(row)
}

/// The rows of `text`, a read's text from a row's start, split as the
/// memory splits a read ("Rows"): its lines split at line breaks, each
/// into rows of `width` cells, padding trimmed from each line's last row
/// only. For a caller that reads rows the memory does not keep, such as the
/// history above them, at the width a read found.
#[must_use]
pub fn rows_of(text: &str, width: usize) -> Vec<Row> {
    let text = text.strip_suffix("\r\n").unwrap_or(text);
    let rows = text
        .len()
        .checked_div(width.saturating_add(2))
        .unwrap_or(0)
        .saturating_add(1);
    split_lines(crlf_lines(text).map(|line| (line, 0)), rows, width)
}

/// Whether a read's screen shows text: anything but padding, line breaks
/// and other white space ("A read with no text"). The one test of it, for
/// the memory, which takes a read whose screen shows no text where the last
/// read's did as one between a program's clear and its reprint, and for the
/// caller that keeps where the next read starts.
#[must_use]
pub fn shows_text(screen: &str) -> bool {
    !crate::trim_padding(screen).trim().is_empty()
}

/// A 64-bit hash of `text`: the same in every process and build, so hashes
/// kept in the memory compare across reads. It takes the text eight bytes
/// at a time, read as little-endian words: each word is mixed into the hash
/// by a 64 by 64 to 128-bit multiplication whose two halves are folded
/// together, the length mixed in first and a last multiplication spreading
/// every bit over the result.
#[must_use]
pub fn hash(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let mut hash = fold(length ^ HASH_SEED, HASH_FACTOR);
    let (words, rest) = bytes.as_chunks::<8>();
    for word in words {
        hash = fold(hash ^ u64::from_le_bytes(*word), HASH_FACTOR);
    }
    if !rest.is_empty() {
        let mut eight = [0; 8];
        for (slot, byte) in eight.iter_mut().zip(rest) {
            *slot = *byte;
        }
        hash = fold(hash ^ u64::from_le_bytes(eight), HASH_FACTOR);
    }
    fold(hash ^ HASH_SEED, HASH_FINISH)
}

/// The constants of [`hash`], numbers with their bits spread evenly: the
/// first 64 bits of the fractional parts of the golden ratio, the square
/// root of 2 and the square root of 3, the two factors odd.
const HASH_FACTOR: u64 = 0x9e37_79b9_7f4a_7c15;
const HASH_SEED: u64 = 0x6a09_e667_f3bc_c908;
const HASH_FINISH: u64 = 0xbb67_ae85_84ca_a73b;

/// The 128-bit product of `a` and `b`, its high and low halves combined
/// by exclusive or.
fn fold(a: u64, b: u64) -> u64 {
    // Never wraps: a product of two 64-bit numbers fits in 128 bits.
    let product = u128::from(a).wrapping_mul(u128::from(b));
    let high = u64::try_from(product >> 64).unwrap_or(u64::MAX);
    let low = u64::try_from(product & u128::from(u64::MAX)).unwrap_or(u64::MAX);
    high ^ low
}

/// What a row of the last read the alignment has not kept yet is.
const GONE: OldRow = OldRow::Gone { lingering: false };

/// Whether `rows` has row `at` and it has text.
fn has_text(rows: &[Row], at: usize) -> bool {
    rows.get(at).is_some_and(|row| !row.is_blank())
}

/// The indices of `rows` with text, in order.
fn text_rows(rows: &[Row]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, row)| !row.is_blank())
        .map(|(at, _)| at)
        .collect()
}

/// The hashes of the rows of `rows` at `indices`, in order.
fn hashes<'a>(rows: &'a [Row], indices: &'a [usize]) -> impl Iterator<Item = u64> + 'a {
    indices
        .iter()
        .filter_map(|&at| rows.get(at))
        .map(|row| row.hash)
}

/// Whether old row `from` of `old` and new row `to` of `rows` have the same
/// text, as their hashes say.
fn same_hash(old: &[Row], from: usize, rows: &[Row], to: usize) -> bool {
    matches!((old.get(from), rows.get(to)), (Some(old), Some(new)) if old.hash == new.hash)
}

/// Where a row counted from a read's first row lies.
#[derive(Clone, Copy)]
enum Placed {
    /// Above the read.
    Above,
    /// At this row of it.
    Row(usize),
}

/// Where `row`, counted from a read's first row, lies: a row at or below
/// the first is its own distance from it.
const fn placed(row: isize) -> Placed {
    if row < 0 {
        Placed::Above
    } else {
        Placed::Row(row.unsigned_abs())
    }
}

fn isize_of(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

#[cfg(test)]
thread_local! {
    /// How many votes [`screen_shift`] took on this thread, for the tests.
    static VOTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
