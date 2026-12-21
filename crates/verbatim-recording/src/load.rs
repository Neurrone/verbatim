//! The loader: a
//! recording's folder, or a sealed recording, read into logs that hold
//! only what a recording may, each line numbered as its process numbered
//! it.
//!
//! The loader owns the rule for a log that ended mid-line, which
//! finalizing applies too: a log is a sequence of segment files, each
//! created at full size and filled from its start, so a segment's content
//! ends at its first zero byte, and no line spans two segments. A process
//! that crashed or was ended during a copy leaves at most one torn line,
//! since one lock orders every copy: the last line before the trailing
//! segments that hold no content, which the process prepared ahead and
//! never wrote. The loader accepts it there, as the log's cut, and refuses
//! a torn line anywhere else, and a segment with no content before one
//! with content.
//!
//! What it refuses, once, so the replay sees only loaded types: a line
//! of another process; a thread's line before its `thread` line; a thread
//! numbered out of order or twice; an `answer` to no call of its thread, or
//! a second answer to one; a `take` of a stamp no `send` or `receive` line
//! holds; a reference to an object no answer or callback gave; a `copy`
//! numbered as another reference; an object given under a clone's number;
//! a `release` of a reference no line gave;
//! any line
//! after the `stopped` line but finalizing's; and any line after
//! finalizing's `end`. Every line, written or lost, took a number, so after
//! a `gap` it accepts what refers to a line lost in it: a `take` of a lost
//! stamp, an `answer` to a lost call, a reference to an object a lost line
//! gave, and the lines of a thread whose `thread` line was lost. A `gap` or
//! `stopped` line may be written by a thread before its `thread` line,
//! since it is written by whichever thread writes next.
//!
//! It owns the rule for a blob's store file too: a store file
//! is good when it exists and its bytes hash to its name. An unfinalized log
//! is read up to, not including, the first line that names a blob whose file
//! is not good, and ends there, as at a torn line; finalizing cuts it there.
//! In a finalized or sealed log such a line is a malformed recording.

mod blobs;
mod check;
mod dump;
mod given;
mod parts;
mod start;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::blob::Hash;
use crate::extra::Extra;
use crate::ids::LogId;
use crate::line::{Exit, Header, HeaderLine, Line, VERSION};

pub use blobs::{BLOBS, BlobSource};
use check::check;
pub use dump::{Dumped, Overwritten, bound, load_dump, load_dump_folder};
pub use start::{Unusable, start_points, usable};

/// One process's log, loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct Log {
    /// The process's log.
    pub id: LogId,
    /// Its header.
    pub header: Header,
    /// Its lines in order, each with its number.
    pub lines: Vec<Numbered>,
    /// How it ended.
    pub ending: Ending,
    /// The blobs its lines name, each read from its store once and found
    /// good, by hash.
    pub blobs: BTreeMap<Hash, Arc<[u8]>>,
}

/// A line with its number in its process's log.
#[derive(Clone, Debug, PartialEq)]
pub struct Numbered {
    /// Its number.
    pub n: NonZeroU64,
    /// The line.
    pub line: Line,
}

/// How a log ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Finalized: its last line is the `end` line, with the process's exit
    /// code.
    Finalized {
        /// The exit code.
        exit: Exit,
    },
    /// Not finalized: the recording process ended before it finalized the
    /// log, or the process still runs.
    Unfinalized {
        /// The bytes of a torn last line, cut off by this load.
        torn: Option<NonZeroU64>,
    },
    /// Not finalized, and read up to line `n`, not included, which names a
    /// blob whose store file is missing or not whole: a process that died
    /// between a store and its line never leaves one, so only a machine's
    /// crash or a disk's fault does.
    Unstored {
        /// The first line not read.
        n: NonZeroU64,
        /// Its place in its log's files, from 1, the header's included,
        /// where finalizing cuts.
        place: usize,
        /// The blob.
        hash: Hash,
    },
    /// Cut at a dump's common window ([`load_dump_folder`]): its process
    /// wrote on past the last line it holds, or its copy was made as it
    /// did.
    Cut {
        /// The bound, on the run's clock in microseconds: each line is
        /// earlier.
        at: u64,
    },
}

