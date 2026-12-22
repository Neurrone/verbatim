//! A process's copied ring read as a log ([`crate::copying`]): its frames
//! file with the rest its parent saved laid over it, read forward by each
//! frame's length, and whether the log is whole. A file's length proves
//! nothing: the log ends at the first frame that is malformed or does not
//! follow the last by the ring's own number, so at a hole, at zeros, or where
//! the bytes end inside a frame, and before a `gap` line or a text that is no
//! line.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufReader, Seek, SeekFrom};
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;

use super::dump::{Gaps, Held, read_window, start_lines};
use super::{LoadError, Log, Piece, Read};
use crate::copying::{RESTS, Rest, Stored, frames_file, rest_file, stored};
use crate::ids::LogId;
use crate::line::{Kind, StopWhy};
use crate::ring::{Frames, run};

/// What came of a process's frames file, its log given as an `L`.
#[derive(Clone, Debug, PartialEq)]
pub enum FramesLog<L = Box<Log>> {
    /// Its log.
    Loaded {
        /// The log.
        log: L,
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

/// Stretches of files read as one stream, one after another: each a file, the
/// place to read on from and how many bytes are left.
struct Laid<F>(VecDeque<(F, u64, u64)>);

impl<F: io::Read + Seek> io::Read for Laid<F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.retain(|(.., left)| *left > 0);
        let Some((file, at, left)) = self.0.front_mut() else {
            return Ok(0);
        };
        let most = usize::try_from(*left).unwrap_or(usize::MAX);
        let most = most.min(buffer.len());
        // The file may be another stretch's too.
        file.seek(SeekFrom::Start(*at))?;
        let read = file.read(buffer.get_mut(..most).unwrap_or_default())?;
        let took = u64::try_from(read).unwrap_or(u64::MAX);
        *at = at.saturating_add(took);
        *left = left.saturating_sub(took);
        Ok(read)
    }
}

/// The ring's bytes `file` holds, with `rest`'s laid over them at their own
/// place; as they are where the rest begins past their end, and none where it
/// begins before them. A stop's ends them.
fn laid<F: Clone>(file: Stored<F>, rest: Option<(Rest, Stored<F>)>) -> Option<Laid<F>> {
    let whole = (file.file.clone(), file.from, file.held);
    let Some((end, rest)) = rest else {
        return Some(Laid([whole].into()));
    };
    let before = rest.at.checked_sub(file.at)?;
    if before > file.held {
        return Some(Laid([whole].into()));
    }
    let past = before.saturating_add(rest.held);
    // Its copier may have gone on after the rest was read.
    let after = match end {
        Rest::Ended => file.held.saturating_sub(past),
        Rest::Stopped => 0,
    };
    let stretches = [
        (file.file.clone(), file.from, before),
        (rest.file, rest.from, rest.held),
        (file.file, file.from.saturating_add(past), after),
    ];
    Some(Laid(stretches.into()))
}

/// How much of a file is read at once.
const BUFFER: usize = 1 << 16;

/// Reads `id`'s log from its frames file, `file`, and its rest, where its parent
/// saved one, at the end it gives: each blob and line is given to `take` as it is
/// read, and none is kept.
fn read<F: io::Read + Seek + Clone>(
    id: LogId,
    (path, file, rest): (&Path, F, Option<(Rest, F)>),
    take: impl FnMut(Piece),
) -> Result<(FramesLog<Read>, Option<Rest>), LoadError> {
    let image = |why: String| LoadError::Image { log: id, why };
    let io = |error| LoadError::Io {
        path: path.to_owned(),
        error,
    };
    let Some(file) = stored(file).map_err(io)?.map_err(image)? else {
        return Ok((FramesLog::NotRecorded, None));
    };
    let (start, None) = run(&file.start) else {
        return Ok((FramesLog::NotRecorded, None));
    };
    let rest = match rest {
        // One whose bytes did not reach the disk before Windows crashed is none.
        Some((end, rest)) => (stored(rest).map_err(io)?.ok().flatten()).map(|rest| (end, rest)),
        None => None,
    };
    let end = rest.as_ref().map(|(end, _)| *end);
    let written = (rest.as_ref()).map(|(_, rest)| rest.at.saturating_add(rest.held));
    let (at, from_start) = (file.at, file.at == 0);
    let ring =
        laid(file, rest).ok_or_else(|| image("its rest begins before its file does".to_owned()))?;
    let length = (ring.0.iter()).fold(0_u64, |sum, (.., left)| sum.saturating_add(*left));
    let ring = BufReader::with_capacity(BUFFER, ring);
    let mut frames = Frames::new(ring, length, from_start.then_some(0));
    let mut ring = (frames.by_ref()).map(|frame| frame.map_err(io)).peekable();
    if !from_start && ring.peek().is_none() {
        return Ok((FramesLog::Empty, end));
    }
    let window = (start.as_slice(), ring, from_start);
    let (log, held, ended) = read_window(id, window, Gaps::EndTheLog, take)?;
    let held = u64::try_from(held).unwrap_or(u64::MAX);
    let at = at.saturating_add(held.saturating_mul(8));
    let short = match (&log.stopped, written) {
        (Some(StopWhy::Quit), _) => None,
        (Some(StopWhy::Failed(why)), _) => Some(format!("its recorder failed: {why}")),
        (None, Some(written)) if at >= written => None,
        (None, _) => {
            let why = ended.or(frames.broken);
            let why = why.unwrap_or_else(|| "nothing holds what its ring had after".to_owned());
            Some(format!("it ends at {at}: {why}"))
        }
    };
    Ok((FramesLog::Loaded { log, short }, end))
}

