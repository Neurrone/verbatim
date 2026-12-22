//! A process's copied ring read as a log ([`crate::copying`]): its frames
//! file with the rest its parent saved laid over it, read forward by each
//! frame's length, and whether the log is whole. A file's length proves
//! nothing: the log ends at the first frame that is malformed or does not
//! follow the last by the ring's own number, so at a hole, at zeros, or where
//! the bytes end inside a frame, and before a `gap` line or a text that is no
//! line.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::num::NonZeroU32;
use std::path::Path;

use super::dump::{Gaps, load_window, start_lines};
use super::{LoadError, Log};
use crate::copying::{RESTS, Rest, Stored, frames_file, rest_file, start_of, stored};
use crate::ids::LogId;
use crate::line::{Kind, StopWhy, Stopped};
use crate::ring::{FrameWindow, run};

/// What came of a process's frames file.
#[derive(Clone, Debug, PartialEq)]
pub enum FramesLog {
    /// Its log.
    Loaded {
        /// The log.
        log: Box<Log>,
        /// None where it is whole: its frames run unbroken to the `stopped`
        /// line of a quit, or to the end its rest gives. Otherwise why it ends
        /// early, in words.
        short: Option<String>,
    },
    /// Copying began in mid-run, and the files hold no whole frame from there
    /// on: how many lines were written before is not known.
    Empty,
    /// The process was ended before its start was written.
    NotRecorded,
}

/// `bytes` as words, without a last one cut short.
fn words(bytes: &[u8]) -> Vec<u64> {
    let (words, _) = bytes.as_chunks::<8>();
    words.iter().map(|word| u64::from_le_bytes(*word)).collect()
}

/// The place `bytes` after `at`.
fn past(at: u64, bytes: usize) -> u64 {
    at.saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX))
}

/// The ring's bytes `file` holds, with `rest`'s laid over them at their own
/// place; as they are where the rest begins past their end, and none where it
/// begins before them. A stop's ends them.
fn laid(file: &Stored<'_>, rest: &Stored<'_>, end: Rest) -> Option<Vec<u8>> {
    let from = usize::try_from(rest.at.checked_sub(file.at)?).ok()?;
    let Some((before, _)) = file.ring.split_at_checked(from) else {
        return Some(file.ring.to_vec());
    };
    // Its copier may have gone on after the rest was read.
    let after = match end {
        Rest::Ended => file.ring.get(from.checked_add(rest.ring.len())?..),
        Rest::Stopped => None,
    };
    Some([before, rest.ring, after.unwrap_or_default()].concat())
}

/// Loads `id`'s log from its frames file's bytes, `file`, and those of its
/// rest, where its parent saved one, at the end it gives.
///
/// # Errors
///
/// A file is another's, the rest begins before the file does,
/// or the log's lines break one of the format's rules, as for
/// [`load_dump`](super::load_dump).
pub fn load_frames(
    id: LogId,
    file: &[u8],
    rest: Option<(Rest, &[u8])>,
) -> Result<FramesLog, LoadError> {
    match read_frames(id, file, rest)? {
        Some(read) => log_of(id, read),
        None => Ok(FramesLog::NotRecorded),
    }
}

/// A process's frames, read from its files, which hold as much again.
struct Read {
    window: FrameWindow,
    /// The place of the first of the ring's bytes held.
    at: u64,
    /// Why the frames end, where they are broken.
    broken: Option<String>,
    /// The end its parent saved its rest at, and the place its ring was then
    /// written to.
    end: Option<(Rest, u64)>,
}

/// The frames of `file` and `rest`; none where the start was not written.
fn read_frames(
    id: LogId,
    file: &[u8],
    rest: Option<(Rest, &[u8])>,
) -> Result<Option<Read>, LoadError> {
    let image = |why: String| LoadError::Image { log: id, why };
    let Some(file) = stored(file).map_err(image)? else {
        return Ok(None);
    };
    let start = run(&words(file.start), Some(0));
    if start.broken.is_some() {
        return Ok(None);
    }
    // One whose bytes did not reach the disk before Windows crashed is none.
    let rest = rest.and_then(|(end, rest)| Some((end, stored(rest).ok().flatten()?)));
    let stream = match &rest {
        None => words(file.ring),
        Some((end, rest)) => words(
            &laid(&file, rest, *end)
                .ok_or_else(|| image("its rest begins before its file does".to_owned()))?,
        ),
    };
    let from_start = file.at == 0;
    let ring = run(&stream, from_start.then_some(0));
    Ok(Some(Read {
        window: FrameWindow {
            start: start.frames,
            ring: ring.frames,
            from_start,
        },
        at: file.at,
        broken: ring.broken,
        end: rest.map(|(end, rest)| (end, past(rest.at, rest.ring.len()))),
    }))
}

