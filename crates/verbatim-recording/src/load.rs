//! The loader (`docs/design/recording.md`, sections 6.1, 6.2 and 8.2): a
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
//! holds; a reference to an object no answer or callback gave; any line
//! after the `stopped` line but finalizing's; and any line after
//! finalizing's `end`. Every line, written or lost, took a number, so after
//! a `gap` it accepts what refers to a line lost in it: a `take` of a lost
//! stamp, an `answer` to a lost call, a reference to an object a lost line
//! gave, and the lines of a thread whose `thread` line was lost. A `gap` or
//! `stopped` line may be written by a thread before its `thread` line,
//! since it is written by whichever thread writes next.
//!
//! It owns the rule for a blob's store file too (section 6.6): a store file
//! is good when it exists and its bytes hash to its name. An unfinalized log
//! is read up to, not including, the first line that names a blob whose file
//! is not good, and ends there, as at a torn line; finalizing cuts it there.
//! In a finalized or sealed log such a line is a malformed recording.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::blob::Hash;
use crate::ids::{LogId, ObjectId, ThreadNo};
use crate::line::{
    Exit, Header, HeaderLine, Json, Kind, Line, Origin, Returned, Sent, Take, Typed, VERSION,
};
use crate::raw::Raw;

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
}

/// The name of a recording's blob store, the folder beside its logs
/// (section 6.6).
pub const BLOBS: &str = "blobs";

/// Where the loader reads a recording's blobs: its `blobs` folder, or a
/// test's map.
pub trait BlobSource {
    /// The bytes of the store file named `hash`; none when there is none.
    ///
    /// # Errors
    ///
    /// The file exists and cannot be read.
    fn bytes(&self, hash: Hash) -> Result<Option<Vec<u8>>, LoadError>;
}

/// A `blobs` folder.
impl BlobSource for PathBuf {
    fn bytes(&self, hash: Hash) -> Result<Option<Vec<u8>>, LoadError> {
        let path = self.join(hash.to_string());
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(LoadError::Io { path, error }),
        }
    }
}

/// A test's store.
impl BlobSource for BTreeMap<Hash, Vec<u8>> {
    fn bytes(&self, hash: Hash) -> Result<Option<Vec<u8>>, LoadError> {
        Ok(self.get(&hash).cloned())
    }
}

/// Whether a log may end at a line that names a blob its store does not
/// hold whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cuts {
    /// It may, unless finalizing ended it: a log read from its segments.
    Unfinalized,
    /// It may not: a sealed recording's.
    Refused,
}

/// A segment file's name parsed: its log and its place among the log's
/// segments, `<log>-<segment>.jsonl`, the log named as [`LogId`] writes it
/// (section 6.1).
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

/// The files of a recording's folder that are not segments, by name: the
/// runner's markers, the recording process's record, the sealed recording
/// and the file it is written under until it is whole, and the video
/// level's files (section 6.1).
const NAMED_ENTRIES: [&str; 11] = [
    "markers.jsonl",
    "recorder.jsonl",
    "recorder.jsonl.part",
    "recording.jsonl",
    "recording.jsonl.part",
    "video.jsonl",
    "video-capture.mp4",
    "video.mp4",
    "video.mp4.part",
    "video-capture.log",
    "video-join.log",
];

/// What an entry of a recording's folder is: the one rule for what a
/// folder may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A segment of a log.
    Segment(SegmentName),
    /// A Core generation's sound file, `speech-core-<pid>-<generation>.wav`.
    Sound(LogId),
    /// The blob store, the folder [`BLOBS`].
    Store,
    /// One of the folder's named files.
    Named,
}

