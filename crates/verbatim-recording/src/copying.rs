//! A process's ring copied to a file while the process runs
//! (`books/dev/src/explanation/design/copying-the-ring.md`): what its copier thread
//! runs ([`copy`]), what the process holds of it ([`Copying`]), and the rest
//! of the ring that its parent saves ([`save_rest`]). The loader of both files
//! is [`crate::load::load_frames`].
//!
//! A frames file has one writer at a time: its process's copier while the process
//! runs, and its parent once it has ended, or was ended and is held only by a
//! write that is stuck ([`save_ended`]).
//!
//! No writer does anything for the copier: it reads the ring through a
//! [`RingReader`], which holds no lock, and a piece reaches the file only
//! after the check that no writer had begun to overwrite it. A ring that
//! overwrote bytes not yet read ends the copying ([`Ended::Overrun`]); the
//! loader finds the break in the frames' numbers.
//!
//! Both files begin with the same three words (a mark, the start region's bytes
//! and the place in the ring of the first of its bytes held), then the start
//! region, then the ring's bytes in order.
//! - A frames file's three words and start region are one write. A piece may
//!   end inside a frame.
//! - A rest file holds no start region, and the ring's bytes to the newest frame
//!   there was. Its end says where the ring ended, so it is written as a part and
//!   renamed once it is whole.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::{fmt, mem};

use crate::ids::LogId;
use crate::ring::{Position, RingReader, WordSource};

/// The folder of a recording that holds its frames and rest files.
pub const LOGS: &str = "logs";

/// Both files' mark: `VbFrames`.
const MARK: u64 = 0x5662_4672_616D_6573;

/// The most bytes read from the ring at once and written in one write. A rest
/// begins this far before its file's end, since only the last write's length
/// can run ahead of its data.
const PIECE: usize = 1 << 20;

/// The frames file of `log`.
#[must_use]
pub fn frames_file(log: LogId) -> String {
    format!("{log}.frames")
}

/// Which end a parent saved the rest of a ring at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    /// Its process's.
    Ended,
    /// The recording's, by a stop, while its process ran on: the log ends
    /// there, whatever its file or a later rest holds.
    Stopped,
}

/// The extensions of both rests' files.
pub(crate) const RESTS: [&str; 2] = ["rest", "stop"];

/// The file of `log`'s `rest`.
#[must_use]
pub fn rest_file(log: LogId, rest: Rest) -> String {
    let [ended, stopped] = RESTS;
    let extension = match rest {
        Rest::Ended => ended,
        Rest::Stopped => stopped,
    };
    format!("{log}.{extension}")
}

/// Whether the rest of `log` that a stop saves is in `logs`. Core saves its own
/// first, so with it the stop has begun, and the guardian last, so with it the
/// recording can be sealed though its processes run on.
///
/// # Errors
///
/// Whether it is cannot be read.
pub fn stop_saved(logs: &Path, log: LogId) -> io::Result<bool> {
    logs.join(rest_file(log, Rest::Stopped)).try_exists()
}

/// Whether a stop has begun to save the rest of `log` in `logs`. Where it has not,
/// what the log's file held before this was asked is all from before the stop, since
/// [`save_rest`] makes its part before it reads the ring.
///
/// # Errors
///
/// Whether it has cannot be read.
pub(crate) fn stop_begun(logs: &Path, log: LogId) -> io::Result<bool> {
    // The part first, since it is renamed to the whole.
    let part = part_of(&logs.join(rest_file(log, Rest::Stopped)));
    Ok(part.try_exists()? || stop_saved(logs, log)?)
}

/// What the rest `path` is written as until it is whole.
fn part_of(path: &Path) -> PathBuf {
    path.with_added_extension("part")
}

/// A file that holds the start region `start` and the ring's bytes `ring`, whose
/// first is at the place `at`.
fn file_of(start: &[u8], at: u64, ring: &[u8]) -> Vec<u8> {
    let size = u64::try_from(start.len()).unwrap_or(u64::MAX);
    let head = [MARK, size, at].map(u64::to_le_bytes);
    [head.as_flattened(), start, ring].concat()
}

/// The words a file begins with.
struct Head {
    /// The start region's bytes.
    start: u64,
    /// The place in the ring of the first of its bytes held.
    at: u64,
}

impl Head {
    /// Its bytes in the file.
    const BYTES: usize = 3 * mem::size_of::<u64>();

