//! Finalizing a log once its process has ended (the design's section 7.3):
//! its last segment cut to the bytes written, ending at its last whole
//! line by the loader's own rule; a `cut` line where a torn line was; and
//! an `end` line with the process's exit code, raw. It runs once every
//! writer of the log has ended, so it needs no lock and no wait.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use crate::ids::LogId;
use crate::line::{Cut, End, Kind, Line, Origin};
use crate::load::{LoadError, content, segment_files, split};

/// What finalizing found at the log's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finalized {
    /// The log ended on a whole line.
    Whole,
    /// A torn line of this many bytes was cut off, and a `cut` line
    /// written.
    Cut(NonZeroU64),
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
    /// The log was finalized before.
    Again(LogId),
    /// The last segment could not be cut or written.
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
            Self::Again(log) => write!(f, "{log} was finalized before"),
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
/// The log cannot be read, was finalized before, or its last segment
/// cannot be cut or written.
pub fn finalize(
    folder: &Path,
    log: LogId,
    exit: u32,
    now: u64,
) -> Result<Finalized, FinalizeError> {
    let mut logs = segment_files(folder).map_err(FinalizeError::Load)?;
    let segments = logs.remove(&log).ok_or(FinalizeError::NoLog(log))?;
    let (segment, path) = segments.last().ok_or(FinalizeError::NoLog(log))?;
    let io = |error| FinalizeError::Io {
        path: path.clone(),
        error,
    };
    let bytes = fs::read(path).map_err(io)?;
    let (lines, torn) = split(log, &[(*segment, &bytes)]).map_err(FinalizeError::Load)?;
    let finalized = lines
        .last()
        .and_then(|text| serde_json::from_slice::<Line>(text).ok())
        .is_some_and(|line| matches!(line.kind, Kind::End(_)));
    if finalized {
        return Err(FinalizeError::Again(log));
    }
    // `split` accepted the segment, so its content is whole lines and then
    // the torn bytes: the whole lines end where those begin.
    let written = content(&bytes)
        .ok_or(FinalizeError::Load(LoadError::Torn {
            log,
            segment: *segment,
        }))?
        .len();
    let whole = u64::try_from(written.saturating_sub(torn.len()))
        .map_err(|error| io(std::io::Error::other(error)))?;
    let torn = u64::try_from(torn.len()).ok().and_then(NonZeroU64::new);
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
