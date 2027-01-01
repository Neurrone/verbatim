//! A log's checkpoints' count (`books/dev/src/explanation/design/dumps.md`,
//! "Checkpoints"): one atomic, its lifecycle's one value, read as
//! [`Checkpoints`]. It counts down the bytes the sink reports it took, lines and
//! blobs, from half its window: set at the log's start, at each root part's line
//! and at each failed attempt, so that a failure is tried again only after that
//! much more is written, never at the next turn; a stop sets it to never. A
//! failed attempt that came every turn repeated its failure forever, its error
//! sound waking the next turn (Claude, 2026-12-21).

use std::num::NonZeroU64;
use std::sync::atomic::Ordering;

use super::{Given, Log, Naming, Own, State, Writing, lose, unwritable};
use crate::line::{Checkpoint, Json, Kind, Part, PartName};
use crate::recorder::Role;

/// The count's value while no checkpoint will be due: before the log's
/// start is in, for a sink that keeps every line, and once it stopped.
/// Half a window is always below it.
pub(super) const NEVER: u64 = u64::MAX;

/// Where a log's checkpoints are.
#[derive(Debug)]
pub enum Checkpoints<'a> {
    /// Counting: this many bytes more before one is due.
    Counting(NonZeroU64),
    /// One is due: the token writes it, or puts it off to a quiet turn;
    /// dropped, even by a match that only looks, it counts as failed.
    Due(DueCheckpoint<'a>),
    /// None will be: the process does not record, its recording
    /// stopped, or its sink keeps every line.
    Never,
}

/// A checkpoint due, which its process's reducer thread writes
/// ([`Self::write`]) or puts off to the next quiet turn ([`Self::later`]).
/// Dropped otherwise, the attempt failed: the count starts again at half
/// the window, so that the next attempt comes only after that much more
/// is written.
#[must_use = "dropped, the attempt counts as failed"]
pub struct DueCheckpoint<'a> {
    log: &'a Log,
}

impl std::fmt::Debug for DueCheckpoint<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DueCheckpoint")
    }
}

impl DueCheckpoint<'_> {
    /// Writes the process's root part, a `checkpoint` line holding `state`
    /// with the calling thread's minted ids, every numbered thread's
    /// `thread` line and the `parts` other threads write after it, and
    /// starts the count again. Its number; none when its recording
    /// stopped, or the line was lost, when the count starts again as at
    /// any failed attempt. Only a process's reducer thread calls it, at a
    /// quiet turn, with the state its reducer's quiet token alone saves.
    #[must_use]
    pub fn write(self, state: Json, parts: Vec<PartName>) -> Option<NonZeroU64> {
        let log = self.log;
        std::mem::forget(self);
        log.root_part(state, parts)
    }

    /// Puts it off: the turn is not quiet, and the count stays due, so the
    /// next quiet turn writes it.
    pub fn later(self) {
        std::mem::forget(self);
    }
}

impl Drop for DueCheckpoint<'_> {
    fn drop(&mut self) {
        let mut held = self.log.lock();
        if let State::Recording(writing) = &mut *held {
            self.log.restart_count(writing);
        }
    }
}

impl Log {
    /// Under the lock: half the sink's window left before a checkpoint is
    /// due; the count stays never where none comes.
    pub(super) fn restart_count(&self, writing: &Writing) {
        if let Some(every) = writing.checkpoints {
            self.left.store(every, Ordering::Relaxed);
        }
    }