impl Entry {
    /// What the entry named `name` is; none for a name no recording's
    /// folder holds.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        if NAMED_ENTRIES.contains(&name) {
            return Some(Self::Named);
        }
        if name == BLOBS {
            return Some(Self::Store);
        }
        if let Some(log) = name
            .strip_prefix("speech-")
            .and_then(|rest| rest.strip_suffix(".wav"))
        {
            return match log.parse::<LogId>().ok()? {
                core @ LogId::Core { .. } => Some(Self::Sound(core)),
                LogId::Guardian | LogId::Reader { .. } => None,
            };
        }
        SegmentName::parse(name).map(Self::Segment)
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
    rest.iter().all(|&byte| byte == 0).then_some(content)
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
    typed: &dyn TypedLines,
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
    check(id, header, lines, torn, store, Cuts::Unfinalized, typed)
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
            Some(Entry::Sound(_) | Entry::Named | Entry::Store) => continue,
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
pub fn load_folder(folder: &Path, typed: &dyn TypedLines) -> Result<Folder, LoadError> {
    let store = folder.join(BLOBS);
    store_names(&store)?;
    let mut logs = Vec::new();
    for (id, files) in segment_files(folder)? {
        logs.push(load_files(id, &files, &store, typed)?);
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
        if bytes.iter().any(|&byte| byte != 0) {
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
    typed: &dyn TypedLines,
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
    load_log(id, &segments, store, typed)
}

/// Loads a sealed recording: its header, then every process's lines in
/// the sealed order, which keeps each process's own order, their blobs
/// read from `store`, the `blobs` folder beside it.
///
/// # Errors
///
/// It does not begin with a header, a line is not a recording's line or
/// breaks one of the format's rules, a line names a blob the store does
/// not hold whole, or a blob cannot be read.
pub fn load_sealed(
    bytes: &[u8],
    store: &dyn BlobSource,
    typed: &dyn TypedLines,
) -> Result<Folder, LoadError> {
    let mut texts = bytes
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty());
    let header = header_of(texts.next().ok_or_else(|| LoadError::Header {
        why: "the recording is empty".to_owned(),
    })?)?;
    let mut by_log: BTreeMap<LogId, Vec<Line>> = BTreeMap::new();
    for (place, text) in texts.enumerate() {
        let line = serde_json::from_slice::<Line>(text).map_err(|error| LoadError::Line {
            source: "sealed".to_owned(),
            place: place.saturating_add(2),
            why: error.to_string(),
        })?;
        by_log.entry(line.p).or_default().push(line);
    }
    let logs = by_log
        .into_iter()
        .map(|(id, lines)| check(id, header.clone(), lines, None, store, Cuts::Refused, typed))
        .collect::<Result<_, _>>()?;
    Ok(Folder { logs })
}

/// What the loader asks of the typed lines, whose types are the
/// protocol's (`verbatim_protocol::api::Lines`): a `typed` line's call
/// parsed, and the objects a `delivered` line's callback gives. Handed to
/// every load, so that this crate names no call type and a change to one
/// does not rebuild it.
pub trait TypedLines: Sync {
    /// The call a `typed` line holds.
    ///
    /// # Errors
    ///
    /// The text is no call.
    fn call(&self, call: &Json) -> Result<Box<dyn TypedCall>, serde_json::Error>;

    /// The objects the callback a `delivered` line holds gives.
    ///
    /// # Errors
    ///
    /// The text is no callback.
    fn callback_objects(&self, callback: &Json) -> Result<Vec<ObjectId>, serde_json::Error>;
}

/// The typed lines of a log whose process makes no typed call, such as a
/// tool's, a test's of this crate, or one of speech or sound: every
/// `typed` and `delivered` line is refused.
#[derive(Clone, Copy, Debug)]
pub struct Untyped;

impl TypedLines for Untyped {
    fn call(&self, _: &Json) -> Result<Box<dyn TypedCall>, serde_json::Error> {
        Err(serde::de::Error::custom("this log holds no typed calls"))
    }

    fn callback_objects(&self, _: &Json) -> Result<Vec<ObjectId>, serde_json::Error> {
        Err(serde::de::Error::custom(
            "this log holds no typed callbacks",
        ))
    }
}

/// A `typed` line's call, parsed, for the loader's checks.
pub trait TypedCall: fmt::Debug {
    /// The objects its arguments name.
    fn objects(&self) -> Vec<ObjectId>;

    /// The objects `answer`, read as its answer type, gives.
    ///
    /// # Errors
    ///
    /// Its answer type does not read `answer`.
    fn answered(&self, answer: &Json) -> Result<Vec<ObjectId>, serde_json::Error>;

    /// The blobs `answer`, read as its answer type, names.
    ///
    /// # Errors
    ///
    /// Its answer type does not read `answer`.
    fn answered_blobs(&self, answer: &Json) -> Result<Vec<Hash>, serde_json::Error>;
}

/// What one thread has said so far, for the checks.
#[derive(Default)]
struct ThreadSeen {
    /// Its calls not yet answered, by line number.
    open: BTreeSet<NonZeroU64>,
}

/// The threads a log has numbered so far, for the checks.
#[derive(Default)]
struct Threads {
    /// Each thread seen, by its `thread` line or, after a gap, by a line
    /// of a thread whose `thread` line was lost.
    seen: BTreeMap<ThreadNo, ThreadSeen>,
    /// The greatest number seen.
    highest: Option<ThreadNo>,
}

impl Threads {
    /// Whether `thread` may write a `gap` or `stopped` line: one numbered;
    /// the one numbered next, whose `thread` line follows or was kept from
    /// being written; or, after an earlier gap, any, since `thread` lines
    /// were lost in it.
    fn may_end_or_gap(&self, thread: ThreadNo, gapped: bool) -> bool {
        let next = match self.highest {
            None => Some(NonZeroU32::MIN),
            Some(top) => top.0.checked_add(1),
        };
        gapped || self.seen.contains_key(&thread) || next == Some(thread.0)
    }

    /// Takes `thread`'s `thread` line: the next number, or after a gap any
    /// greater one, since the lines numbering those between were lost.
    fn number(&mut self, thread: ThreadNo, gapped: bool) -> Result<(), String> {
        if self.seen.contains_key(&thread) {
            return Err(format!("thread {} is numbered twice", thread.0));
        }
        let expected = match self.highest {
            None => Some(NonZeroU32::MIN),
            Some(top) => top.0.checked_add(1),
        };
        let fits = match expected {
            Some(expected) if gapped => thread.0 >= expected,
            Some(expected) => thread.0 == expected,
            None => false,
        };
        if !fits {
            return Err(match expected {
                Some(expected) => format!(
                    "thread {} is numbered where thread {expected} is next",
                    thread.0
                ),
                None => format!("thread {} is numbered past the last number", thread.0),
            });
        }
        self.seen.insert(thread, ThreadSeen::default());
        self.highest = Some(thread);
        Ok(())
    }

    /// The record of `thread`, which wrote a line; after a gap, a thread
    /// with no `thread` line is one whose `thread` line was lost.
    fn writer(&mut self, thread: ThreadNo, gapped: bool) -> Result<&mut ThreadSeen, String> {
        if !self.seen.contains_key(&thread) {
            if !gapped {
                return Err(format!("thread {} writes before its thread line", thread.0));
            }
            self.highest = self.highest.max(Some(thread));
        }
        Ok(self.seen.entry(thread).or_default())
    }
}

/// Numbers `lines` as `id`'s process numbered them, and holds them to the
/// format's rules.
fn check(
    id: LogId,
    header: Header,
    lines: Vec<Line>,
    torn: Option<NonZeroU64>,
    store: &dyn BlobSource,
    cuts: Cuts,
    typed_lines: &dyn TypedLines,
) -> Result<Log, LoadError> {
    let mut numbered = Vec::with_capacity(lines.len());
    let mut threads = Threads::default();
    let mut handed: BTreeSet<NonZeroU64> = BTreeSet::new();
    let mut lost: Vec<(NonZeroU64, NonZeroU64)> = Vec::new();
    let mut given: BTreeSet<ObjectId> = BTreeSet::new();
    let mut early = BTreeMap::new();
    let mut typed: BTreeMap<NonZeroU64, Box<dyn TypedCall>> = BTreeMap::new();
    let mut ended: Option<Exit> = None;
    let mut stopped = false;
    let mut next = NonZeroU64::MIN;
    let mut blobs = Blobs {
        store,
        good: BTreeMap::new(),
    };
    let mut unstored = None;
    let mut lines = lines.into_iter().zip(2_usize..);
    while let Some((line, place)) = lines.next() {
        let past = |at: NonZeroU64| LoadError::Rule {
            log: id,
            n: at,
            why: "the line is numbered past the last number".to_owned(),
        };
        if let Kind::Gap(gap) = &line.kind {
            let first = next;
            next = next
                .checked_add(gap.lost.get())
                .ok_or_else(|| past(first))?;
            lost.push((first, next));
        }
        let n = next;
        next = next.checked_add(1).ok_or_else(|| past(n))?;
        let rule = |why: String| LoadError::Rule { log: id, n, why };
        let lost_there = |at: NonZeroU64| lost.iter().any(|&(from, to)| from <= at && at < to);
        if line.p != id {
            return Err(rule(format!("a line of {} in {id}'s log", line.p)));
        }
        if ended.is_some() {
            return Err(rule("a line after the log's end".to_owned()));
        }
        if let Some(hash) = blobs.first_bad(&line.kind, &typed, &rule)? {
            unstored = Some(cut_at(hash, cuts, (n, place), &mut lines).map_err(rule)?);
            break;
        }
        let thread = match line.th {
            Origin::Thread(thread) => thread,
            Origin::Finalizer => {
                if let Some(exit) = finalizer_line(&line.kind).map_err(rule)? {
                    ended = Some(exit);
                }
                numbered.push(Numbered { n, line });
                continue;
            }
        };
        if stopped {
            return Err(rule("a line after recording stopped".to_owned()));
        }
        if is_process_line(&line.kind, n, thread).map_err(rule)? {
            numbered.push(Numbered { n, line });
            continue;
        }
        // Lines lost before this one, its own gap's included.
        let gapped = !lost.is_empty();
        match &line.kind {
            Kind::Thread(_) => {
                threads.number(thread, gapped).map_err(rule)?;
            }
            Kind::Gap(_) | Kind::Stopped(_) => {
                // Lines lost before this gap, not counting its own.
                let earlier = lost.len() > usize::from(matches!(line.kind, Kind::Gap(_)));
                if !threads.may_end_or_gap(thread, earlier) {
                    return Err(rule(format!(
                        "thread {} writes a {} line, though it is neither numbered nor next",
                        thread.0,
                        line.kind.name()
                    )));
                }
                stopped = matches!(line.kind, Kind::Stopped(_));
            }
            Kind::Call(call) => {
                let seen = threads.writer(thread, gapped).map_err(rule)?;
                refuse_unknown(&call.args, &given, gapped).map_err(rule)?;
                seen.open.insert(n);
            }
            Kind::Answer(answer) => {
                let seen = threads.writer(thread, gapped).map_err(rule)?;
                if !seen.open.remove(&answer.call) && !lost_there(answer.call) {
                    return Err(rule(format!(
                        "an answer to line {}, which is no call of this thread awaiting one",
                        answer.call
                    )));
                }
                give_objects(&answer.result, &mut given);
            }
            Kind::Typed(Typed(call)) => {
                let call = typed_lines
                    .call(call)
                    .map_err(|error| rule(format!("a typed line that is no call: {error}")))?;
                refuse_unknown_ids(&call.objects(), &given, gapped).map_err(rule)?;
                threads.writer(thread, gapped).map_err(rule)?.open.insert(n);
                typed.insert(n, call);
            }
            Kind::Returned(returned) => {
                let open = &mut threads.writer(thread, gapped).map_err(rule)?.open;
                let answered = typed_answer(returned, &mut typed, open, lost_there(returned.call));
                given.extend(answered.map_err(rule)?);
            }
            Kind::Copy(_) | Kind::Delivered(_) | Kind::Release(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
                object_line(&line.kind, n, &mut given, &mut early, gapped, typed_lines)
                    .map_err(rule)?;
            }

            Kind::Send(Sent::Hand(_)) | Kind::Receive(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
                handed.insert(n);
            }
            Kind::Take(Take::Line(stamp)) => {
                threads.writer(thread, gapped).map_err(rule)?;
                if !handed.contains(stamp) && !lost_there(*stamp) {
                    return Err(rule(format!(
                        "a take of line {stamp}, which is no send or receive line"
                    )));
                }
            }
            Kind::Send(Sent::Pipe(_))
            | Kind::Take(Take::Key { .. } | Take::Pass { .. } | Take::Off { .. })
            | Kind::Clock(_)
            | Kind::Due(_)
            | Kind::Refused(_)
            | Kind::Panic(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
            }
            Kind::Generation(_) => {
                if id != LogId::Guardian {
                    return Err(rule(
                        "a generation line, which only the guardian writes".to_owned(),
                    ));
                }
                threads.writer(thread, gapped).map_err(rule)?;
            }
            // The guardian writes the exits it learns; Core's shell reads
            // its readers' through its recorded process calls instead.
            Kind::Exit(_) => {
                if id != LogId::Guardian {
                    return Err(rule(
                        "an exit line, which only the guardian writes".to_owned(),
                    ));
                }
                threads.writer(thread, gapped).map_err(rule)?;
            }
            Kind::Process(_) | Kind::Cut(_) | Kind::End(_) => {
                return Err(rule(format!(
                    "a thread wrote a {} line, which only the finalizing writes",
                    line.kind.name()
                )));
            }
        }
        numbered.push(Numbered { n, line });
    }
    refuse_early(id, early, &given)?;
    let ending = match (ended, unstored) {
        (Some(exit), _) => Ending::Finalized { exit },
        (None, Some(unstored)) => unstored,
        (None, None) => Ending::Unfinalized { torn },
    };
    Ok(Log {
        id,
        header,
        lines: numbered,
        ending,
        blobs: blobs.good,
    })
}

/// A log's blobs as the check reads them: each named blob read from its
/// store once, by the loader's rule.
struct Blobs<'a> {
    /// Where they are read.
    store: &'a dyn BlobSource,
    /// Those found good.
    good: BTreeMap<Hash, Arc<[u8]>>,
}