    /// The head `file` begins with, none before it was written: in a file that
    /// is too short or whose mark is still zero.
    ///
    /// # Errors
    ///
    /// The first word is another mark.
    fn of(file: &[u8]) -> Result<Option<Self>, String> {
        let (words, _) = file.as_chunks::<8>();
        match words.first_chunk().map(|head| head.map(u64::from_le_bytes)) {
            Some([MARK, start, at]) => Ok(Some(Self { start, at })),
            None | Some([0, ..]) => Ok(None),
            Some([other, ..]) => Err(format!("{other:#018x} is not its file's mark")),
        }
    }

    /// Where the ring's bytes begin in the file.
    fn ring_at(&self) -> u64 {
        u64::try_from(Self::BYTES)
            .unwrap_or(u64::MAX)
            .saturating_add(self.start)
    }
}

/// A frames or a rest file, opened, the ring's bytes in it not yet read.
pub(crate) struct Stored<F> {
    /// The start region; empty in a rest.
    pub(crate) start: Vec<u8>,
    /// The place in the ring of the first of its bytes held.
    pub(crate) at: u64,
    /// How many of the ring's bytes it holds.
    pub(crate) held: u64,
    /// Where they begin in the file.
    pub(crate) from: u64,
    /// The file.
    pub(crate) file: F,
}

/// What `file` holds; none in one that ends before the ring's bytes.
///
/// # Errors
///
/// It cannot be read, or, as the inner one, it is another's file.
pub(crate) fn stored<F: Read + Seek>(mut file: F) -> io::Result<Result<Option<Stored<F>>, String>> {
    let mut head = Vec::new();
    (&mut file)
        .take(u64::try_from(Head::BYTES).unwrap_or(u64::MAX))
        .read_to_end(&mut head)?;
    let head = match Head::of(&head) {
        Ok(Some(head)) => head,
        Ok(None) => return Ok(Ok(None)),
        Err(why) => return Ok(Err(why)),
    };
    let mut start = Vec::new();
    (&mut file).take(head.start).read_to_end(&mut start)?;
    let from = head.ring_at();
    let ring = file.seek(SeekFrom::End(0))?.checked_sub(from);
    Ok(Ok(ring.map(|held| Stored {
        start,
        at: head.at,
        held,
        from,
        file,
    })))
}

