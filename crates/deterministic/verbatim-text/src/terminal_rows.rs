//! The memory of a terminal's rows and the alignment of each read against
//! it: what each row of a read is (new, kept and from where, grown,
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
//!
//! A name in quotation marks here and in this module's files, such as
//! ("Lingering"), is a rule or a heading of the old product's terminal model,
//! `legacy:books/dev/src/explanation/design/terminal-model.md`.

mod align;
mod anchors;
mod classify;
mod hashing;
mod matching;
mod memory;
mod splitting;
mod text;

use std::ops::Range;

use anchors::line_column;
pub use hashing::{hash, rows_of, shows_text};
use matching::{isize_of, refind};
pub use memory::TerminalMemory;
use splitting::caret_row;
pub use text::{ReadText, Text};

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
        let caret = ReadCaret::of(&rows, caret_row(rows.len(), read.caret_rows_to_end), read);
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

#[cfg(test)]
mod tests;
