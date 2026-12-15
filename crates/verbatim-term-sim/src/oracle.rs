//! The oracle (`books/dev/src/explanation/design/terminal-model.md`, "Testing"): invariants over
//! the simulated terminal's ground truth that any reader of terminals must
//! keep, whatever the stream did, checked over random streams, every short
//! stream of a small alphabet, and the recorded corpus. The oracle judges;
//! it never drives a rule.
//!
//! A reader implements [`Reader`]: it chooses each read's [`Query`], is
//! given what the read answered, and reports what it would say and what it
//! withholds ([`Heard`]). [`observe`] reads a terminal with the reader once
//! before anything is written, as a reader starts watching a terminal, then
//! writes a stream into it and reads it after each chunk, and then, once
//! the quiet period has passed with nothing more written, reads it a last
//! time; it records each read's rows and the main buffer's rows as they
//! truly are ([`Observation`]). [`check`] lists every [`Violation`].
//!
//! The oracle judges by text, as a reader can observe it, never by the
//! hidden identity of the row a program wrote to. A line of a read is a row
//! of the main buffer that the row above does not wrap onto, and the rows
//! after it while each wraps onto the next, its text their text joined
//! with the padding after its end left out; only lines with text count.
//! The main screen of a read is the main buffer from its first row to the
//! document's end, history included, whatever the read's own text covered,
//! since a reader chooses where its reads start. A line is new at a read
//! on the main screen when no earlier read showed a line with its text,
//! anywhere on the main screen or in what the read showed of the alternate
//! screen, which a reader cannot always tell from the main one ("Screens"),
//! leaving out the rows of only spaces at its start, which show nothing
//! (the console host joins a row filled with spaces to the line below it).
//! A line whose start left a full history (the buffer's first row
//! continuing a line rotated out) is new only when its text ends no line
//! shown before. A line whose start is above the read's first row is
//! reported by naming the read's first row, with the text of its part in
//! the read; it is new or not by its whole text.
//!
//! A reason is accepted when any explanation consistent with what the
//! reads showed makes it true (principle 5). Rows of the history keep their
//! text and move only by the rotation, while a program may write any text
//! on any row of the screen and move the screen's rows anywhere, so an
//! explanation is a rotation that keeps every row the last read showed
//! above its screen where the read now shows it with its text, and any
//! pairing of the screen's rows. The smallest such rotation, which keeps
//! the most of the last read in the buffer, places a line at the last read
//! on the main screen: its first row's coordinate now plus that rotation.
//! A line of the last read that this rotation does not take out of the
//! buffer and that is no longer shown as often has vanished: it was
//! replaced, erased or moved away, and under some pairing it is the row a
//! new line was written over. Each vanished line justifies one change, a
//! redrawn row's speech, a spinner, an unfinished word or a volatile row,
//! matched one to one with the most claims justified. A line's place is
//! its first row's row on the screen, counted from the screen's top
//! (negative in the history). A row's text is its text with the padding,
//! the spaces after its line's last character, left out, so a row that
//! wraps onto a row with text keeps the spaces at its end ("Rows").
//!
//! The invariants, as checked:
//!
//! - Every silence is accounted for. Every new line is, at that read,
//!   reported with its new text (see [`Spoken`] for what each report must
//!   say) or withheld with a [`Reason`] whose premise some consistent
//!   explanation makes true (see [`Reason`] for each). A hold is then
//!   resolved, before the last read is checked, by a report at the same or
//!   a later read that says the held text's line (a line, a summary's
//!   count, growth that completes it, or a redrawn row's speech covering
//!   its change from the vanished line it was matched to, or the held line
//!   spoken as last read covering that change after it left the read), or
//!   by its text being replaced while unreported: no line on the main
//!   screen shows it any more, or the alternate screen came up without it.
//!   A report merely naming the row resolves nothing. Lines written and
//!   erased between two reads, and lines that left a full history or a
//!   scroll region between two reads, are never shown to a read, so nothing
//!   accounts for them. A reason given for a line that is not new is not
//!   checked, since such a line needs none, and nothing is checked on the
//!   alternate screen.
//! - A line is reported once while its text stays on the screen: a line or
//!   a summary's count is repeated when as many lines with its text were
//!   reported, at reads that each showed at least that many, as the read
//!   shows; a line of the last read that the full history rotated out since,
//!   or that was erased with the history, no longer counts. While the
//!   alternate screen is up, the main screen's lines are
//!   on the screen only as often as the alternate screen shows their text.
//!   Among the new lines of one read, those reported as lines or in
//!   summaries are reported top to bottom.
//! - Everything reported is text the read shows: a line is exactly the
//!   line, or its part in the read, starting at the row it names, padding
//!   left out; growth and a redrawn row's speech are part of that line; and
//!   every report, each row a summary counts and each row withheld, names
//!   the first row of a line of the read, or the read's first row.
//! - For every row on the screen whose text is on exactly one row of each
//!   of two reads in a row, a reader that reports where rows went maps it
//!   to the row with that text, unless the screen switched between them.
//!   A switch is the alternate screen opening or closing, or what a reader
//!   cannot tell from one ("Screens"): the history going away, so the
//!   screen starts at the document's start, or coming back after that.
//! - Padding is never reported: a report that matches the read only with
//!   the spaces after a line's last character is told apart from one that
//!   does not match at all.
//! - A reader with a review position keeps it on its text: when the text
//!   of the row it was on at one read is on exactly one row of that read
//!   and of the next, on the screen in both and with no switch between
//!   them, it is on that row; and it is always on a row of the document:
//!   of the read, or of the history above it down to the document's first
//!   row. No key is ever pressed and following is never on in the oracle's
//!   streams.
//!
//! What redrawn rows, keys, lists and colours say is decided speech, not a
//! property of the stream, so it is tested by unit tests that state a
//! stream and its speech, never here.

