//! What a recording's logs may say of each other: each pipe message that one
//! process received, its other end sent, and once. A recording is sealed without
//! this check, a log at a time, so whoever loads one makes it
//! (`verbatim-recording-db`'s `load`).

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU64;

use crate::ids::{Dir, LogId, PipePlace};
use crate::line::{Exit, Kind, Sent};
use crate::load::{Ending, Folder, Log};

/// Why the messages of a recording do not pair.
#[derive(Debug)]
pub enum PairError {
    /// A pipe message was sent at one place twice.
    SentTwice(PipePlace),
    /// A pipe message was received at one place twice.
    ReceivedTwice(PipePlace),
    /// A message was received with no `send` line in its sender's log, which was
    /// neither cut before it nor, Core's, stopped, nor, a reader's, begun after it.
    Unsent {
        /// The receiver.
        log: LogId,
        /// The `receive` line's number.
        n: NonZeroU64,
        /// The message's place.
        at: PipePlace,
    },
    /// A message's sender is neither the pipe's child nor Core's process
    /// of the child's generation, as its direction says.
    WrongEnd {
        /// The log that wrote the line.
        log: LogId,
        /// The line's number.
        n: NonZeroU64,
    },
}

impl fmt::Display for PairError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SentTwice(at) => write!(f, "two messages were sent at {at:?}"),
            Self::ReceivedTwice(at) => write!(f, "two messages were received at {at:?}"),
            Self::Unsent { log, n, at } => write!(
                f,
                "{log}, line {n}: a message received at {at:?} that its sender's log never sent"
            ),
            Self::WrongEnd { log, n } => {
                write!(
                    f,
                    "{log}, line {n}: a pipe's line written by neither of its ends"
                )
            }
        }
    }
}

impl std::error::Error for PairError {}

/// Whether `log` may write a line of the pipe `at` that goes the way its
/// sending side says, `sending`.
fn is_end(log: LogId, at: PipePlace, sending: bool) -> bool {
    let child = at.pipe.child;
    let from_child = match at.pipe.dir {
        Dir::ToCore => true,
        Dir::ToChild => false,
    };
    let core_side = match log {
        LogId::Core { generation, .. } => child.generation() == Some(generation),
        LogId::Guardian | LogId::Reader { .. } => false,
    };
    if sending == from_child {
        log == child
    } else {
        core_side
    }
}

/// Holds the messages between `folder`'s processes to pairing.
///
/// # Errors
///
/// A pipe's line that does not pair.
pub fn check_pairs(folder: &Folder) -> Result<(), PairError> {
    let mut sends: BTreeSet<PipePlace> = BTreeSet::new();
    for log in &folder.logs {
        for numbered in &log.lines {
            if let Kind::Send(Sent::Pipe(at)) = &numbered.line.kind {
                if !is_end(log.id, *at, true) {
                    return Err(PairError::WrongEnd {
                        log: log.id,
                        n: numbered.n,
                    });
                }
                if !sends.insert(*at) {
                    return Err(PairError::SentTwice(*at));
                }
            }
        }
    }
    let mut received: BTreeSet<PipePlace> = BTreeSet::new();
    for log in &folder.logs {
        for numbered in &log.lines {
            let Kind::Receive(receive) = &numbered.line.kind else {
                continue;
            };
            let at = receive.at;
            if !is_end(log.id, at, false) {
                return Err(PairError::WrongEnd {
                    log: log.id,
                    n: numbered.n,
                });
            }
            if !received.insert(at) {
                return Err(PairError::ReceivedTwice(at));
            }
            if sends.contains(&at) {
                continue;
            }
            // One sent after its sender's log was cut, by a process that was not
            // recorded, by Core after a stop or by a reader before its log began
            // lacks its `send`: Core begins to record before it has any reader do
            // so, and at a stop its rest is saved before theirs. A reader's `send` lost
            // between its log's beginning and the first it holds passes as one from
            // before: only its frames' numbers tell of a lost line.
            let on_pipe = |held: &PipePlace| held.pipe == at.pipe;
            let later = sends.range(at..).next().is_some_and(on_pipe);
            let earlier = sends.range(..at).next_back().is_some_and(on_pipe);
            let ran_on = Ending::Finalized { exit: Exit::RanOn };
            let cut = |log: &Log| {
                (at.pipe.dir == Dir::ToChild && log.ending == ran_on)
                    || (log.lines.iter()).any(|line| matches!(line.line.kind, Kind::Cut(_)))
            };
            let sender = (folder.logs.iter()).find(|other| is_end(other.id, at, true));
            let before =
                |sender: &Log| at.pipe.dir == Dir::ToCore && sender.lacks.is_some() && !earlier;
            if sender.is_some_and(|sender| !before(sender) && (later || !cut(sender))) {
                return Err(PairError::Unsent {
                    log: log.id,
                    n: numbered.n,
                    at,
                });
            }
        }
    }
    Ok(())
}
