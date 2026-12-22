//! Where a log's lines and blobs go: the [`Sink`] and [`Store`] a recorder
//! writes through, and what it offers and is answered.

use std::num::NonZeroU64;

use verbatim_windows_calls::blob::Hash;

/// Where a log's lines go: the Windows side's memory-mapped segments, a
/// process's ring ([`crate::ring`]), or a test's buffer.
pub trait Sink: Send {
    /// Appends one whole line, newline included: the header, or a numbered
    /// line.
    fn append(&mut self, line: Offered<'_>) -> Appended;

    /// Appends the log's last lines, the `stopped` line with a `gap` line
    /// before it where lines were lost, at most
    /// [`STOPPED_ROOM`](super::STOPPED_ROOM) bytes, into the room the sink
    /// keeps for them, so that they are written after a failure too.
    /// Nothing is appended after them.
    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended;

    /// Tells the sink that its log's start is in: the header, the settings'
    /// blobs, the `process` line and the starting thread's line. A ring
    /// keeps them in its start region, which is never overwritten; a sink
    /// that keeps every line ignores it.
    fn begun(&mut self) {}

    /// Marks what the sink holds as abandoned, since its recorder could
    /// not start: its drop deletes it, so that no log is left without its
    /// first lines.
    fn abandon(&mut self);

    /// The window it holds, read once its start is in ([`Sink::begun`]):
    /// a checkpoint is due once the sink took half of it since the last,
    /// so that a window always holds its newest checkpoint.
    fn window(&self) -> Window;

    /// What a line lost does to its log ([`Losses`]).
    fn losses(&self) -> Losses;
}

/// What a line lost does to a log: one its sink could not take, one a thread
/// with no number wrote, or a record a thread that may not wait dropped from
/// its ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Losses {
    /// It is counted in a `gap` line before the next line written, and the
    /// log goes on: a ring, which is a window and lapped all the same, or a
    /// test's buffer.
    Counted,
    /// It ends the log as `Failed`, with why: a recording's segments, which
    /// hold every line, so that a recording is whole up to its end
    /// (`docs/design/recording-from-a-running-verbatim.md`, "What a wait
    /// means on each thread").
    EndTheLog,
}

/// The bytes of a log a sink keeps, by which its checkpoints are timed
/// (`docs/design/trace.md`, "3. Checkpoints").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// The newest this many bytes: a ring's own bytes, or a recorded run's
    /// segment, which keeps a recording's checkpoints as far apart as a
    /// trace's.
    Bytes(NonZeroU64),
    /// Every line, with no checkpoint written: a test's buffer.
    Whole,
}

/// Where a log's blobs go: the recording's `blobs` folder, a process's
/// ring, or a test's map. It is called on the writing thread with no
/// recorder's lock held, so a store blocks no other thread.
pub trait Store: Send + Sync {
    /// Keeps `bytes` under `hash`, unless the store holds that name
    /// already, written first under `part`, a name no other writer uses,
    /// so that the name `hash` appears only over whole bytes. A ring
    /// writes the bytes again each time, after the call whose answer
    /// names them, so that a window holding that call holds them too.
    ///
    /// No store keeps a set of the hashes it wrote, so none forgets one at
    /// a checkpoint: a ring writes each blob again at each store, and a
    /// recording's `blobs` folder keeps every blob of the run, so every
    /// blob named after a checkpoint is held wherever the loader starts.
    ///
    /// # Errors
    ///
    /// Why the bytes could not be kept: a full disk, access denied, or a
    /// blob longer than a ring.
    ///
    /// Kept, the bytes its log's sink took for them, which a checkpoint's
    /// count takes: a ring's frame, 0 for a store outside the sink, such as
    /// a recording's `blobs` folder.
    fn put(&self, hash: Hash, part: &str, bytes: &[u8]) -> Result<u64, String>;
}

/// A line offered to a [`Sink`].
#[derive(Clone, Copy, Debug)]
pub enum Offered<'a> {
    /// The log's header line, which takes no number.
    Header(&'a [u8]),
    /// A numbered line.
    Line(NumberedLine<'a>),
}

impl<'a> Offered<'a> {
    /// Its text, newline included.
    #[must_use]
    pub const fn text(&self) -> &'a [u8] {
        match self {
            Self::Header(text) => text,
            Self::Line(line) => line.text,
        }
    }
}

/// A numbered line offered to a [`Sink`].
#[derive(Clone, Copy, Debug)]
pub struct NumberedLine<'a> {
    /// Its number in its log.
    pub n: NonZeroU64,
    /// What it is to its thread.
    pub role: Role,
    /// Its text, newline included.
    pub text: &'a [u8],
}

/// What a numbered line is to the thread that writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// An input line, one a turn begins at: a `take`, `receive` or
    /// `delivered` line.
    Input,
    /// A `panic` line, with the thread's last input line, where it has
    /// written one: a ring copies that line into a panic slot.
    Panic(Option<InputLine>),
    /// Any other line.
    Other,
}

/// A thread's last input line, which its recorder keeps in the thread's
/// entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputLine {
    /// Its number.
    pub n: NonZeroU64,
    /// Where its sink put it.
    pub at: Placed,
}

/// Where a sink put a line it wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// In a ring's frame, at this absolute byte offset.
    Ring(u64),
    /// Not in a ring: a file's segment, a test's buffer or a ring's start
    /// region; or lost.
    NotInRing,
}

/// What became of a line given to a [`Sink`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Appended {
    /// It is in the log.
    Written {
        /// Where the sink put it.
        at: Placed,
        /// The bytes the sink took for it, which a checkpoint's count
        /// takes: a ring's frame, its text padded to a word with the
        /// frame's words; a segment's text.
        took: u64,
    },
    /// The line is longer than a ring holds: it is lost, and later lines
    /// may be written. Only a sink whose losses are [`Losses::Counted`]
    /// answers it.
    Lost,
    /// The log can take no more lines, with the error: a full disk, a
    /// segment that could not be made, or a line longer than a segment.
    Failed(String),
}