mod judge;
mod lines;
mod moved;
mod spoken;
mod streams;

use std::ops::Range;

use crate::conformance::Stream;
use crate::{Query, Refused, RowId, Snapshot, Terminal};

pub use judge::check;
pub use streams::{
    Op, PIECES, STATUSES, Size, TINY_ALPHABET, WORDS, every_stream, random_config, random_op,
    random_steps, stream,
};

/// A row of a read as it truly is: its identity, its text as the read
/// gives it (padding included), and whether its line wraps onto the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The row's identity, which the oracle uses only to know whether a
    /// held row left the buffer, and whether a row a reader kept is a copy
    /// of its text ([`Limit::Rewritten`]).
    pub id: RowId,
    /// Its cells' characters as the read's text gives them.
    pub text: String,
    /// Whether its line continues onto the next row.
    pub wraps: bool,
}

/// Something a reader would say after a read. Each report names the row
/// its line starts on, counted from 0 at the read text's first row, the
/// text split at its line breaks and every width's worth of characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spoken {
    /// A line spoken as new output, as the read shows it, padding left
    /// out. A line still being written is reported once, here, and what it
    /// gains later as [`Spoken::Growth`].
    Line {
        /// The row the line starts on.
        row: usize,
        /// What is spoken.
        text: String,
    },
    /// What a line has gained since the last read on the main screen. It
    /// says the line's new text when what was reported of the line it grew
    /// from (a line of the last read on the main screen whose text begins
    /// this one's, or, for a line whose start left the buffer, the longest
    /// end of a line reported whole that begins it), with this growth and
    /// any before it at this read, is the whole line; when it is only the
    /// line's start, the line must also be withheld. A line withheld as a
    /// spinner or as having lost text counts as reported whole. Growth also
    /// says the line's new text when it completes the line from what was
    /// said of a line withheld as having lost text (see
    /// [`Reason::LostText`]).
    Growth {
        /// The row the line starts on.
        row: usize,
        /// What is spoken.
        text: String,
    },
    /// Speech about a row rewritten, such as the words that changed. It
    /// says the line's new text when a vanished line (see the module's
    /// documentation) had other text and the speech is a part of the line
    /// that covers every character from the first that differs from that
    /// text to the last, counted from the line's end, or, when the line only
    /// lost characters, a part that touches where they were. So a row that
    /// had no text, or speech of a letter of a changed word, says nothing
    /// new. When the vanished line was withheld as having lost text, the
    /// change may instead be counted from what was said of it (see
    /// [`Reason::LostText`]).
    Redrawn {
        /// The row the line starts on.
        row: usize,
        /// What is spoken.
        text: String,
    },
    /// A flood's summary: the lines starting on `rows` are counted, not
    /// spoken.
    Summary {
        /// The rows whose lines the summary counts.
        rows: Range<usize>,
    },
    /// A line held at an earlier read that left the read before it was
    /// spoken, spoken as it was last read. It names no row; it resolves a
    /// hold still unresolved whose change from the vanished line it was
    /// matched to it covers, and with none, it must be the end of a line an
    /// earlier read showed.
    Held {
        /// What is spoken.
        text: String,
    },
}