/// Where a log whose line `n`, at `place`, names the blob `hash` that its
/// store does not hold whole ends: there, while it is unfinalized and
/// `rest`, its lines after it, holds no finalizing line; otherwise why it
/// is refused.
fn cut_at(
    hash: Hash,
    cuts: Cuts,
    (n, place): (NonZeroU64, usize),
    rest: &mut impl Iterator<Item = (Line, usize)>,
) -> Result<Ending, String> {
    let finalized = match cuts {
        Cuts::Refused => true,
        Cuts::Unfinalized => rest.any(|(later, _)| matches!(later.th, Origin::Finalizer)),
    };
    if finalized {
        Err(format!(
            "the line names the blob {hash}, which its store does not hold whole"
        ))
    } else {
        Ok(Ending::Unstored { n, place, hash })
    }
}

impl Blobs<'_> {
    /// The first blob `kind` names whose store file is not good, reading
    /// each it names that was not read before; a `returned` line's are
    /// read as its call's answer type, which `typed` holds while the call
    /// awaits it.
    fn first_bad(
        &mut self,
        kind: &Kind,
        typed: &BTreeMap<NonZeroU64, Box<dyn TypedCall>>,
        rule: &dyn Fn(String) -> LoadError,
    ) -> Result<Option<Hash>, LoadError> {
        let named = match kind {
            Kind::Process(process) => process.start.blobs(),
            Kind::Returned(returned) => match typed.get(&returned.call) {
                Some(call) => match call.answered_blobs(&returned.answer) {
                    Ok(named) => named,
                    Err(error) => return Err(rule(unread_answer(returned.call, &error))),
                },
                // A call lost in a gap: its answer's type is unknown, and
                // no replayed call is matched to it.
                None => return Ok(None),
            },
            Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Release(_)
            | Kind::Send(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Due(_)
            | Kind::Refused(_)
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
            | Kind::Typed(_)
            | Kind::Copy(_)
            | Kind::Delivered(_) => return Ok(None),
        };
        for hash in named {
            if self.good.contains_key(&hash) {
                continue;
            }
            match self.store.bytes(hash)? {
                Some(bytes) if crate::recorder::hash_of(&bytes) == hash => {
                    self.good.insert(hash, Arc::from(bytes));
                }
                Some(_) | None => return Ok(Some(hash)),
            }
        }
        Ok(None)
    }
}

