//! Sealing: every log of a recording merged into one JSON Lines file with one header.
//!
//! Lines of different processes are ordered by one rule: the pipes' edges
//! first, then the shared clock, then the process. A message's `send` line
//! in its sender's log and its `receive` line in its receiver's name the
//! same pipe and place, so every line before the `send` comes before every
//! line after the `receive`; within those edges the earlier time comes
//! first, and the process's id breaks a tie. Each process's lines keep
//! their own order, so the sealed file numbers each process's lines as
//! its log did.
//!
//! `verbatim-recording-db`'s `seal_folder` writes a folder's database in
//! this order, as each line's merged place.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU64;

use crate::ids::{Dir, LogId, PipePlace};
use crate::line::{Exit, Header, Kind, Sent, VideoStart};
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
    /// The edges and the logs' own orders contradict each other.
    Cycle,
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the recording holds no log"),
            Self::Headers(log) => write!(f, "{log}'s header differs from the recording's"),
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
            Self::Cycle => f.write_str("the pipes' edges contradict the logs' own orders"),
        }
    }
}

impl std::error::Error for SealError {}

/// A recording's merged order: its header, every line's place, and the
/// logs that were not finalized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    /// The recording's header: the logs' one header, with the video start.
    pub header: Header,
    /// Every line in the merged order, as its log's index in the folder and
    /// its own index in its log.
    pub order: Vec<(usize, usize)>,
    /// The logs whose process's end was not finalized.
    pub unfinalized: Vec<LogId>,
}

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

/// Merges `folder`'s logs into one order under one header, which holds
/// `video`, the video's start where the recording has one.
///
/// # Errors
///
/// The logs' headers differ, a pipe's lines do not pair, or the edges
/// contradict the logs' orders.
pub fn seal(folder: &Folder, video: VideoStart) -> Result<Sealed, SealError> {
    let first = folder.logs.first().ok_or(SealError::Empty)?;
    if let Some(other) = folder.logs.iter().find(|log| log.header != first.header) {
        return Err(SealError::Headers(other.id));
    }
    let header = Header {
        video,
        ..first.header.clone()
    };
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
    let mut received: BTreeSet<PipePlace> = BTreeSet::new();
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
            if !received.insert(at) {
                return Err(SealError::ReceivedTwice(at));
            }
            if let Some(&send) = sends.get(&at) {
                waits.insert((index, place), send);
                continue;
            }
            // One sent after its sender's log was cut, by a process that was not
            // recorded, by Core after a stop or by a reader before its log began
            // lacks its `send`: Core begins to record before it has any reader do
            // so, and at a stop its rest is saved before theirs. A reader's `send` lost
            // between its log's beginning and the first it holds passes as one from
            // before: only its frames' numbers tell of a lost line.
            let on_pipe = |held: &PipePlace| held.pipe == at.pipe;
            let later = sends.range(at..).next().is_some_and(|(at, _)| on_pipe(at));
            let earlier = sends
                .range(..at)
                .next_back()
                .is_some_and(|(at, _)| on_pipe(at));
            let ran_on = Ending::Finalized { exit: Exit::RanOn };
            let cut = |log: &Log| {
                (at.pipe.dir == Dir::ToChild && log.ending == ran_on)
                    || (log.lines.iter()).any(|line| matches!(line.line.kind, Kind::Cut(_)))
            };
            let sender = (folder.logs.iter()).find(|other| is_end(other.id, at, true));
            let before =
                |sender: &Log| at.pipe.dir == Dir::ToCore && sender.lacks.is_some() && !earlier;
            if sender.is_some_and(|sender| !before(sender) && (later || !cut(sender))) {
                return Err(SealError::Unsent {
                    log: log.id,
                    n: numbered.n,
                    at,
                });
            }
        }
    }
    let mut order = Vec::new();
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
        // `ready` chose a log with a line at its head.
        let Some(head) = heads.get_mut(index) else {
            break;
        };
        order.push((index, *head));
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
        .filter(|log: &&Log| log.ending == Ending::Unfinalized)
        .map(|log| log.id)
        .collect();
    Ok(Sealed {
        header,
        order,
        unfinalized,
    })
}