/// Why a process's copying ended while the process ran on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The ring overwrote bytes not yet read.
    Overrun {
        /// How far the ring was read, or was being read.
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
pub struct Copying<W> {
    ring: RingReader<W>,
    position: Position,
    ended: OnceLock<Ended>,
}

impl<W: Deref<Target: WordSource>> Copying<W> {
    /// The copying of `ring` from its newest frame on.
    pub fn from_newest(ring: RingReader<W>) -> Self {
        Self {
            position: Position::new(ring.newest()),
            ring,
            ended: OnceLock::new(),
        }
    }

    /// Why it ended, by its copier or by an overrun its copier has not met,
    /// stuck in a write; none while it goes on. A few loads, with no lock. An
    /// overrun is told only where the copier has still to read what is
    /// overwritten, so its log ends there whatever it does next.
    #[must_use]
    pub fn ended(&self) -> Option<Ended> {
        if let Some(ended) = self.ended.get() {
            return Some(ended.clone());
        }
        let (read, overwritten) = self.ring.passed(&self.position)?;
        Some(Ended::Overrun { read, overwritten })
    }

    /// [`save_rest`] of its own ring.
    ///
    /// # Errors
    ///
    /// As [`save_rest`].
    pub fn save_rest(&self, logs: &Path, log: LogId, rest: Rest) -> io::Result<()> {
        save_rest(&self.ring, logs, log, rest)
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
pub fn copy<W: Deref<Target: WordSource>, F: Write>(
    copying: Arc<Copying<W>>,
    make: impl FnOnce() -> io::Result<F>,
    wait: impl FnMut(),
) -> Option<Ended> {
    copy_pieces(copying, make, wait, PIECE)
}

/// [`copy`], in pieces of at most `piece` bytes.
fn copy_pieces<W: Deref<Target: WordSource>, F: Write>(
    copying: Arc<Copying<W>>,
    make: impl FnOnce() -> io::Result<F>,
    mut wait: impl FnMut(),
    piece: usize,
) -> Option<Ended> {
    let began = copying.position.get();
    let start = file_of(&copying.ring.start_region(), began, &[]);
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

/// One look: copies up to the newest frame there is as it begins, stepping over
/// the pieces up to there, so that it ends whatever its reads give.
fn look<W: Deref<Target: WordSource>>(
    copying: &Weak<Copying<W>>,
    file: &mut impl Write,
    piece: usize,
) -> Result<(), Stop> {
    let held = || copying.upgrade().ok_or(Stop::Dropped);
    let (from, newest) = {
        let held = held()?;
        (held.position.get(), held.ring.newest())
    };
    for from in (from..newest).step_by(piece) {
        let held = held()?;
        let most = u64::try_from(piece).unwrap_or(u64::MAX);
        let to = newest.min(from.saturating_add(most));
        let read = held.ring.read_on(&held.position, to);
        if read.at > from {
            return Err(Stop::Ended(Ended::Overrun {
                read: from,
                overwritten: read.at,
            }));
        }
        drop(held);
        file.write_all(&read.bytes)?;
    }
    Ok(())
}

/// Where in the ring the frames file `path` begins, and how many of the ring's bytes
/// it holds; none where its start is not all written.
fn begun(path: &Path) -> io::Result<Option<(u64, u64)>> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut head = Vec::new();
    file.take(u64::try_from(Head::BYTES).unwrap_or(u64::MAX))
        .read_to_end(&mut head)?;
    let head = Head::of(&head).map_err(io::Error::other)?;
    Ok(head.and_then(|head| Some((head.at, len.checked_sub(head.ring_at())?))))
}

/// [`save_rest`] of a Core that has ended, or was ended and given up on, for its
/// guardian. Its frames file is the guardian's by then, so one its copier had not made, or not begun, is made here of
/// all the ring holds.
///
/// Not for a reader: this file begins at its process's first line, and a reader's that
/// begins before Core's holds messages that no log sent ([`crate::pairs`]).
///
/// # Errors
///
/// As [`save_rest`], or the file could not be made, or the ring no longer holds its
/// first frame, and so not where a whole one begins.
pub fn save_ended<W: Deref<Target: WordSource>>(
    ring: &RingReader<W>,
    logs: &Path,
    log: LogId,
) -> io::Result<()> {
    let path = logs.join(frames_file(log));
    let begun = match begun(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        begun => begun?,
    };
    if begun.is_none() {
        let held = ring.read(0, u64::MAX);
        if held.at > 0 {
            let why = "the frames file lacks its start, and the ring its first frame";
            return Err(io::Error::other(why));
        }
        let mut file = File::create(&path)?;
        file.write_all(&file_of(&ring.start_region(), 0, &[]))?;
        file.write_all(&held.bytes)?;
    }
    save_rest(ring, logs, log, Rest::Ended)
}

/// Saves the part of `ring` that `log`'s frames file in `logs` lacks, at the
/// end `at`, over any rest saved at one before. It begins
/// [`PIECE`] before the file's end. Where the ring overwrote bytes past that
/// end, no reader joins what it still has to the file, so the rest is only
/// the place it ends at. Its part is there before the ring is read, so that who
/// reads the file meanwhile finds that a stop has begun ([`stop_begun`]).
///
/// # Errors
///
/// The frames file could not be read, is none or lacks its start, as when the
/// process was not recorded, or the rest could not be written.
pub fn save_rest<W: Deref<Target: WordSource>>(
    ring: &RingReader<W>,
    logs: &Path,
    log: LogId,
    at: Rest,
) -> io::Result<()> {
    let (began, copied) = begun(&logs.join(frames_file(log)))?
        .ok_or_else(|| io::Error::other("the frames file lacks its start"))?;
    // Whole words: a write cut short may end inside one.
    let end = began.saturating_add(copied.saturating_sub(copied % 8));
    let before = end.saturating_sub(u64::try_from(PIECE).unwrap_or(u64::MAX));
    let path = logs.join(rest_file(log, at));
    let part = part_of(&path);
    let mut written = File::create(&part)?;
    let mut rest = ring.read(began.max(before), u64::MAX);
    if rest.at > end {
        let left = u64::try_from(rest.bytes.len()).unwrap_or(u64::MAX);
        rest.at = rest.at.saturating_add(left);
        rest.bytes.clear();
    }
    written.write_all(&file_of(&[], rest.at, &rest.bytes))?;
    drop(written);
    fs::rename(&part, &path)
}

#[cfg(test)]
mod tests;