/// A line the finalizing wrote: `cut`, or `end` with its exit; any other
/// kind is refused, since only a process writes it.
fn finalizer_line(kind: &Kind) -> Result<Option<Exit>, String> {
    match kind {
        Kind::Cut(_) => Ok(None),
        Kind::End(end) => Ok(Some(end.exit)),
        Kind::Process(_)
        | Kind::Thread(_)
        | Kind::Call(_)
        | Kind::Answer(_)
        | Kind::Release(_)
        | Kind::Send(_)
        | Kind::Take(_)
        | Kind::Receive(_)
        | Kind::Clock(_)
        | Kind::Due(_)
        | Kind::Refused(_)
        | Kind::Panic(_)
        | Kind::Gap(_)
        | Kind::Stopped(_)
        | Kind::Key(_)
        | Kind::Speech(_)
        | Kind::Synth(_)
        | Kind::Device(_)
        | Kind::Pass(_)
        | Kind::Generation(_)
        | Kind::Exit(_)
        | Kind::Typed(_)
        | Kind::Returned(_)
        | Kind::Copy(_)
        | Kind::Delivered(_) => Err(format!(
            "the finalizing wrote a {} line, which only a process writes",
            kind.name()
        )),
    }
}

/// Whether line `n` of `thread`, of `kind`, is the process's line: refused
/// when the process's line is not the log's first, written by its first
/// thread, or the first line is another.
fn is_process_line(kind: &Kind, n: NonZeroU64, thread: ThreadNo) -> Result<bool, String> {
    match (kind, n == NonZeroU64::MIN) {
        (Kind::Process(_), true) if thread.0 != NonZeroU32::MIN => {
            Err("the process's line is not its first thread's".to_owned())
        }
        (Kind::Process(_), true) => Ok(true),
        (Kind::Process(_), false) => Err("a second process line".to_owned()),
        (_, true) => Err("the log does not begin with its process line".to_owned()),
        (_, false) => Ok(false),
    }
}

