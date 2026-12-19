//! Finalizing a log once its process has ended
//! (`books/dev/src/explanation/design/recording.md`, "The recording process"): the segments prepared ahead
//! and never written deleted; the last segment that holds content cut to
//! the bytes written, ending at its last whole line by the loader's own
//! rule; a `cut` line where a torn line was; and an `end` line with the
//! process's exit code. It runs once every writer of the log has ended, so
//! it needs no lock and no wait, and it may run again over a log it
//! finalized, which it then leaves as it is but for any empty segment
//! still there.
//!
//! It applies the loader's rule for a blob's store file too (section 6.6):
//! a log whose line names a blob the store does not hold whole is cut
//! before that line, with a `cut` line naming the blob. It deletes the part
//! files the log's process left in the store, which a writer that died
//! mid-write leaves.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};

use crate::blob::Hash;
use crate::ids::LogId;
use crate::ids::ObjectId;
use crate::line::{Cut, End, Exit, ExitLine, Got, Kind, Line, Origin, Release, Returned, Typed};
use crate::load::{
    BLOBS, Ending, LoadError, Log, content, line_start, load_log, segment_files, split,
};
use verbatim_windows_calls::api::{Call, ProcessCall};

/// What finalizing found at the log's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finalized {
    /// The log ended on a whole line.
    Whole,
    /// A torn line of this many bytes was cut off, and a `cut` line
    /// written.
    Cut(NonZeroU64),
    /// A line named this blob, whose store file is missing or not whole:
    /// the log was cut before it, and a `cut` line written.
    Unstored(Hash),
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
    let store = folder.join(BLOBS);
    delete_parts(&store, log)?;
    if let Some(cut) = unstored(log, &segments, &store)? {
        return cut_unstored(log, &segments, cut, exit, now);
    }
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

/// The exit codes `logs` hold, by process id and creation time, so that a
/// reused id is never taken for another process: the guardian's `exit`
/// lines for Core and the processes left at a generation's end, and Core's
/// own reads of its readers' exits, each the `open` of a process by its id
/// followed by the `created` and `exit_code` calls on the process it
/// opened (`books/dev/src/explanation/design/recording.md`, "The recording process"). A code or creation
/// time whose read failed is no code: that process's end stays unknown.
#[must_use]
pub fn exit_codes<'a>(logs: impl Iterator<Item = &'a Log>) -> BTreeMap<(NonZeroU32, u64), u32> {
    let mut codes = BTreeMap::new();
    for log in logs {
        match log.id {
            LogId::Guardian => guardian_exits(log, &mut codes),
            LogId::Core { .. } => core_exits(log, &mut codes),
            LogId::Reader { .. } => {}
        }
    }
    codes
}

/// The guardian's `exit` lines whose id, creation time and code were read.
fn guardian_exits(log: &Log, codes: &mut BTreeMap<(NonZeroU32, u64), u32>) {
    for numbered in &log.lines {
        if let Kind::Exit(ExitLine {
            pid,
            created: Got::Read(created),
            code: Got::Read(code),
        }) = numbered.line.kind
        {
            codes.insert((pid, created), code);
        }
    }
}

/// Core's process calls, followed by the process each `open` answered:
/// its id from the `open`, its creation time and its exit code from the
/// calls made on it, each answer found by its call's line number.
fn core_exits(log: &Log, codes: &mut BTreeMap<(NonZeroU32, u64), u32>) {
    let mut calls: BTreeMap<NonZeroU64, &ProcessCall> = BTreeMap::new();
    // Each opened process: its id, and its creation time once read.
    let mut opened: BTreeMap<ObjectId, (NonZeroU32, Option<u64>)> = BTreeMap::new();
    for numbered in &log.lines {
        match &numbered.line.kind {
            Kind::Typed(Typed(Call::Process(call))) => {
                calls.insert(numbered.n, call);
            }
            Kind::Returned(Returned { call, answer }) => {
                let Some(call) = calls.remove(call) else {
                    continue;
                };
                let text = answer.text();
                match call {
                    ProcessCall::Open { pid } => {
                        if let Ok(Ok(process)) = serde_json::from_str::<Result<ObjectId, i32>>(text)
                        {
                            opened.insert(process, (NonZeroU32::from(*pid), None));
                        }
                    }
                    ProcessCall::Created { process } => {
                        if let (Some((_, created)), Ok(Ok(at))) = (
                            opened.get_mut(process),
                            serde_json::from_str::<Result<u64, i32>>(text),
                        ) {
                            *created = Some(at);
                        }
                    }
                    ProcessCall::ExitCode { process } => {
                        if let (Some(&(pid, Some(created))), Ok(Ok(code))) = (
                            opened.get(process),
                            serde_json::from_str::<Result<u32, i32>>(text),
                        ) {
                            codes.insert((pid, created), code);
                        }
                    }
                    ProcessCall::Image { .. }
                    | ProcessCall::HasExited { .. }
                    | ProcessCall::Integrity { .. } => {}
                }
            }
            Kind::Release(Release { object }) => {
                opened.remove(object);
            }
            Kind::Typed(_)
            | Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Send(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Due(_)
            | Kind::Panic(_)
            | Kind::Gap(_)
            | Kind::Stopped(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
            | Kind::Exit(_)
            | Kind::Copy(_)
            | Kind::Delivered(_)
            | Kind::Refused(_)
            | Kind::Unwritten(_) => {}
        }
    }
}

/// Deletes the part files `log`'s process left in the blob store `store`,
/// each named `<hash>.<log>.<n>.part`.
fn delete_parts(store: &Path, log: LogId) -> Result<(), FinalizeError> {
    let entries = match fs::read_dir(store) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(FinalizeError::Io {
                path: store.to_owned(),
                error,
            });
        }
    };
    let infix = format!(".{log}.");
    for entry in entries {
        let entry = entry.map_err(|error| FinalizeError::Io {
            path: store.to_owned(),
            error,
        })?;
        let name = entry.file_name();
        let ours = name
            .to_str()
            .is_some_and(|name| name.contains(&infix) && is_part(Path::new(name)));
        if ours {
            let path = entry.path();
            fs::remove_file(&path).map_err(|error| FinalizeError::Io { path, error })?;
        }
    }
    Ok(())
}