/// The whole log that `read` reads, its lines held to the format's rules.
fn whole<E>(
    id: LogId,
    read: impl FnOnce(&mut dyn FnMut(Piece)) -> Result<(FramesLog<Read>, E), LoadError>,
) -> Result<(FramesLog, E), LoadError> {
    let mut held = Held::default();
    let (log, end) = read(&mut |piece| held.take(piece))?;
    let log = match log {
        FramesLog::Loaded { log, short } => FramesLog::Loaded {
            log: Box::new(held.log(id, log)?),
            short,
        },
        FramesLog::Empty => FramesLog::Empty,
        FramesLog::NotRecorded => FramesLog::NotRecorded,
    };
    Ok((log, end))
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
    let rest = rest.map(|(end, rest)| (end, io::Cursor::new(rest)));
    let files = (Path::new(""), io::Cursor::new(file), rest);
    Ok(whole(id, |take| read(id, files, take))?.0)
}

/// Reads `id`'s log from its files in the folder `logs`, with the end whose rest
/// it was read to: a stop's, or else its process's. Each blob and line is given to
/// `take` as it is read, held to no rule but that the process is its own. One
/// with no frames file was not recorded.
///
/// # Errors
///
/// A file cannot be read or is another's, the rest begins before the frames file
/// does, or a line is another process's.
pub fn read_recorded(
    logs: &Path,
    id: LogId,
    take: impl FnMut(Piece),
) -> Result<(FramesLog<Read>, Option<Rest>), LoadError> {
    let path = logs.join(frames_file(id));
    let Some(file) = opened(&path)? else {
        return Ok((FramesLog::NotRecorded, None));
    };
    let mut rest = None;
    // A process that ran on past a stop may have ended before it was sealed.
    for end in [Rest::Stopped, Rest::Ended] {
        if rest.is_none() {
            rest = opened(&logs.join(rest_file(id, end)))?.map(|file| (end, file));
        }
    }
    read(id, (&path, file, rest), take)
}

/// Loads `id`'s whole log from its files in the folder `logs`, as
/// [`read_recorded`] reads it.
///
/// # Errors
///
/// As [`read_recorded`], or a line breaks one of the format's rules.
pub fn load_recorded(logs: &Path, id: LogId) -> Result<(FramesLog, Option<Rest>), LoadError> {
    whole(id, |take| read_recorded(logs, id, take))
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

/// The file at `path`; none where there is none.
fn opened(path: &Path) -> Result<Option<Arc<File>>, LoadError> {
    match File::open(path) {
        Ok(file) => Ok(Some(Arc::new(file))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(LoadError::Io {
            path: path.to_owned(),
            error,
        }),
    }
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
    let Some(file) = opened(&path)? else {
        return Ok(None);
    };
    let start = stored(file).map_err(|error| LoadError::Io { path, error })?;
    let start = start.map_err(|why| LoadError::Image { log: id, why })?;
    let Some((start, None)) = start.map(|file| run(&file.start)) else {
        return Ok(None);
    };
    let (_, lines) = start_lines(id, &start, &mut BTreeMap::new())?;
    Ok(lines.first().and_then(|line| {
        let Kind::Process(process) = &line.line.kind else {
            return None;
        };
        Some((process.pid, process.created))
    }))
}
