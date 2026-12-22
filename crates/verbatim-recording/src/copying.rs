//! A process's ring copied to a file while the process runs
//! (`docs/design/recording-by-copying-the-ring.md`): what its copier thread
//! runs ([`copy`]), what the process holds of it ([`Copying`]), and the rest
//! of the ring that its parent saves ([`save_rest`]). The loader of both files
//! is [`crate::load::load_frames`]. No product process starts a copier yet.
//!
//! No writer does anything for the copier: it reads the ring through a
//! [`RingReader`], which holds no lock, and a piece reaches the file only
//! after the check that no writer had begun to overwrite it. A ring that
//! overwrote bytes not yet read ends the copying ([`Ended::Overrun`]); the
//! loader finds the break in the frames' numbers.
//!
//! - A frames file is four words (a mark, the start region's bytes, the place
//!   in the ring copying began at, and zero) and the start region, in one
//!   write, then the ring's bytes in order. A piece may end inside a frame.
//! - A rest file is two words (a mark and the place of its first byte), then
//!   the ring's bytes to the newest frame there was. Its end says where the
//!   ring ended, so it is written as a part and renamed once it is whole.

use std::fs::{self, File};
use std::io::{self, Read as _, Write};
use std::path::Path;
use std::sync::{Arc, OnceLock, Weak};
use std::{fmt, mem};

use crate::ids::LogId;
use crate::ring::{Position, RingReader, WordSource};

/// The folder of a recording that holds its frames and rest files.
pub const LOGS: &str = "logs";

/// A frames file's mark: `VbFrames`.
const FRAMES_MARK: u64 = 0x5662_4672_616D_6573;

/// A rest file's mark: `VbRest` and the format's number, 1.
const REST_MARK: u64 = 0x5662_5265_7374_0001;

/// The bytes of a rest file before the ring's.
const REST_BYTES: usize = 2 * mem::size_of::<u64>();

/// The most bytes read from the ring at once and written in one write. A rest
/// begins this far before its file's end, since only the last write's length
/// can run ahead of its data.
const PIECE: u64 = 1 << 20;

/// The frames file of `log`.
#[must_use]
pub fn frames_file(log: LogId) -> String {
    format!("{log}.frames")
}

/// The rest file of `log`.
#[must_use]
pub fn rest_file(log: LogId) -> String {
    format!("{log}.rest")
}

/// The `N` words `file` begins with, once they are written: none in a file
/// that is too short or whose mark is still zero.
///
/// # Errors
///
/// The first word is another mark.
fn head<const N: usize>(file: &[u8], mark: u64) -> Result<Option<[u64; N]>, String> {
    let (words, _) = file.as_chunks::<8>();
    let Some(words) = words.first_chunk::<N>() else {
        return Ok(None);
    };
    let words = words.map(u64::from_le_bytes);
    match words.first() {
        Some(&first) if first == mark => Ok(Some(words)),
        None | Some(0) => Ok(None),
        Some(other) => Err(format!("{other:#018x} is not its file's mark")),
    }
}

/// `words`, little-endian, then `bytes`.
fn file_of(words: &[u64], bytes: &[u8]) -> Vec<u8> {
    let words = words.iter().flat_map(|word| word.to_le_bytes());
    words.chain(bytes.iter().copied()).collect()
}

/// What a frames file begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FramesHead {
    /// The start region's bytes.
    start: u64,
    /// The place in the ring copying began at.
    pub(crate) began: u64,
}

impl FramesHead {
    /// Its bytes in the file.
    const BYTES: usize = 4 * mem::size_of::<u64>();

    /// The head `file` begins with, none before it was written.
    pub(crate) fn of(file: &[u8]) -> Result<Option<Self>, String> {
        let words = head::<4>(file, FRAMES_MARK)?;
        Ok(words.map(|[_, start, began, _]| Self { start, began }))
    }

    /// Where the ring's bytes begin in the file.
    fn ring_at(self) -> u64 {
        u64::try_from(Self::BYTES)
            .unwrap_or(u64::MAX)
            .saturating_add(self.start)
    }

    /// `file`'s start region and its bytes of the ring; none in a file that
    /// ends before them.
    pub(crate) fn split(self, file: &[u8]) -> Option<(&[u8], &[u8])> {
        let (start, ring) = file.split_at_checked(usize::try_from(self.ring_at()).ok()?)?;
        Some((start.get(Self::BYTES..)?, ring))
    }
}

/// A rest file's place and bytes, none before it was written.
///
/// # Errors
///
/// The first word is another mark.
pub(crate) fn rest_of(file: &[u8]) -> Result<Option<(u64, &[u8])>, String> {
    let words = head::<2>(file, REST_MARK)?;
    Ok(words.and_then(|[_, at]| Some((at, file.get(REST_BYTES..)?))))
}

/// Why a process's copying ended while the process ran on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The ring overwrote bytes not yet read.
    Overrun {
        /// How far the ring was read.
        read: u64,
        /// The place below which it was overwritten.
        overwritten: u64,
    },
    /// The file could not be made or written, with the error.
    File(String),
}

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overrun { read, overwritten } => write!(
                f,
                "the ring was overwritten up to {overwritten}, and copied up to {read}"
            ),
            Self::File(why) => write!(f, "its file could not be written: {why}"),
        }
    }
}

/// A process's copying of its ring, which the process owns: how far it is, and
/// why it ended. Its copier holds it weakly, and ends once it is dropped.
pub struct Copying<W, S: ?Sized = [std::sync::atomic::AtomicU64]> {
    ring: RingReader<W, S>,
    position: Position,
    ended: OnceLock<Ended>,
}

