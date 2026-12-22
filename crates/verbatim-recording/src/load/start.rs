//! Where a process's replay may start (`docs/design/trace.md`, "Start
//! points and the one rule"): at its start, or at a root part from which
//! every line the replay reads is held. A root part is usable when no line
//! at or after it names a blob the log's blobs lack, and every take after
//! it names a `send` or `receive` line the log holds: a hand-off taken
//! after the start point and not made again is delivered from that line,
//! which may come before the start point ("Content before a start point").
//! A reader's root part names the parts its workers and registration
//! thread write after it (`Part::Root`'s `parts`): its checkpoint is whole,
//! and usable, only once each named part is written after it and before
//! the process's next root part. A dump's window keeps a line naming a
//! blob its ring overwrote (`Cuts::Kept`); this is the one place that
//! finds such lines.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU64;

use verbatim_windows_calls::api::Call;

use super::Log;
use super::blobs::named;
use crate::line::{Checkpoint, Kind, Part, PartName, Take, Typed};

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
    let at = log
        .lines
        .iter()
        .position(|line| line.n == n && is_root_part(&line.line.kind))
        .ok_or(Unusable::NoRootPart)?;
    whole(log, at)?;
    if let Some(unheld) = unheld(log).find(|unheld| *unheld >= n) {
        return Err(Unusable::Unheld(unheld));
    }
    let held: BTreeSet<NonZeroU64> = log.lines.iter().map(|line| line.n).collect();
    for line in log.lines.iter().skip(at) {
        if let Kind::Take(Take::Line(stamp)) = &line.line.kind
            && !held.contains(stamp)
        {
            return Err(Unusable::UnheldContent {
                take: line.n,
                stamp: *stamp,
            });
        }
    }
    Ok(())
}

/// Whether the checkpoint of the root part at `at` in `log`'s lines is
/// whole: each part it names written after it, before the next root part.
fn whole(log: &Log, at: usize) -> Result<(), Unusable> {
    let Some(Kind::Checkpoint(Checkpoint {
        part: Part::Root { parts, .. },
        ..
    })) = log.lines.get(at).map(|line| &line.line.kind)
    else {
        return Err(Unusable::NoRootPart);
    };
    let root = log.lines.get(at).map(|line| line.n);
    let after = log.lines.iter().skip(at.saturating_add(1));
    let written: Vec<PartName> = after
        .map(|line| &line.line.kind)
        .take_while(|kind| !is_root_part(kind))
        .filter_map(|kind| {
            if let Kind::Checkpoint(checkpoint) = kind
                && checkpoint.part.root() == root
            {
                checkpoint.part.name()
            } else {
                None
            }
        })
        .collect();
    match parts.iter().find(|name| !written.contains(name)) {
        Some(missing) => Err(Unusable::PartMissing(*missing)),
        None => Ok(()),
    }
}

/// The numbers of `log`'s root parts a replay may start at, in order
/// ([`usable`]).
#[must_use]
pub fn start_points(log: &Log) -> Vec<NonZeroU64> {
    points(log).collect()
}

/// [`start_points`], each found as it is asked for.
fn points(log: &Log) -> impl Iterator<Item = NonZeroU64> + '_ {
    let parts = log
        .lines
        .iter()
        .filter(|line| is_root_part(&line.line.kind));
    parts.map(|line| line.n).filter(|n| usable(log, *n).is_ok())
}

/// Whether no replay of `log` can start: it lacks its process's start, and
/// holds no root part one may start at.
#[must_use]
pub fn startless(log: &Log) -> bool {
    log.lacks.is_some() && points(log).next().is_none()
}

/// The numbers of `log`'s lines that name a blob its blobs lack, in
/// order: only `process` and `returned` lines name any, a `returned`
/// line's read as its call's answer type. An answer that does not read
/// as its type names a blob not held, though the loader refuses one.
fn unheld(log: &Log) -> impl Iterator<Item = NonZeroU64> + '_ {
    let mut typed: BTreeMap<NonZeroU64, Call> = BTreeMap::new();
    log.lines.iter().filter_map(move |line| {
        if let Kind::Typed(Typed(call)) = &line.line.kind {
            typed.insert(line.n, call.clone());
        }
        let lacks = !named(&line.line.kind, &typed)
            .is_ok_and(|hashes| hashes.iter().all(|hash| log.blobs.contains_key(hash)));
        lacks.then_some(line.n)
    })
}

/// Whether a line of `kind` is a root part.
const fn is_root_part(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Checkpoint(Checkpoint {
            part: Part::Root { .. },
            ..
        })
    )
}

#[cfg(test)]
mod tests;