/// How much of its process's writing a log's lines span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Span {
    /// Everything written to its end: a log read from its segments.
    Whole,
    /// A dump's window, which stops where the copy did, and whose first
    /// numbers may have been `overwritten`: a delivery written before its
    /// registration's answer is kept though no line of the window gives
    /// its id, since the answer may come after the copy.
    Window(Option<Overwritten>),
}

impl Span {
    /// The window's overwritten numbers; none for a whole log.
    const fn overwritten(self) -> Option<Overwritten> {
        match self {
            Self::Whole => None,
            Self::Window(overwritten) => overwritten,
        }
    }
}

/// What a log does at a line that names a blob its store does not hold
/// whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cuts {
    /// It ends there, or is refused, as [`Cut`] says.
    Ends(Cut),
    /// It does not end there: the line is kept, and no replay starts at
    /// or before it ([`usable`]): a dump's window, whose blob frames the
    /// ring may have overwritten.
    Kept,
}

/// Whether a log may end at a line that names a blob its store does not
/// hold whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// It may, unless finalizing ended it: a log read from its segments.
    Unfinalized,
    /// It may not: a sealed recording's.
    Refused,
}

/// A segment file's name parsed: its log and its place among the log's
/// segments, `<log>-<segment>.jsonl`, the log named as [`LogId`] writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SegmentName {
    /// Its log.
    pub log: LogId,
    /// Its place, from 1.
    pub segment: NonZeroU32,
}

impl SegmentName {
    /// The file name.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}-{}.jsonl", self.log, self.segment)
    }

    /// The segment name `file_name` is; none when it is no segment's.
    #[must_use]
    pub fn parse(file_name: &str) -> Option<Self> {
        let stem = file_name.strip_suffix(".jsonl")?;
        let (log, segment) = stem.rsplit_once('-')?;
        if !segment.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(Self {
            log: log.parse().ok()?,
            segment: segment.parse().ok()?,
        })
    }
}

/// The files of a recording's folder that sealing takes into the database
/// or that finishing the folder itself makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// The runner's markers.
    Markers,
    /// The recording process's account.
    Account,
    /// The token of whoever finishes the folder, which its account is
    /// written into.
    Token,
    /// The sealed recording.
    Database,
    /// The file the sealed recording is written under until it is whole.
    DatabasePart,
    /// The video's lines.
    Video,
}

/// Each named file, with its name.
const NAMED_ENTRIES: [(&str, Named); 6] = [
    ("markers.jsonl", Named::Markers),
    ("recorder.jsonl", Named::Account),
    ("recorder.jsonl.part", Named::Token),
    ("recording.sqlite", Named::Database),
    ("recording.sqlite.part", Named::DatabasePart),
    ("video.jsonl", Named::Video),
];

/// What an entry of a recording's folder is: the one rule for what a
/// folder may hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A segment of a log.
    Segment(SegmentName),
    /// A file that stays beside the database, which lists it.
    Extra(Extra),
    /// The blob store, the folder [`BLOBS`].
    Store,
    /// One of the folder's named files.
    Named(Named),
}

impl Entry {
    /// What the entry named `name` is; none for a name no recording's
    /// folder holds.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        if let Some((_, named)) = NAMED_ENTRIES.iter().find(|(known, _)| *known == name) {
            return Some(Self::Named(*named));
        }
        if name == BLOBS {
            return Some(Self::Store);
        }
        Extra::parse(name)
            .map(Self::Extra)
            .or_else(|| SegmentName::parse(name).map(Self::Segment))
    }

    /// Whether a sealed recording's database holds what is in it, so that
    /// it is deleted once the folder is sealed.
    #[must_use]
    pub const fn is_sealed(&self) -> bool {
        match self {
            Self::Segment(_) | Self::Store | Self::Named(Named::Video) => true,
            Self::Extra(_)
            | Self::Named(
                Named::Markers
                | Named::Account
                | Named::Token
                | Named::Database
                | Named::DatabasePart,
            ) => false,
        }
    }
}