/// Why a reader withholds a new line, each the silence of a reading rule
/// of `books/dev/src/explanation/design/terminal-model.md`, with the premise the oracle checks,
/// accepted when some explanation consistent with the reads makes it true
/// (see the module's documentation). Two are holds, which the same or a
/// later read must resolve, the last read, taken after the quiet period,
/// included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A hold: a volatile row is not spoken while it changes, and is
    /// spoken once it settles ("Volatile rows"). Premise: the row changed
    /// at an earlier read and changes again under some consistent pairing:
    /// a vanished line's text is one that appeared at an earlier read on
    /// the main screen while a line vanished there, so that it could be
    /// that line's row changed; each vanished line justifies one claim.
    Volatile,
    /// A hold: a growing line's unfinished last word waits for the line to
    /// grow past it, the cursor to leave, or the quiet period ("Growing
    /// lines"). Premise: the line grew: a vanished line's text begins this
    /// one's and is shorter, each such line justifying one claim.
    UnfinishedWord,
    /// A hold: a row a key changed away from the caret waits while keys
    /// keep coming, and is spoken once they pause ("Rows the keys own"). Premise: a
    /// key was pressed; the oracle's streams press none, so this premise is
    /// never true yet.
    HeldForKeys,
    /// A spinner's symbol replaced alone is silent ("Changed rows").
    /// Premise: a vanished line differs from this one in exactly one
    /// character, neither the old nor the new one a letter or a digit, so a
    /// counter's tick is not a spinner; each such line justifies one
    /// claim.
    Spinner,
    /// A row that only lost text is silent, as a list entry that lost its
    /// marker or a wrapped line whose last row was erased ("New text").
    /// Premise: the row shows a part of what an earlier read showed there:
    /// compared without spaces, the line covering its row at the last read
    /// on the main screen, placed by the smallest consistent rotation (see
    /// the module's documentation), or a vanished line, as when a line is
    /// split in two, contains this one's text and is longer. What was reported of
    /// each such longer line is what was said of this one, kept while a
    /// line with its text is shown: when the line gains text again, the
    /// text it gets back is not new, so a redrawn row's speech or growth
    /// says the line's new text when it says what the line gained beyond
    /// what was said of it.
    LostText,
    /// A limit ("Limits"): text erased and written back within the time a
    /// gone row lingers is silent, wherever it comes back on the screen,
    /// as a wrapped line's last row printed again as a line of its own.
    /// Precondition: compared without spaces, the line's text is a part of
    /// a line an earlier read showed on the main screen that vanished at a
    /// read since.
    WrittenBack,
}

/// A case `books/dev/src/explanation/design/terminal-model.md` lists under "Limits", which a
/// reader states at a read for the oracle to accept what it causes there,
/// and only when the limit's precondition holds in the ground truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// A screen that shows no text is taken for a program between its
    /// clear and its reprint, so a screen a program really left blank is not
    /// noticed until text appears on it ("A read with no text"). The new
    /// lines of the read, such as those a clear pushed into the history,
    /// need not be reported at it, and are judged as new at the first later
    /// read whose screen shows text.
    /// The next read is judged against the read before the blank one, and a
    /// hold that only blank reads follow is left to the reader's timer,
    /// which reads do not run.
    /// Precondition: no row of the screen the read shows, main or
    /// alternate, shows text.
    BlankScreen,
    /// With a full history, a read over repeated rows found the last
    /// read's rows by their text and may miss, repeat or misplace a line
    /// for that read ("Limits"). A missed or repeated line, a misplaced row
    /// or a moved review position is accepted at the read only when the
    /// buffer moved since the last read and the last read's rows with text
    /// fit the main screen equally well at more than one place, or the
    /// line's text is not unique in the main buffer, its history included.
    RepeatedText,
    /// A lost read counted, rather than spoke, the new lines above it, or
    /// above the visible screen when it aligned only that screen ("A lost
    /// read"). Such a missed line is accepted only above the visible screen,
    /// and when the buffer moved since the last read by more than the read
    /// covered: at least a screen's rows left the buffer.
    LostRead,
    /// A program that erases the history and prints it again, as Pi's
    /// regular mode on Control+O, is heard only within the last read's
    /// reach: what it printed above the read is not heard ("Limits"). Such
    /// a missed line is accepted only above the read's first row when rows
    /// were erased from the buffer's front with the history since the last
    /// read; or above a row the reader took for a row of the last read
    /// that left the buffer since, the row taken being a copy of its text:
    /// output repeating the last read's text lower down, its screen's rows
    /// included, reads exactly as a history printed again longer.
    Rewritten,
}