/// The log `read`'s frames hold.
fn log_of(id: LogId, read: Read) -> Result<FramesLog, LoadError> {
    let Read {
        window,
        at,
        broken,
        end,
    } = read;
    if !window.from_start && window.ring.is_empty() {
        return Ok(FramesLog::Empty);
    }
    let (log, held, before) = load_window(id, window, Gaps::EndTheLog)?;
    let at = past(at, held.saturating_mul(8));
    let short = match (stopped(&log), end) {
        (Some(StopWhy::Quit), _) => None,
        (Some(StopWhy::Failed(why)), _) => Some(format!("its recorder failed: {why}")),
        (None, Some((_, end))) if at >= end => None,
        (None, _) => {
            let why = before.or(broken);
            let why = why.unwrap_or_else(|| "nothing holds what its ring had after".to_owned());
            Some(format!("it ends at {at}: {why}"))
        }
    };
    Ok(FramesLog::Loaded {
        log: Box::new(log),
        short,
    })
}

/// The logs whose frames files the folder `logs` holds, in the order of
/// their ids.
///
/// # Errors
///
/// It cannot be listed, a file cannot be read, or it holds another file.
pub fn frames_logs(logs: &Path) -> Result<Vec<LogId>, LoadError> {
    let io = |error| LoadError::Io {
        path: logs.to_owned(),
        error,
    };
    let mut found = Vec::new();
    for entry in fs::read_dir(logs).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        let (id, kind) = name
            .and_then(|name| name.split_once('.'))
            .and_then(|(id, kind)| Some((id.parse::<LogId>().ok()?, kind)))
            .ok_or_else(|| LoadError::Stray(path.clone()))?;
        // A rest whose parent ended as it wrote it, a part, proves nothing.
        let rest = kind.strip_suffix(".part").unwrap_or(kind);
        if kind == "frames" {
            found.push(id);
        } else if !RESTS.contains(&rest) {
            return Err(LoadError::Stray(path));
        }
    }
    found.sort();
    Ok(found)
}

/// The bytes of the file named `name` in `logs`; none where there is none.
fn bytes_of(logs: &Path, name: &str) -> Result<Option<Vec<u8>>, LoadError> {
    let path = logs.join(name);
    match fs::read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(LoadError::Io { path, error }),
    }
}

/// Loads `id`'s log from its files in the folder `logs`, with the end whose rest
/// it was read to: a stop's, or else its process's. One with no frames file was
/// not recorded.
///
/// # Errors
///
/// A file cannot be read, or as [`load_frames`].
pub fn load_recorded(logs: &Path, id: LogId) -> Result<(FramesLog, Option<Rest>), LoadError> {
    let Some(file) = bytes_of(logs, &frames_file(id))? else {
        return Ok((FramesLog::NotRecorded, None));
    };
    let mut rest = None;
    // A process that ran on past a stop may have ended before it was sealed.
    for end in [Rest::Stopped, Rest::Ended] {
        if rest.is_none() {
            rest = bytes_of(logs, &rest_file(id, end))?.map(|bytes| (end, bytes));
        }
    }
    let rest = rest.as_ref().map(|(end, bytes)| (*end, bytes.as_slice()));
    let read = read_frames(id, &file, rest)?;
    let end = read.as_ref().and_then(|read| read.end);
    // Its lines take several times its size.
    drop(file);
    let log = read.map_or(Ok(FramesLog::NotRecorded), |read| log_of(id, read))?;
    Ok((log, end.map(|(end, _)| end)))
}

/// The process that writes `id`'s log in `logs`, its id and creation time;
/// none before its start was written.
///
/// # Errors
///
/// The start of its frames file, which is all that is read, cannot be, or is
/// not a log's.
pub fn process_of(logs: &Path, id: LogId) -> Result<Option<(NonZeroU32, u64)>, LoadError> {
    let path = logs.join(frames_file(id));
    let bytes = match start_of(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(LoadError::Io { path, error }),
    };
    let start = stored(&bytes).map_err(|why| LoadError::Image { log: id, why })?;
    let Some(start) = start.map(|file| run(&words(file.start), Some(0))) else {
        return Ok(None);
    };
    if start.broken.is_some() {
        return Ok(None);
    }
    let (_, lines) = start_lines(id, &start.frames, &mut BTreeMap::new())?;
    Ok(lines.first().and_then(|(_, line)| {
        let Kind::Process(process) = &line.kind else {
            return None;
        };
        Some((process.pid, process.created))
    }))
}

/// Why `log`'s recorder stopped, where its last line says so.
fn stopped(log: &Log) -> Option<&StopWhy> {
    if let Kind::Stopped(Stopped { why }) = &log.lines.last()?.line.kind {
        Some(why)
    } else {
        None
    }
}