/// Why a recording could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    /// A file could not be read.
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// A folder's entry that is no part of a recording.
    Stray(PathBuf),
    /// A log's segments are not numbered from 1 without a hole.
    Segments(LogId),
    /// A segment's content is malformed: a non-zero byte after its end, or
    /// a torn line before its log's last.
    Torn {
        /// The log.
        log: LogId,
        /// The segment.
        segment: NonZeroU32,
    },
    /// A segment holds no content but a later one does, which a writer
    /// filling its segments in turn never leaves.
    Hole {
        /// The log.
        log: LogId,
        /// The empty segment.
        segment: NonZeroU32,
    },
    /// A log or a sealed recording does not begin with a header of this
    /// format's version.
    Header {
        /// What was found.
        why: String,
    },
    /// A line is not a line of this format.
    Line {
        /// Where: the log, or `sealed` for a sealed recording.
        source: String,
        /// The line's place in its file or files, from 1, the header's
        /// included.
        place: usize,
        /// Why.
        why: String,
    },
    /// A ring's image is not what its writer writes ([`load_dump`]).
    Image {
        /// The log.
        log: LogId,
        /// Why.
        why: String,
    },
    /// A line breaks a rule of the format.
    Rule {
        /// The log.
        log: LogId,
        /// The line's number.
        n: NonZeroU64,
        /// The rule.
        why: String,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, error } => write!(f, "{} cannot be read: {error}", path.display()),
            Self::Stray(path) => write!(f, "{} is no part of a recording", path.display()),
            Self::Segments(log) => write!(f, "{log}'s segments are not numbered from 1 in turn"),
            Self::Torn { log, segment } => {
                write!(
                    f,
                    "{log}'s segment {segment} holds a torn line before its log's last"
                )
            }
            Self::Hole { log, segment } => write!(
                f,
                "{log}'s segment {segment} holds nothing, before a segment that holds lines"
            ),
            Self::Header { why } => write!(f, "no header of format version {VERSION}: {why}"),
            Self::Line { source, place, why } => {
                write!(f, "{source}, line {place}: not a recording's line: {why}")
            }
            Self::Image { log, why } => write!(f, "{log}'s ring: {why}"),
            Self::Rule { log, n, why } => write!(f, "{log}, line {n}: {why}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// A segment's content: the bytes before its first zero byte, with every
/// byte after it zero; none when a non-zero byte follows.
pub(crate) fn content(bytes: &[u8]) -> Option<&[u8]> {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    let (content, rest) = bytes.split_at_checked(end)?;
    all_zero(rest).then_some(content)
}

/// Whether every byte of `bytes` is zero, compared a block at a time: a
/// segment is 64 MiB however little it holds, and in a debug build a look
/// at each byte took most of a recording's finish, nine seconds of a short
/// run's.
fn all_zero(bytes: &[u8]) -> bool {
    const ZEROS: [u8; 4096] = [0; 4096];
    bytes
        .chunks(ZEROS.len())
        .all(|block| ZEROS.starts_with(block))
}

/// Splits a log's `segments`, in order, by the loader's rule, into its
/// whole lines and the bytes of a torn last line: the torn line may end
/// only the last segment that holds content, and the segments after it
/// hold none.
pub(crate) fn split<'a>(
    log: LogId,
    segments: &[(NonZeroU32, &'a [u8])],
) -> Result<(Vec<&'a [u8]>, &'a [u8]), LoadError> {
    let mut bodies = Vec::with_capacity(segments.len());
    for &(segment, bytes) in segments {
        bodies.push((
            segment,
            content(bytes).ok_or(LoadError::Torn { log, segment })?,
        ));
    }
    let mut lines = Vec::new();
    let mut torn: &[u8] = &[];
    let Some(last) = bodies.iter().rposition(|(_, body)| !body.is_empty()) else {
        return Ok((lines, torn));
    };
    for (index, &(segment, body)) in bodies.iter().enumerate().take(last.saturating_add(1)) {
        if body.is_empty() {
            return Err(LoadError::Hole { log, segment });
        }
        let (whole, tail) = match body.iter().rposition(|&byte| byte == b'\n') {
            Some(newline) => body.split_at(newline.saturating_add(1)),
            None => body.split_at(0),
        };
        if !tail.is_empty() {
            if index != last {
                return Err(LoadError::Torn { log, segment });
            }
            torn = tail;
        }
        lines.extend(
            whole
                .split(|&byte| byte == b'\n')
                .filter(|line| !line.is_empty()),
        );
    }
    Ok((lines, torn))
}

/// Where the whole line at `place` begins, counting from 1, the header's
/// included, as [`split`] gives a log's lines: the segment, by its index in
/// `segments`, and the bytes before it there; none past the last line.
pub(crate) fn line_start(segments: &[(NonZeroU32, &[u8])], place: usize) -> Option<(usize, usize)> {
    let mut seen = 0_usize;
    for (index, &(_, bytes)) in segments.iter().enumerate() {
        let body = content(bytes)?;
        let mut offset = 0_usize;
        for line in body.split_inclusive(|&byte| byte == b'\n') {
            if !line.ends_with(b"\n") {
                break;
            }
            // `split` skips an empty line, as it does here.
            if line.len() > 1 {
                seen = seen.checked_add(1)?;
            }
            if seen == place {
                return Some((index, offset));
            }
            offset = offset.checked_add(line.len())?;
        }
    }
    None
}

/// Reads a header line.
fn header_of(text: &[u8]) -> Result<Header, LoadError> {
    let line: HeaderLine = serde_json::from_slice(text).map_err(|error| LoadError::Header {
        why: error.to_string(),
    })?;
    if line.header.version != VERSION {
        return Err(LoadError::Header {
            why: format!("its version is {}", line.header.version),
        });
    }
    Ok(line.header)
}

/// Loads one log from its segments' bytes, in order of their numbers, its
/// blobs read from `store`.
///
/// # Errors
///
/// A segment is malformed, a line is not a recording's line or breaks one
/// of the format's rules, or a blob cannot be read.
pub fn load_log(
    id: LogId,
    segments: &[(NonZeroU32, &[u8])],
    store: &dyn BlobSource,
) -> Result<Log, LoadError> {
    load_span(id, segments, store, Span::Whole)
}

/// [`load_log`], its lines read as `span` says.
fn load_span(
    id: LogId,
    segments: &[(NonZeroU32, &[u8])],
    store: &dyn BlobSource,
    span: Span,
) -> Result<Log, LoadError> {
    let numbered = segments
        .iter()
        .zip(1_u32..)
        .all(|(&(segment, _), expected)| segment.get() == expected);
    if !numbered || segments.is_empty() {
        return Err(LoadError::Segments(id));
    }
    let (texts, torn) = split(id, segments)?;
    let (header, rest) = texts.split_first().ok_or_else(|| LoadError::Header {
        why: format!("{id}'s log is empty"),
    })?;
    let header = header_of(header)?;
    let mut lines = Vec::with_capacity(rest.len());
    for (place, text) in rest.iter().enumerate() {
        let line = serde_json::from_slice::<Line>(text).map_err(|error| LoadError::Line {
            source: id.to_string(),
            place: place.saturating_add(2),
            why: error.to_string(),
        })?;
        lines.push(line);
    }
    let torn = NonZeroU64::new(
        u64::try_from(torn.len()).map_err(|error| LoadError::Header {
            why: format!("{id}'s torn line is longer than a log can be: {error}"),
        })?,
    );
    check(
        id,
        header,
        lines,
        torn,
        store,
        Cuts::Ends(Cut::Unfinalized),
        span,
    )
}

/// One segment's `text` loaded as a dump's window, which a ring's frames
/// hold, for a test of the rules a window keeps.
#[cfg(test)]
pub(crate) fn load_window(
    id: LogId,
    text: &[u8],
    store: &dyn BlobSource,
) -> Result<Log, LoadError> {
    load_span(id, &[(NonZeroU32::MIN, text)], store, Span::Window(None))
}

/// A recording's folder, loaded: every log, in the order of their ids.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    /// The logs.
    pub logs: Vec<Log>,
}

/// The segments of every log in `folder`, by log, each in order of its
/// number, read from their files.
///
/// # Errors
///
/// An entry is no file of a recording's folder ([`Entry`]), or a file
/// cannot be read.
pub fn segment_files(
    folder: &Path,
) -> Result<BTreeMap<LogId, Vec<(NonZeroU32, PathBuf)>>, LoadError> {
    let io = |path: &Path, error| LoadError::Io {
        path: path.to_owned(),
        error,
    };
    let mut logs: BTreeMap<LogId, Vec<(NonZeroU32, PathBuf)>> = BTreeMap::new();
    for entry in fs::read_dir(folder).map_err(|error| io(folder, error))? {
        let entry = entry.map_err(|error| io(folder, error))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| LoadError::Stray(path.clone()))?;
        let segment = match Entry::parse(name) {
            Some(Entry::Segment(segment)) => segment,
            Some(Entry::Extra(_) | Entry::Named(_) | Entry::Store) => continue,
            None => return Err(LoadError::Stray(path)),
        };
        logs.entry(segment.log)
            .or_default()
            .push((segment.segment, path));
    }
    for segments in logs.values_mut() {
        segments.sort();
    }
    Ok(logs)
}