/// The objects a typed call's answer `returned` gives, its call taken
/// from `typed`, the typed calls awaiting an answer, so that the answer is
/// read as its call's answer type: refused when it answers no call of its
/// thread awaiting one, unless that call's line was `lost`, or when it is
/// not of its call's answer type.
fn typed_answer(
    returned: &Returned,
    typed: &mut BTreeMap<NonZeroU64, Box<dyn TypedCall>>,
    open: &mut BTreeSet<NonZeroU64>,
    lost: bool,
) -> Result<Vec<ObjectId>, String> {
    let call = typed.remove(&returned.call);
    if !open.remove(&returned.call) && !lost {
        return Err(format!(
            "an answer to line {}, which is no call of this thread awaiting one",
            returned.call
        ));
    }
    let Some(call) = call else {
        return Ok(Vec::new());
    };
    call.answered(&returned.answer)
        .map_err(|error| unread_answer(returned.call, &error))
}

/// Why an answer to the call at line `call` is refused: its call's answer
/// type does not read it, as `error` says.
fn unread_answer(call: NonZeroU64, error: &serde_json::Error) -> String {
    format!("an answer to line {call} that its call's answer type does not read: {error}")
}

/// Refuses an object in `args` that no earlier answer or callback gave,
/// unless lines were lost before.
fn refuse_unknown(args: &[Raw], given: &BTreeSet<ObjectId>, gapped: bool) -> Result<(), String> {
    let mut used = Vec::new();
    for arg in args {
        let mut each = BTreeSet::new();
        give_objects(arg, &mut each);
        used.extend(each);
    }
    refuse_unknown_ids(&used, given, gapped)
}

