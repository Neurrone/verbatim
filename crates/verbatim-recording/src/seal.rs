//! Sealing (`docs/design/recording.md`, sections 3.12, 6.1 and 7.3): every
//! log of a recording merged into one JSON Lines file with one header.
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
//! [`seal_folder`] is the finalizing's last step: once every log of a
//! folder is finalized, it writes the folder's `recording.jsonl` and
//! deletes the logs' segments; a folder it cannot seal keeps them. The
//! folder's blob store stays beside `recording.jsonl`, which names its
//! files by hash (section 6.6), less the files no line names, which a
//! process that died between its store and its line leaves.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use crate::blob::Hash;
use crate::ids::{Dir, LogId, PipePlace};
use crate::line::{Header, Kind, Sent, StopWhy, VideoStart, header_text};
use crate::load::{BLOBS, Ending, Folder, LoadError, Log, TypedLines, load_folder, segment_files};
use crate::video::{VideoError, load_video};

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
    /// A message was received with no `send` line in its sender's log,
    /// which neither lost a line nor stopped recording for a failure.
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

/// Whether `log` may have sent a message without its `send` line: it lost
/// lines, or it stopped recording for a failure while its process ran on.
fn may_have_lost_sends(log: &Log) -> bool {
    log.lines.iter().any(|line| {
        matches!(
            line.line.kind,
            Kind::Gap(_)
                | Kind::Stopped(crate::line::Stopped {
                    why: StopWhy::Failed(_)
                })
        )
    })
}

/// Seals `folder`'s logs into one file, whose header holds `video`, the
/// video's start where the recording has one.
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
    let header = &Header {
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
            let sender_lost = folder
                .logs
                .iter()
                .any(|other| is_end(other.id, at, true) && may_have_lost_sends(other));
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
        .filter(|log: &&Log| {
            matches!(
                log.ending,
                Ending::Unfinalized { .. } | Ending::Unstored { .. }
            )
        })
        .map(|log| log.id)
        .collect();
    Ok(Sealed { text, unfinalized })
}

/// Why a folder was not sealed; its logs are kept as they were.
#[derive(Debug)]
pub enum SealFolderError {
    /// The folder could not be loaded.
    Load(LoadError),
    /// These logs are not finalized, so their processes may still write.
    Unfinalized(Vec<LogId>),
    /// The logs could not be sealed.
    Seal(SealError),
    /// The folder's `video.jsonl` could not be read for the video start.
    Video(VideoError),
    /// A file could not be written, renamed or deleted.
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
}

impl fmt::Display for SealFolderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(error) => error.fmt(f),
            Self::Unfinalized(logs) => {
                f.write_str("not finalized, so not sealed:")?;
                for log in logs {
                    write!(f, " {log}")?;
                }
                Ok(())
            }
            Self::Seal(error) => error.fmt(f),
            Self::Video(error) => error.fmt(f),
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for SealFolderError {}

/// Seals `folder`, whose logs are all finalized, into its
/// `recording.jsonl`, written whole under a `.part` name and renamed, then
/// deletes the blobs no line names and every log's segments; the path of
/// the file written. A folder
/// whose `recording.jsonl` was written before, by a run that ended before
/// it deleted every segment, has the segments left deleted, since the file
/// holds them.
///
/// # Errors
///
/// The folder cannot be loaded, its typed lines read by `typed`, a log is
/// not finalized, the logs cannot be
/// sealed, or a file cannot be written, renamed or deleted. Until the
/// rename, every log is kept as it was.
pub fn seal_folder(folder: &Path, typed: &dyn TypedLines) -> Result<PathBuf, SealFolderError> {
    let io = |path: &Path, error| SealFolderError::Io {
        path: path.to_owned(),
        error,
    };
    let path = folder.join("recording.jsonl");
    let sealed_before = fs::exists(&path).map_err(|error| io(&path, error))?;
    if !sealed_before {
        let loaded = load_folder(folder, typed).map_err(SealFolderError::Load)?;
        let video_path = folder.join("video.jsonl");
        let video = match fs::read(&video_path) {
            Ok(bytes) => match load_video(&bytes).map_err(SealFolderError::Video)?.start() {
                Some(at) => VideoStart::At(at),
                None => VideoStart::None,
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => VideoStart::None,
            Err(error) => return Err(io(&video_path, error)),
        };
        let sealed = seal(&loaded, video).map_err(SealFolderError::Seal)?;
        if !sealed.unfinalized.is_empty() {
            return Err(SealFolderError::Unfinalized(sealed.unfinalized));
        }
        let part = folder.join("recording.jsonl.part");
        fs::write(&part, &sealed.text).map_err(|error| io(&part, error))?;
        fs::rename(&part, &path).map_err(|error| io(&path, error))?;
        let named: BTreeSet<Hash> = loaded
            .logs
            .iter()
            .flat_map(|log| log.blobs.keys().copied())
            .collect();
        delete_unnamed(&folder.join(BLOBS), &named)?;
    }
    let logs = segment_files(folder).map_err(SealFolderError::Load)?;
    for segments in logs.into_values() {
        for (_, segment) in segments {
            fs::remove_file(&segment).map_err(|error| io(&segment, error))?;
        }
    }
    Ok(path)
}

/// Deletes each file of the blob store `store` that `named` does not hold:
/// one no line names. A folder with no store stored nothing.
fn delete_unnamed(store: &Path, named: &BTreeSet<Hash>) -> Result<(), SealFolderError> {
    let io = |path: &Path, error| SealFolderError::Io {
        path: path.to_owned(),
        error,
    };
    let entries = match fs::read_dir(store) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io(store, error)),
    };
    for entry in entries {
        let entry = entry.map_err(|error| io(store, error))?;
        let hash = entry.file_name().to_str().and_then(Hash::parse);
        if !hash.is_some_and(|hash| named.contains(&hash)) {
            let path = entry.path();
            fs::remove_file(&path).map_err(|error| io(&path, error))?;
        }
    }
    Ok(())
}