/// Where the loader's rule ends `log`, read from its `segments` with its
/// blobs from `store`: the segment, by its place among them, the bytes of
/// it kept, and the blob not held whole; none when no line names such a
/// blob, or the log holds no line.
///
/// # Errors
///
/// A segment cannot be read, or the log does not load.
pub(crate) fn unstored(
    log: LogId,
    segments: &[(NonZeroU32, PathBuf)],
    store: &PathBuf,
) -> Result<Option<(usize, usize, Hash)>, FinalizeError> {
    let mut bytes = Vec::with_capacity(segments.len());
    for (segment, path) in segments {
        let read = fs::read(path).map_err(|error| FinalizeError::Io {
            path: path.clone(),
            error,
        })?;
        bytes.push((*segment, read));
    }
    let views: Vec<(NonZeroU32, &[u8])> = bytes
        .iter()
        .map(|(segment, read)| (*segment, read.as_slice()))
        .collect();
    // A log whose recorder never started holds no line to load.
    if views
        .iter()
        .all(|(_, bytes)| crate::load::content(bytes).is_some_and(<[u8]>::is_empty))
    {
        return Ok(None);
    }
    let loaded = load_log(log, &views, store).map_err(FinalizeError::Load)?;
    let Ending::Unstored { place, hash, .. } = loaded.ending else {
        return Ok(None);
    };
    Ok(line_start(&views, place).map(|(index, keep)| (index, keep, hash)))
}

/// Cuts `log`'s `segments` before the line that names `hash`, which
/// begins `keep` bytes into the segment at `index`: every later segment
/// deleted, that segment cut there, and the finalizing lines written
/// after. A crash at any step leaves a log that loads: the later segments
/// go first, from the last back, so the rest stay numbered without a gap
/// and still hold the line naming the blob, which a finalizing run again
/// cuts; a cut with no end yet loads as a log not finalized.
fn cut_unstored(
    log: LogId,
    segments: &[(NonZeroU32, PathBuf)],
    (index, keep, hash): (usize, usize, Hash),
    exit: Exit,
    now: u64,
) -> Result<Finalized, FinalizeError> {
    let Some((_, path)) = segments.get(index) else {
        return Err(FinalizeError::NoLog(log));
    };
    let io = |error| FinalizeError::Io {
        path: path.clone(),
        error,
    };
    let keep = u64::try_from(keep).map_err(|error| io(std::io::Error::other(error)))?;
    let text = finalizing_text(log, Some(Cut::Unstored(hash)), exit, now)?;
    delete_after(segments, index)?;
    cut_at(path, keep).map_err(io)?;
    append_end(path, &text).map_err(io)?;
    Ok(Finalized::Unstored(hash))
}

/// Deletes the segments after the one at `index`, from the last back.
pub(crate) fn delete_after(
    segments: &[(NonZeroU32, PathBuf)],
    index: usize,
) -> Result<(), FinalizeError> {
    for (_, later) in segments.iter().skip(index.saturating_add(1)).rev() {
        fs::remove_file(later).map_err(|error| FinalizeError::Io {
            path: later.clone(),
            error,
        })?;
    }
    Ok(())
}

/// Cuts the segment at `path` to its first `keep` bytes.
pub(crate) fn cut_at(path: &Path, keep: u64) -> std::io::Result<()> {
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_len(keep)?;
    file.sync_all()
}

/// Appends the finalizing lines `text` to the segment at `path`.
pub(crate) fn append_end(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = OpenOptions::new().append(true).open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// The finalizing lines of `log`: its `cut`, if any, then its `end`.
fn finalizing_text(
    log: LogId,
    cut: Option<Cut>,
    exit: Exit,
    now: u64,
) -> Result<String, FinalizeError> {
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
    if let Some(cut) = cut {
        add(Kind::Cut(cut))?;
    }
    add(Kind::End(End { exit }))?;
    Ok(text)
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
    let text = finalizing_text(log, torn.map(Cut::Torn), exit, now)?;
    let file = OpenOptions::new().write(true).open(path).map_err(io)?;
    file.set_len(whole).map_err(io)?;
    let mut file = OpenOptions::new().append(true).open(path).map_err(io)?;
    file.write_all(text.as_bytes()).map_err(io)?;
    file.sync_all().map_err(io)?;
    Ok(torn.map_or(Finalized::Whole, Finalized::Cut))
}

/// Whether `name` is a part file's, which a store writes before its rename.
fn is_part(name: &Path) -> bool {
    name.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
}