/// A line a reader withholds at a read, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Withheld {
    /// The row the line starts on, counted as a report's row is.
    pub row: usize,
    /// Why it is not spoken.
    pub reason: Reason,
}

/// What a reader would say after one read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// What it says, in order.
    pub spoken: Vec<Spoken>,
    /// The lines it does not speak, and why.
    pub withheld: Vec<Withheld>,
    /// Where it thinks each row of its previous read went: for each of
    /// those rows, the row of this read it became, or `None` for a row it
    /// thinks gone. `None` when the reader tracks no movement.
    pub moved: Option<Vec<Option<usize>>>,
    /// The row of this read its review position is on after the read,
    /// counted from the read's first row, negative above it in the
    /// history; `None` when it has none.
    pub review: Option<isize>,
    /// The listed limits the reader states at this read.
    pub limits: Vec<Limit>,
}

/// A reader's answer to a read.
#[derive(Clone, Debug)]
pub enum Reply {
    /// What it would say.
    Heard(Heard),
    /// Read again at once with this query, before anything more is
    /// written, as a reader takes a count read when a read after a start
    /// that shrank keeps no row of its last read
    /// (`books/dev/src/explanation/design/terminal-model.md`, "A lost read").
    Again(Query),
}

/// A reader of terminals under test: given each read's snapshot and its
/// own memory, it says what it would speak.
pub trait Reader {
    /// The query for the next read.
    fn query(&self) -> Query;

    /// One read's answer, and what the reader makes of it.
    fn read(&mut self, read: &Result<Snapshot, Refused>) -> Reply;

    /// The quiet period has passed since the last write, longer than any
    /// hold waits, and nothing more will be written: the read that follows
    /// is the stream's last.
    fn quiet(&mut self) {}
}

/// One read as the oracle sees it: the rows its text covered and the main
/// buffer's rows, as they truly are, and what the reader said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// Whether the alternate screen was up.
    pub alternate: bool,
    /// The coordinate of the first row the read's text covered.
    pub start: usize,
    /// The rows the read's text covered, first to last; empty when the read
    /// was refused.
    pub rows: Vec<Seen>,
    /// The main buffer's rows from its first to the document's end, their
    /// text as a read gives it; empty while the alternate screen is up.
    pub main: Vec<Seen>,
    /// The coordinate of the main screen's first row.
    pub screen_top: usize,
    /// Whether the main buffer's first row continues a line whose start
    /// left the buffer.
    pub continued: bool,
    /// The identities of the rows the main buffer discarded as its full
    /// history rotated since the previous read: rows that left the buffer
    /// with their text, as opposed to rows deleted or erased.
    pub rotated: Vec<RowId>,
    /// How many rows the main buffer erased from its front with the
    /// history since the previous read.
    pub erased: usize,
    /// What the reader said.
    pub heard: Heard,
}

/// A stream written into a terminal and read after each chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// Each read the reader answered with what it heard, in order: the
    /// first before anything was written, then one after each chunk, then
    /// the last after the quiet period. A read the reader asked to take
    /// again is replaced by the read taken again.
    pub reads: Vec<Observation>,
}

impl Run {
    /// Every violation of the invariants in this run.
    #[must_use]
    pub fn violations(&self) -> Vec<Violation> {
        check(&self.reads)
    }
}

/// Reads `terminal` with `reader` once as it is, as a reader starts
/// watching a terminal, then writes `stream` into it chunk by chunk,
/// reading it after each chunk, and then tells the reader the quiet period
/// has passed and reads it a last time.
///
/// # Panics
///
/// When the reader asks to read again more than [`AGAIN_LIMIT`] times at
/// one point.
pub fn observe(terminal: &mut Terminal, stream: &Stream, reader: &mut dyn Reader) -> Run {
    let mut gone = (0, 0);
    let mut reads = vec![read(terminal, reader, &mut gone)];
    for chunk in &stream.chunks {
        terminal.write(chunk.as_bytes());
        reads.push(read(terminal, reader, &mut gone));
    }
    reader.quiet();
    reads.push(read(terminal, reader, &mut gone));
    Run { reads }
}

