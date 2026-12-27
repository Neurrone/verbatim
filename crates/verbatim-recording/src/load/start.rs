//! Where a process's replay may start
//! (`books/dev/src/explanation/design/dumps.md`, "Start points and the one
//! rule"): at its start, or at a root part from which every line the replay
//! reads is held. A root part is usable when no line at or after it names a blob
//! the log's blobs lack, and every take after it names a `send` or `receive`
//! line the log holds: a hand-off taken after the start point and not made again
//! is delivered from that line, which may come before the start point ("Content
//! before a start point"). A take that its thread made before its own part is
//! not asked for: the part holds what came of it, and no replay from that root
//! part runs it. A reader's root part names the parts its workers and
//! registration thread write after it (`Part::Root`'s `parts`): its checkpoint
//! is whole, and usable, only once each named part is written after it and
//! before the process's next root part. A dump's window keeps a line naming a
//! blob its ring overwrote (`Cuts::Kept`); this is the one place that finds such
//! lines.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU64;

use verbatim_windows_calls::api::Call;

use super::blobs::named;
use super::spans::is_lost;
use super::{Log, Numbered, Piece};
use crate::blob::Hash;
use crate::line::{Kind, Origin, Part, PartName, Take, Typed};

/// Why a replay may not start at a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unusable {
    /// The log holds no root part at that number.
    NoRootPart,
    /// A part the root part names is not written after it and before the
    /// process's next root part: its checkpoint is not whole.
    PartMissing(PartName),
    /// The line numbered so, at or after it, names a blob the store does
    /// not hold.
    Unheld(NonZeroU64),
    /// A take after it, numbered `take`, names line `stamp`, which the log
    /// does not hold.
    UnheldContent {
        /// The take.
        take: NonZeroU64,
        /// The line it names.
        stamp: NonZeroU64,
    },
}

impl fmt::Display for Unusable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRootPart => f.write_str("no root part is there"),
            Self::PartMissing(name) => write!(f, "its part {name:?} is not written after it"),
            Self::Unheld(n) => write!(f, "line {n} after it names a blob not held"),
            Self::UnheldContent { take, stamp } => {
                write!(f, "the take at line {take} names line {stamp}, not held")
            }
        }
    }
}

/// Whether a replay of `log` may start at its root part numbered `n`.
///
/// # Errors
///
/// [`Unusable`], with why.
pub fn usable(log: &Log, n: NonZeroU64) -> Result<(), Unusable> {
    Starts::of(log).usable(n)
}

/// The numbers of `log`'s root parts a replay may start at, in order
/// ([`usable`]).
#[must_use]
pub fn start_points(log: &Log) -> Vec<NonZeroU64> {
    Starts::of(log).points().collect()
}

/// Whether no replay of `log` can start: it lacks its process's start, and
/// holds no root part one may start at.
#[must_use]
pub fn startless(log: &Log) -> bool {
    log.lacks.is_some() && Starts::of(log).points().next().is_none()
}

/// What a log's pieces say of where a replay may start, taken as they are read.
#[derive(Default)]
pub(super) struct Starts {
    /// Each root part, with the parts it names that are not written yet, before
    /// the next one.
    roots: Vec<(NonZeroU64, Vec<PartName>)>,
    /// Each line that no replay may start at or before, with its thread and why.
    bars: Vec<(NonZeroU64, Origin, Unusable)>,
    /// Each part but a root part: the root part it is of, its own thread and its
    /// line.
    parts: Vec<(NonZeroU64, Origin, NonZeroU64)>,
    /// The blobs held.
    held: BTreeSet<Hash>,
    /// The calls not yet answered, whose answers may name blobs.
    typed: BTreeMap<NonZeroU64, Call>,
    /// The number of the last line, and those between two lines, each
    /// stretch's first and the one past its last.
    last: Option<NonZeroU64>,
    missing: Vec<(NonZeroU64, NonZeroU64)>,
}

impl Starts {
    /// What `log` says.
    fn of(log: &Log) -> Self {
        let mut starts = Self {
            held: log.blobs.keys().copied().collect(),
            ..Self::default()
        };
        for line in &log.lines {
            starts.line(line);
        }
        starts
    }

    /// Takes the log's next piece.
    pub(super) fn piece(&mut self, piece: &Piece) {
        match piece {
            Piece::Blob(hash, _) => drop(self.held.insert(*hash)),
            Piece::Line(line) => self.line(line),
        }
    }

    /// Takes the log's next line.
    fn line(&mut self, Numbered { n, line }: &Numbered) {
        let n = *n;
        let next = (self.last).map_or(NonZeroU64::MIN, |last| last.saturating_add(1));
        if n > next {
            self.missing.push((next, n));
        }
        self.last = Some(n);
        if let Kind::Typed(Typed(call)) = &line.kind {
            self.typed.insert(n, call.clone());
        }
        // An answer that does not read as its call's type names a blob not
        // held, though the loader refuses one.
        let held = named(&line.kind, &self.typed)
            .is_ok_and(|hashes| hashes.iter().all(|hash| self.held.contains(hash)));
        if !held {
            self.bars.push((n, line.th, Unusable::Unheld(n)));
        }
        if let Kind::Returned(returned) = &line.kind {
            self.typed.remove(&returned.call);
        } else if let Kind::Checkpoint(checkpoint) = &line.kind {
            if let Part::Root { parts, .. } = &checkpoint.part {
                self.roots.push((n, parts.clone()));
            } else if let Some((root, unwritten)) = self.roots.last_mut()
                && checkpoint.part.root() == Some(*root)
            {
                let written = checkpoint.part.name();
                unwritten.retain(|part| Some(*part) != written);
                self.parts.push((*root, line.th, n));
            }
        } else if let Kind::Take(Take::Line(stamp)) = &line.kind
            && is_lost(&self.missing, *stamp)
        {
            let stamp = *stamp;
            self.bars
                .push((n, line.th, Unusable::UnheldContent { take: n, stamp }));
        }
    }

    /// [`usable`].
    fn usable(&self, n: NonZeroU64) -> Result<(), Unusable> {
        let root = self.roots.iter().find(|(root, _)| *root == n);
        let (_, unwritten) = root.ok_or(Unusable::NoRootPart)?;
        if let Some(missing) = unwritten.first() {
            return Err(Unusable::PartMissing(*missing));
        }
        let in_its_part = |at: NonZeroU64, th: Origin| {
            let mut parts = self.parts.iter();
            parts.any(|(root, by, part)| *root == n && *by == th && at < *part)
        };
        let bar = self.bars.iter().find(|(at, th, why)| {
            *at >= n && !(matches!(why, Unusable::UnheldContent { .. }) && in_its_part(*at, *th))
        });
        bar.map_or(Ok(()), |(_, _, why)| Err(*why))
    }

    /// The root parts a replay may start at, each found as it is asked for.
    pub(super) fn points(&self) -> impl Iterator<Item = NonZeroU64> {
        let roots = self.roots.iter().map(|(root, _)| *root);
        roots.filter(|n| self.usable(*n).is_ok())
    }
}

#[cfg(test)]
mod tests;
