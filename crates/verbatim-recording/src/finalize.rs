//! Finalizing a log once its process has ended
//! (`docs/design/recording.md`, section 7.3): the segments prepared ahead
//! and never written deleted; the last segment that holds content cut to
//! the bytes written, ending at its last whole line by the loader's own
//! rule; a `cut` line where a torn line was; and an `end` line with the
//! process's exit code. It runs once every writer of the log has ended, so
//! it needs no lock and no wait, and it may run again over a log it
//! finalized, which it then leaves as it is but for any empty segment
//! still there.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};

use crate::ids::LogId;
use crate::line::{Cut, End, Exit, Kind, Line, Origin};
use crate::load::{LoadError, content, segment_files, split};

/// What finalizing found at the log's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finalized {
    /// The log ended on a whole line.
    Whole,
    /// A torn line of this many bytes was cut off, and a `cut` line
    /// written.
    Cut(NonZeroU64),
    /// The log was finalized before, by an earlier run.
    Before,
    /// No segment held a line, not even the header: its process ended
    /// before its recorder started, and its segments were deleted.
    Empty,
}

/// Why a log could not be finalized; it is left as written, and the
/// loader reads it as unfinalized.
#[derive(Debug)]
pub enum FinalizeError {
    /// The folder or the log's segments could not be read, or a segment is
    /// malformed.
    Load(LoadError),
    /// The folder holds no segment of the log.
    NoLog(LogId),
    /// A segment could not be read, cut, written or deleted.
    Io {
        /// The segment.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// A line could not be written as JSON.
    Encode(serde_json::Error),
}

impl fmt::Display for FinalizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(error) => error.fmt(f),
            Self::NoLog(log) => write!(f, "the folder holds no segment of {log}"),
            Self::Io { path, error } => {
                write!(f, "{} cannot be finalized: {error}", path.display())
            }
            Self::Encode(error) => write!(f, "a finalizing line cannot be written: {error}"),
        }
    }
}

impl std::error::Error for FinalizeError {}

/// Finalizes `log`'s log in `folder`, whose process ended with `exit`, at
/// `now` on the run's clock.
///
/// # Errors
///
/// The log cannot be read, its last line cannot be read as a line, or a
/// segment cannot be cut, written or deleted.
pub fn finalize(
    folder: &Path,
    log: LogId,
    exit: Exit,
    now: u64,
) -> Result<Finalized, FinalizeError> {
    let mut logs = segment_files(folder).map_err(FinalizeError::Load)?;
    let mut segments = logs.remove(&log).ok_or(FinalizeError::NoLog(log))?;
    let io = |path: &Path, error| FinalizeError::Io {
        path: path.to_owned(),
        error,
    };
    // The trailing segments that hold no content, from the last back, then
    // the one before them, which holds the log's end.
    let mut empty: Vec<PathBuf> = Vec::new();
    let (segment, path, bytes) = loop {
        let Some((segment, path)) = segments.pop() else {
            // Every segment was empty: a log whose recorder never started.
            for path in empty {
                fs::remove_file(&path).map_err(|error| io(&path, error))?;
            }
            return Ok(Finalized::Empty);
        };
        let bytes = fs::read(&path).map_err(|error| io(&path, error))?;
        match content(&bytes) {
            Some([]) => empty.push(path),
            Some(_) => break (segment, path, bytes),
            None => return Err(FinalizeError::Load(LoadError::Torn { log, segment })),
        }
    };
    let outcome = finalize_segment(log, segment, &path, &bytes, exit, now)?;
    // Deleted once the end is written, so that a log is never left with
    // its end neither written nor about to be.
    for path in empty {
        fs::remove_file(&path).map_err(|error| io(&path, error))?;
    }
    Ok(outcome)
}

/// Cuts `path`, the segment `segment` holding `log`'s end, to its last
/// whole line and writes the finalizing lines after it, unless it already
/// ends with `end`.
fn finalize_segment(
    log: LogId,
    segment: NonZeroU32,
    path: &Path,
    bytes: &[u8],
    exit: Exit,
    now: u64,
) -> Result<Finalized, FinalizeError> {
    let io = |error| FinalizeError::Io {
        path: path.to_owned(),
        error,
    };
    let (lines, torn) = split(log, &[(segment, bytes)]).map_err(FinalizeError::Load)?;
    if let Some(text) = lines.last() {
        let last = serde_json::from_slice::<Line>(text).map_err(|error| {
            FinalizeError::Load(LoadError::Line {
                source: log.to_string(),
                place: lines.len(),
                why: error.to_string(),
            })
        })?;
        if matches!(last.kind, Kind::End(_)) && torn.is_empty() {
            return Ok(Finalized::Before);
        }
    }
    // `split` accepted the segment, so its content is whole lines and then
    // the torn bytes: the whole lines end where those begin.
    let written = content(bytes)
        .ok_or(FinalizeError::Load(LoadError::Torn { log, segment }))?
        .len();
    let whole = u64::try_from(written.saturating_sub(torn.len()))
        .map_err(|error| io(std::io::Error::other(error)))?;
    let torn = NonZeroU64::new(
        u64::try_from(torn.len()).map_err(|error| io(std::io::Error::other(error)))?,
    );
    let mut text = String::new();
    let mut add = |kind: Kind| -> Result<(), FinalizeError> {
        let line = Line {
            p: log,
            th: Origin::Finalizer,
            t: now,
            kind,
        };
        text.push_str(&line.text().map_err(FinalizeError::Encode)?);
        Ok(())
    };
    if let Some(torn) = torn {
        add(Kind::Cut(Cut { torn }))?;
    }
    add(Kind::End(End { exit }))?;
    let file = OpenOptions::new().write(true).open(path).map_err(io)?;
    file.set_len(whole).map_err(io)?;
    let mut file = OpenOptions::new().append(true).open(path).map_err(io)?;
    file.write_all(text.as_bytes()).map_err(io)?;
    file.sync_all().map_err(io)?;
    Ok(torn.map_or(Finalized::Whole, Finalized::Cut))
}