/// The most times a reader may ask to read again at one point: a change
/// costs at most two reads, the second a count read, or, for a first
/// read, of its screen and the screen above it
/// (`books/dev/src/explanation/design/terminal-model.md`, "The read").
pub const AGAIN_LIMIT: usize = 1;

/// One read of `terminal` by `reader`, taken again as often as the reader asks;
/// `gone` counts the rows the main buffer rotated out, and those it erased
/// with the history, before it.
fn read(terminal: &Terminal, reader: &mut dyn Reader, gone: &mut (usize, usize)) -> Observation {
    let mut query = reader.query();
    let mut again = 0;
    loop {
        let (snapshot, start, rows) = match terminal.observe(&query) {
            Ok((snapshot, start, rows)) => (Ok(snapshot), start, rows),
            Err(refused) => (Err(refused), 0, Vec::new()),
        };
        match reader.read(&snapshot) {
            Reply::Heard(heard) => {
                let grid = terminal.grid();
                let left = grid.main.rotated[gone.0..].to_vec();
                let erased = grid.main.erased - gone.1;
                *gone = (grid.main.rotated.len(), grid.main.erased);
                return Observation {
                    alternate: grid.alternate.is_some(),
                    start,
                    rows,
                    main: terminal.document(),
                    screen_top: grid.main.top,
                    continued: grid.main.continued,
                    rotated: left,
                    erased,
                    heard,
                };
            }
            Reply::Again(next) => {
                again += 1;
                assert!(
                    again <= AGAIN_LIMIT,
                    "the reader asked to read again more than {AGAIN_LIMIT} times at one point"
                );
                query = next;
            }
        }
    }
}

/// A way a reader broke an invariant. Reads and rows are numbered from 0;
/// a coordinate is a row's place in the main buffer, from its first row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Violation {
    /// A new line was neither reported with its new text nor withheld.
    Missed {
        /// The read.
        read: usize,
        /// The coordinate of the line's first row.
        coordinate: usize,
        /// Its text.
        text: String,
    },
    /// A line was withheld for a reason whose premise is false, or held
    /// and never resolved.
    FalseReason {
        /// The read it was withheld at.
        read: usize,
        /// The row it starts on.
        row: usize,
        /// Its text.
        text: String,
        /// The reason given.
        reason: Reason,
    },
    /// A line was reported as a line or in a summary while its text stayed
    /// on the main screen since it was reported before.
    Repeated {
        /// The read.
        read: usize,
        /// The row it starts on.
        row: usize,
        /// Its text.
        text: String,
    },
    /// A new line was reported after a new line below it.
    OutOfOrder {
        /// The read.
        read: usize,
        /// The row it starts on.
        row: usize,
        /// Its text.
        text: String,
    },
    /// A report is not the text of the line at the row it names.
    Misquoted {
        /// The read.
        read: usize,
        /// The row it named.
        row: usize,
        /// What it said.
        said: String,
        /// The line there, padding left out.
        shown: String,
    },
    /// A report includes padding.
    Padded {
        /// The read.
        read: usize,
        /// The row it named.
        row: usize,
        /// What it said.
        said: String,
    },
    /// A report, a row a summary counts or a row withheld names a row that
    /// is not the first row of a line, or no row of the read.
    NotALine {
        /// The read.
        read: usize,
        /// The row it named.
        row: usize,
    },
    /// A row whose text is on exactly one row of each of two reads was
    /// mapped somewhere other than the row with that text.
    Mismapped {
        /// The read the row moved into.
        read: usize,
        /// The row in the previous read.
        row: usize,
        /// The row with its text.
        went: usize,
        /// The row the reader said it became.
        said: Option<usize>,
    },
    /// The review position left its text, though that text is on exactly
    /// one row of the read and the screen did not switch.
    ReviewMoved {
        /// The read.
        read: usize,
        /// The row with the review position's text.
        went: usize,
        /// Where the reader said its review position is.
        said: Option<isize>,
    },
    /// A held line was spoken as last read, but what was said covers the
    /// change of no hold still unresolved, and ends no line an earlier read
    /// showed.
    Unheld {
        /// The read.
        read: usize,
        /// What it said.
        said: String,
    },
    /// The review position is on no row of the document: below the read's
    /// last row, or above the document's first.
    ReviewOutside {
        /// The read.
        read: usize,
        /// The row the reader named, counted from the read's first row.
        row: isize,
    },
    /// A limit was stated at a read where its precondition is false.
    FalseLimit {
        /// The read.
        read: usize,
        /// The limit stated.
        limit: Limit,
    },
}