impl<W: AsRef<S>, S: WordSource + ?Sized> Copying<W, S> {
    /// The copying of `ring` from its newest frame on.
    pub fn from_newest(ring: RingReader<W, S>) -> Self {
        Self {
            position: Position::new(ring.newest()),
            ring,
            ended: OnceLock::new(),
        }
    }

    /// Why it ended, by its copier or by an overrun its copier has not met,
    /// stuck in a write; none while it goes on. A few loads, with no lock.
    /// Between the copier's check and its move of the position it can find an
    /// overrun early.
    #[must_use]
    pub fn ended(&self) -> Option<Ended> {
        if let Some(ended) = self.ended.get() {
            return Some(ended.clone());
        }
        let read = self.position.get();
        let overwritten = self.ring.overwritten();
        (overwritten > read).then_some(Ended::Overrun { read, overwritten })
    }
}

/// Why a copier stops.
enum Stop {
    /// Its process dropped its [`Copying`].
    Dropped,
    /// Its copying ended.
    Ended(Ended),
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Self::Ended(Ended::File(error.to_string()))
    }
}

/// Copies `copying`'s ring to the file `make` makes, a look at a time with
/// `wait` between them, until its process drops `copying`, or until it ends,
/// giving why: what a copier's thread runs. It holds `copying` only while it
/// reads the ring, never while it writes.
pub fn copy<W: AsRef<S>, S: WordSource + ?Sized, F: Write>(
    copying: Arc<Copying<W, S>>,
    make: impl FnOnce() -> io::Result<F>,
    wait: impl FnMut(),
) -> Option<Ended> {
    copy_pieces(copying, make, wait, PIECE)
}

/// [`copy`], in pieces of at most `piece` bytes.
fn copy_pieces<W: AsRef<S>, S: WordSource + ?Sized, F: Write>(
    copying: Arc<Copying<W, S>>,
    make: impl FnOnce() -> io::Result<F>,
    mut wait: impl FnMut(),
    piece: u64,
) -> Option<Ended> {
    let start = copying.ring.start_region();
    let size = u64::try_from(start.len()).unwrap_or(u64::MAX);
    let start = file_of(&[FRAMES_MARK, size, copying.position.get(), 0], &start);
    let held = Arc::downgrade(&copying);
    drop(copying);
    let run = || -> Result<(), Stop> {
        let mut file = make()?;
        file.write_all(&start)?;
        loop {
            look(&held, &mut file, piece)?;
            wait();
        }
    };
    match run() {
        Ok(()) | Err(Stop::Dropped) => None,
        Err(Stop::Ended(why)) => {
            if let Some(copying) = held.upgrade() {
                // Its copier is the one writer.
                let _ = copying.ended.set(why.clone());
            }
            Some(why)
        }
    }
}

/// One look: copies up to the newest frame there is as it begins.
fn look<W: AsRef<S>, S: WordSource + ?Sized>(
    copying: &Weak<Copying<W, S>>,
    file: &mut impl Write,
    piece: u64,
) -> Result<(), Stop> {
    let mut newest = None;
    loop {
        let held = copying.upgrade().ok_or(Stop::Dropped)?;
        let from = held.position.get();
        if from >= *newest.get_or_insert_with(|| held.ring.newest()) {
            return Ok(());
        }
        let read = held.ring.read(from, piece);
        if read.at > from {
            return Err(Stop::Ended(Ended::Overrun {
                read: from,
                overwritten: read.at,
            }));
        }
        let len = u64::try_from(read.bytes.len()).unwrap_or(u64::MAX);
        held.position.set(from.saturating_add(len));
        drop(held);
        file.write_all(&read.bytes)?;
    }
}

/// What came of saving a rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    /// It was saved.
    Saved,
    /// The process has no frames file, or was ended before its start was
    /// written: it was not recorded.
    NotRecorded,
}

/// Saves the part of `ring` that `log`'s frames file in `logs` lacks, after
/// its process ended or while it runs, over any rest saved before. It begins
/// [`PIECE`] before the file's end, and later where the ring overwrote that.
///
/// # Errors
///
/// The frames file could not be read or is none, or the rest could not be
/// written.
pub fn save_rest<W: AsRef<S>, S: WordSource + ?Sized>(
    ring: &RingReader<W, S>,
    logs: &Path,
    log: LogId,
) -> io::Result<Rest> {
    let file = match File::open(logs.join(frames_file(log))) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Rest::NotRecorded),
        opened => opened?,
    };
    let len = file.metadata()?.len();
    let mut head = Vec::new();
    file.take(u64::try_from(FramesHead::BYTES).unwrap_or(u64::MAX))
        .read_to_end(&mut head)?;
    let copied = FramesHead::of(&head)
        .map_err(io::Error::other)?
        .and_then(|head| Some((head.began, len.checked_sub(head.ring_at())?)));
    let Some((began, copied)) = copied else {
        return Ok(Rest::NotRecorded);
    };
    // Whole words: a write cut short may end inside one.
    let end = began.saturating_add(copied.saturating_sub(copied % 8));
    let rest = ring.read(began.max(end.saturating_sub(PIECE)), u64::MAX);
    let path = logs.join(rest_file(log));
    let part = path.with_extension("rest.part");
    fs::write(&part, file_of(&[REST_MARK, rest.at], &rest.bytes))?;
    fs::rename(&part, &path)?;
    Ok(Rest::Saved)
}

#[cfg(test)]
mod tests;