/// A `release` line, refused when it releases an id no line gave; a `copy`
/// line, refused when it copies an id no line gave, and giving its own; or
/// a `delivered` line at `n`, giving the objects its callback
/// mints, such as a UI Automation sender, whose registration's id, when no
/// line gave it yet, is kept in `early` for the log's end to check.
fn object_line(
    kind: &Kind,
    n: NonZeroU64,
    given: &mut BTreeSet<ObjectId>,
    early: &mut BTreeMap<ObjectId, NonZeroU64>,
    gapped: bool,
    typed_lines: &dyn TypedLines,
) -> Result<(), String> {
    if let Kind::Copy(copied) = kind {
        refuse_unknown_ids(&[copied.of], given, gapped)?;
        given.insert(copied.object);
        Ok(())
    } else if let Kind::Delivered(delivered) = kind {
        if !gapped && !given.contains(&delivered.to) {
            early.entry(delivered.to).or_insert(n);
        }
        let objects = typed_lines
            .callback_objects(&delivered.callback)
            .map_err(|error| format!("a delivered line that is no callback: {error}"))?;
        given.extend(objects);
        Ok(())
    } else if let Kind::Release(release) = kind {
        if gapped || given.contains(&release.object) {
            Ok(())
        } else {
            let object = release.object;
            Err(format!(
                "a release of {object}, which no answer or callback gave"
            ))
        }
    } else {
        // The loader passes only those three kinds.
        Err(format!("a {} line is no object's line", kind.name()))
    }
}