/// Loads every log in a recording's `folder`, their blobs read from its
/// `blobs` folder.
///
/// # Errors
///
/// An entry is no part of a recording, the store holds a name that is no
/// blob's, a file cannot be read, or a log cannot be loaded ([`load_log`]).
pub fn load_folder(folder: &Path) -> Result<Folder, LoadError> {
    let store = folder.join(BLOBS);
    store_names(&store)?;
    let mut logs = Vec::new();
    for (id, files) in segment_files(folder)? {
        logs.push(load_files(id, &files, &store)?);
    }
    Ok(Folder { logs })
}

/// Refuses a name in the `blobs` folder `store` that is no blob's: a part
/// file, which finalizing deletes, or any other. A folder with no store is
/// one whose processes stored nothing.
///
/// # Errors
///
/// The stray name, or the folder cannot be listed.
pub fn store_names(store: &Path) -> Result<(), LoadError> {
    let entries = match fs::read_dir(store) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(LoadError::Io {
                path: store.to_owned(),
                error,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|error| LoadError::Io {
            path: store.to_owned(),
            error,
        })?;
        let named = entry.file_name().to_str().and_then(Hash::parse);
        if named.is_none() {
            return Err(LoadError::Stray(entry.path()));
        }
    }
    Ok(())
}

/// Whether no segment of `files` holds a byte of content: a log whose
/// recorder never wrote its header.
///
/// # Errors
///
/// A file cannot be read.
pub fn holds_nothing(files: &[(NonZeroU32, PathBuf)]) -> Result<bool, LoadError> {
    for (_, path) in files {
        let bytes = fs::read(path).map_err(|error| LoadError::Io {
            path: path.clone(),
            error,
        })?;
        if !all_zero(&bytes) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Loads `id`'s log from its segments' `files`, as [`segment_files`]
/// lists them, its blobs read from `store`.
///
/// # Errors
///
/// A file cannot be read, or the log cannot be loaded ([`load_log`]).
pub fn load_files(
    id: LogId,
    files: &[(NonZeroU32, PathBuf)],
    store: &dyn BlobSource,
) -> Result<Log, LoadError> {
    let mut bytes = Vec::with_capacity(files.len());
    for (segment, path) in files {
        let read = fs::read(path).map_err(|error| LoadError::Io {
            path: path.clone(),
            error,
        })?;
        bytes.push((*segment, read));
    }
    let segments: Vec<(NonZeroU32, &[u8])> = bytes
        .iter()
        .map(|(segment, read)| (*segment, read.as_slice()))
        .collect();
    load_log(id, &segments, store)
}

/// Loads `id`'s log from a sealed recording: its `lines` in order, each
/// numbered by the loader as a log's are, under the recording's `header`,
/// their blobs read from `store`, which must hold every blob a line names
/// whole, since a sealed log is finalized.
///
/// # Errors
///
/// A line is not a recording's line or breaks one of the format's rules,
/// or a line names a blob the store does not hold whole.
pub fn load_sealed_log(
    id: LogId,
    header: Header,
    lines: Vec<Line>,
    store: &dyn BlobSource,
) -> Result<Log, LoadError> {
    check(
        id,
        header,
        lines,
        None,
        store,
        Cuts::Ends(Cut::Refused),
        Span::Whole,
    )
}

/// Reads a sealed recording's header line, refusing one of another
/// format's version.
///
/// # Errors
///
/// It is no header, or its version is not this format's.
pub fn sealed_header(text: &[u8]) -> Result<Header, LoadError> {
    header_of(text)
}