    /// Counts `took` bytes the sink took, unless no checkpoint will be
    /// due. One atomic update, so a blob's store counts with no lock.
    pub(super) fn count(&self, took: u64) {
        let _ = self
            .left
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                (left != NEVER).then(|| left.saturating_sub(took))
            });
    }

    /// The next line's number.
    pub(in crate::writing::recorder) fn next(&self) -> Option<NonZeroU64> {
        match &*self.lock() {
            State::Recording(writing) => Some(writing.next),
            State::Stopped(_) => None,
        }
    }

    /// Has each line from the next one on in a file whose copying began before
    /// this, so that the take of one written since `first` makes a checkpoint due.
    pub(in crate::writing::recorder) fn copied(&self, first: NonZeroU64) {
        if let State::Recording(writing) = &mut *self.lock() {
            writing.uncopied = first..writing.next;
        }
    }

    /// Under the lock that wrote the take of line `n`: has a checkpoint due where
    /// the file may lack that line, since no replay can start before its take.
    /// From the first such on, the take of any older line has one due: each
    /// taken before it, as all that waited ahead of the start's own item, is
    /// before that checkpoint too, and would each cost one.
    pub(super) fn taken(&self, writing: &mut Writing, n: NonZeroU64) {
        if writing.uncopied.contains(&n) {
            writing.uncopied.start = NonZeroU64::MIN;
            self.count(u64::MAX);
        }
    }

    /// Where its checkpoints are, from one load.
    pub(in crate::writing::recorder) fn checkpoint_due(&self) -> Checkpoints<'_> {
        match self.left.load(Ordering::Relaxed) {
            NEVER => Checkpoints::Never,
            left => match NonZeroU64::new(left) {
                Some(left) => Checkpoints::Counting(left),
                None => Checkpoints::Due(DueCheckpoint { log: self }),
            },
        }
    }

    /// [`DueCheckpoint::write`]'s writing: a failure of the sink or of the
    /// line's encoding stops recording.
    pub(in crate::writing::recorder) fn root_part(
        &self,
        state: Json,
        parts: Vec<PartName>,
    ) -> Option<NonZeroU64> {
        let mut held = self.lock();
        let State::Recording(writing) = &mut *held else {
            return None;
        };
        match self.write_root(writing, state, parts) {
            Ok(Given::Written(number, ..)) => {
                self.restart_count(writing);
                Some(number)
            }
            Ok(Given::Lost(_)) => {
                self.restart_count(writing);
                None
            }
            Err(why) => {
                self.halt(&mut held, why);
                None
            }
        }
    }

    /// Writes the part `name` the root part `root` named, holding `state`, with the
    /// calling thread's minted ids: its number; none when its recording
    /// stopped or the line was lost. A failure of the sink or of the line's
    /// encoding stops recording. The count is the root part's alone.
    pub(in crate::writing::recorder) fn named_part(
        &self,
        name: PartName,
        root: NonZeroU64,
        state: Json,
    ) -> Option<NonZeroU64> {
        let part = match name {
            PartName::Worker { worker } => Part::Worker {
                worker,
                root,
                state,
            },
            PartName::Registrations => Part::Registrations { root, state },
            PartName::Speech => Part::Speech { root, state },
        };
        let minted = match self.own() {
            Own::Numbered { minted, .. } => minted,
            Own::New | Own::Ending => 0,
        };
        self.write_at(&Kind::Checkpoint(Checkpoint { minted, part }))
            .map(|(number, _)| number)
    }

    /// Under the lock: a root part's line, the thread
    /// numbered first if it is new, when it minted none. Its text is made
    /// under the lock too, since it holds every thread numbered before it.
    fn write_root(
        &self,
        writing: &mut Writing,
        state: Json,
        parts: Vec<PartName>,
    ) -> Result<Given, crate::line::StopWhy> {
        let (number, minted) = match self.own() {
            Own::Numbered { number, minted } => (number, minted),
            Own::New => match self.number_thread(writing, &Naming::Unnamed)? {
                Some(number) => (number, 0),
                None => return lose(writing).map(Given::Lost),
            },
            Own::Ending => return lose(writing).map(Given::Lost),
        };
        let kind = Kind::Checkpoint(Checkpoint {
            minted,
            part: Part::Root {
                threads: writing.threads.clone(),
                parts,
                state,
            },
        });
        let content = kind.content().map_err(unwritable)?;
        let mut line = self.line(number, kind.key(), &content);
        self.put(writing, number, &mut line, Role::Other)
    }
}