/// Refuses a delivery of `early`, each written before an answer gave its
/// registration's id, whose id no line of the log gave: a handler's id is
/// minted before its call, so Windows may invoke it before the call
/// returns.
fn refuse_early(
    log: LogId,
    early: BTreeMap<ObjectId, NonZeroU64>,
    given: &BTreeSet<ObjectId>,
) -> Result<(), LoadError> {
    match early.into_iter().find(|(to, _)| !given.contains(to)) {
        Some((to, n)) => Err(LoadError::Rule {
            log,
            n,
            why: format!("a delivery to {to}, which no answer or callback gave"),
        }),
        None => Ok(()),
    }
}

/// Refuses an object of `used` that no earlier answer, callback or copy
/// gave, unless lines were lost before.
fn refuse_unknown_ids(
    used: &[ObjectId],
    given: &BTreeSet<ObjectId>,
    gapped: bool,
) -> Result<(), String> {
    if gapped {
        return Ok(());
    }
    used.iter()
        .find(|object| !given.contains(object))
        .map_or(Ok(()), |object| {
            Err(format!(
                "a call on {object}, which no answer or callback gave"
            ))
        })
}

/// Adds every object `raw` names to `given`.
fn give_objects(raw: &Raw, given: &mut BTreeSet<ObjectId>) {
    match raw {
        Raw::Object(object) => {
            given.insert(*object);
        }
        Raw::Variant(answer) => give_objects(&answer.v, given),
        Raw::Operand(operand) => give_objects(&operand.v, given),
        Raw::List(items) => {
            for item in items {
                give_objects(item, given);
            }
        }
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Hresult(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized => {}
    }
}
