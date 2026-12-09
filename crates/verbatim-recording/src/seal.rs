//! Sealing (the design's sections 3.12 and 6.1): every log of a recording
//! merged into one JSON Lines file with one header.
//!
//! Lines of different processes are ordered by one rule: the pipes' edges
//! first, then the shared clock, then the process. A message's `send` line
//! in its sender's log and its `receive` line in its receiver's name the
//! same pipe and place, so every line before the `send` comes before every
//! line after the `receive`; within those edges the earlier time comes
//! first, and the process's id breaks a tie. Each process's lines keep
//! their own order, so the sealed file numbers each process's lines as
//! its log did.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU64;

use crate::ids::{Dir, LogId, PipePlace, Role};
use crate::line::{Header, Kind, Sent, header_text};
use crate::load::{Ending, Folder, Log};

/// Why a recording could not be sealed.
#[derive(Debug)]
pub enum SealError {
    /// The folder holds no log.
    Empty,
    /// A log's header differs from the first log's.
    Headers(LogId),
    /// A pipe message was sent at one place twice.
    SentTwice(PipePlace),
    /// A message was received with no `send` line in its sender's log,
    /// which lost no line.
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
    /// The edges and the logs' own orders contradict each other.
    Cycle,
    /// A line could not be written as JSON.
    Encode(serde_json::Error),
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the recording holds no log"),
            Self::Headers(log) => write!(f, "{log}'s header differs from the recording's"),
            Self::SentTwice(at) => write!(f, "two messages were sent at {at:?}"),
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
            Self::Cycle => f.write_str("the pipes' edges contradict the logs' own orders"),
            Self::Encode(error) => write!(f, "a line cannot be written as JSON: {error}"),
        }
    }
}

impl std::error::Error for SealError {}

/// A sealed recording: its text, and the logs that were not finalized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    /// The file's text: the header, then every line in the sealed order.
    pub text: String,
    /// The logs whose process's end was not finalized.
    pub unfinalized: Vec<LogId>,
}

/// Whether `log` may write a line of the pipe `at` that goes the way its
/// sending side says, `sending`.
fn is_end(log: LogId, at: PipePlace, sending: bool) -> bool {
    let child = at.pipe.child;
    let from_child = matches!(at.pipe.dir, Dir::ToCore);
    let core_side = log.role == Role::Core && log.generation == child.generation;
    if sending == from_child {
        log == child
    } else {
        core_side
    }
}

/// Seals `folder`'s logs into one file.
///
/// # Errors
///
/// The logs' headers differ, a pipe's lines do not pair, or the edges
/// contradict the logs' orders.
pub fn seal(folder: &Folder) -> Result<Sealed, SealError> {
    let first = folder.logs.first().ok_or(SealError::Empty)?;
    let header: &Header = &first.header;
    if let Some(other) = folder.logs.iter().find(|log| log.header != *header) {
        return Err(SealError::Headers(other.id));
    }
    let gapped: BTreeSet<LogId> = folder
        .logs
        .iter()
        .filter(|log| {
            log.lines
                .iter()
                .any(|line| matches!(line.line.kind, Kind::Gap(_)))
        })
        .map(|log| log.id)
        .collect();
    let mut sends: BTreeMap<PipePlace, (usize, usize)> = BTreeMap::new();
    for (index, log) in folder.logs.iter().enumerate() {
        for (place, numbered) in log.lines.iter().enumerate() {
            if let Kind::Send(Sent::Pipe(at)) = &numbered.line.kind {
                if !is_end(log.id, *at, true) {
                    return Err(SealError::WrongEnd {
                        log: log.id,
                        n: numbered.n,
                    });
                }
                if sends.insert(*at, (index, place)).is_some() {
                    return Err(SealError::SentTwice(*at));
                }
            }
        }
    }
    // Each `receive` with its `send`, which must be emitted before it.
    let mut waits: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new();
    for (index, log) in folder.logs.iter().enumerate() {
        for (place, numbered) in log.lines.iter().enumerate() {
            let Kind::Receive(receive) = &numbered.line.kind else {
                continue;
            };
            let at = receive.at;
            if !is_end(log.id, at, false) {
                return Err(SealError::WrongEnd {
                    log: log.id,
                    n: numbered.n,
                });
            }
            if let Some(&send) = sends.get(&at) {
                waits.insert((index, place), send);
                continue;
            }
            let sender_lost = folder
                .logs
                .iter()
                .any(|other| gapped.contains(&other.id) && is_end(other.id, at, true));
            if !sender_lost {
                return Err(SealError::Unsent {
                    log: log.id,
                    n: numbered.n,
                    at,
                });
            }
        }
    }
    let mut text = header_text(header).map_err(SealError::Encode)?;
    let mut heads = vec![0_usize; folder.logs.len()];
    loop {
        let ready = folder
            .logs
            .iter()
            .zip(&heads)
            .enumerate()
            .filter_map(|(index, (log, &head))| {
                let line = log.lines.get(head)?;
                let blocked = waits.get(&(index, head)).is_some_and(|&(sender, place)| {
                    heads.get(sender).is_none_or(|&at| at <= place)
                });
                (!blocked).then_some((line.line.t, log.id, index))
            })
            .min();
        let Some((_, _, index)) = ready else {
            break;
        };
        let (Some(log), Some(head)) = (folder.logs.get(index), heads.get_mut(index)) else {
            break;
        };
        if let Some(numbered) = log.lines.get(*head) {
            text.push_str(&numbered.line.text().map_err(SealError::Encode)?);
        }
        *head = head.saturating_add(1);
    }
    let unread = folder
        .logs
        .iter()
        .zip(&heads)
        .any(|(log, &head)| head < log.lines.len());
    if unread {
        return Err(SealError::Cycle);
    }
    let unfinalized = folder
        .logs
        .iter()
        .filter(|log: &&Log| matches!(log.ending, Ending::Unfinalized { .. }))
        .map(|log| log.id)
        .collect();
    Ok(Sealed { text, unfinalized })
}
