//! The loader (the design's sections 6.1, 6.2 and 8.2): a recording's
//! folder, or a sealed recording, read into logs that hold only what a
//! recording may, each line numbered as its process numbered it.
//!
//! The loader owns the rule for a log that ended mid-line, which the
//! guardian's finalizing applies too: a log is a sequence of segment
//! files, each created at full size and filled from its start, so a
//! segment's content ends at its first zero byte, and no line spans two
//! segments. A process that crashed or was ended during a copy leaves at
//! most one torn line, the last of its last segment, since one lock orders
//! every copy; the loader accepts it there, as the log's cut, and refuses
//! a torn line anywhere else.
//!
//! What it refuses, once, so the replay sees only loaded types: a line
//! of another process; a thread's line before its `thread` line; a thread
//! numbered out of order; an `answer` to no call of its thread, or a
//! second answer to one; a `take` of a stamp no `send` or `receive` line
//! holds, unless a `gap` lost it; a reference to an object no answer or
//! callback gave, unless a `gap` came before it; and any line after the
//! finalizing's `end`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};

use crate::ids::{LogId, ObjectId, ThreadNo};
use crate::line::{Header, HeaderLine, Kind, Line, Origin, Sent, Take, VERSION};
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
        /// The exit code, raw.
        exit: u32,
    },
    /// Not finalized: the guardian died, or the process still runs.
    Unfinalized {
        /// The bytes of a torn last line, cut off by this load.
        torn: Option<NonZeroU64>,
    },
}

/// A segment file's name parsed: its log and its place among the log's
/// segments, `<role>-<pid>-<generation>-<segment>.jsonl` (section 6.1).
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
        Some(Self {
            log: log.parse().ok()?,
            segment: segment.parse().ok()?,
        })
    }
}

/// The files of a recording's folder that are not segments: the runner's
/// markers, the guardian's record of its generations, a sealed recording,
/// and the extensions' modules.
pub const OTHER_ENTRIES: [&str; 4] = [
    "markers.jsonl",
    "guardian.jsonl",
    "recording.jsonl",
    "modules",
];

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
    /// A log or a sealed recording does not begin with a header of this
    /// format's version.
    Header {
        /// What was found.
        why: String,
    },
    /// A log's headers differ.
    Headers(LogId),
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
            Self::Header { why } => write!(f, "no header of format version {VERSION}: {why}"),
            Self::Headers(log) => write!(f, "{log}'s header differs from the recording's"),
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
/// whole lines and the bytes of a torn last line.
pub(crate) fn split<'a>(
    log: LogId,
    segments: &[(NonZeroU32, &'a [u8])],
) -> Result<(Vec<&'a [u8]>, &'a [u8]), LoadError> {
    let mut lines = Vec::new();
    let mut torn: &[u8] = &[];
    let last = segments.len().saturating_sub(1);
    for (index, &(segment, bytes)) in segments.iter().enumerate() {
        let body = content(bytes).ok_or(LoadError::Torn { log, segment })?;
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

/// Loads one log from its segments' bytes, in order of their numbers.
///
/// # Errors
///
/// A segment is malformed, or a line is not a recording's line or breaks
/// one of the format's rules.
pub fn load_log(id: LogId, segments: &[(NonZeroU32, &[u8])]) -> Result<Log, LoadError> {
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
    let torn = u64::try_from(torn.len()).ok().and_then(NonZeroU64::new);
    check(id, header, lines, torn)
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
/// An entry is neither a segment nor one of [`OTHER_ENTRIES`], or a file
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
        if OTHER_ENTRIES.contains(&name) {
            continue;
        }
        let segment = SegmentName::parse(name).ok_or_else(|| LoadError::Stray(path.clone()))?;
        logs.entry(segment.log)
            .or_default()
            .push((segment.segment, path));
    }
    for segments in logs.values_mut() {
        segments.sort();
    }
    Ok(logs)
}

/// Loads every log in a recording's `folder`.
///
/// # Errors
///
/// An entry is no part of a recording, a file cannot be read, or a log
/// cannot be loaded ([`load_log`]).
pub fn load_folder(folder: &Path) -> Result<Folder, LoadError> {
    let mut logs = Vec::new();
    for (id, files) in segment_files(folder)? {
        let mut bytes = Vec::with_capacity(files.len());
        for (segment, path) in files {
            let read = fs::read(&path).map_err(|error| LoadError::Io { path, error })?;
            bytes.push((segment, read));
        }
        let segments: Vec<(NonZeroU32, &[u8])> = bytes
            .iter()
            .map(|(segment, read)| (*segment, read.as_slice()))
            .collect();
        logs.push(load_log(id, &segments)?);
    }
    Ok(Folder { logs })
}

/// Loads a sealed recording: its header, then every process's lines in
/// the sealed order, which keeps each process's own order.
///
/// # Errors
///
/// It does not begin with a header, or a line is not a recording's line
/// or breaks one of the format's rules.
pub fn load_sealed(bytes: &[u8]) -> Result<Folder, LoadError> {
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
        .map(|(id, lines)| check(id, header.clone(), lines, None))
        .collect::<Result<_, _>>()?;
    Ok(Folder { logs })
}

/// What one thread has said so far, for the checks.
#[derive(Default)]
struct ThreadSeen {
    /// Its calls not yet answered, by line number.
    open: BTreeSet<NonZeroU64>,
}

/// Numbers `lines` as `id`'s process numbered them, and holds them to the
/// format's rules.
fn check(
    id: LogId,
    header: Header,
    lines: Vec<Line>,
    torn: Option<NonZeroU64>,
) -> Result<Log, LoadError> {
    let mut numbered = Vec::with_capacity(lines.len());
    let mut threads: BTreeMap<ThreadNo, ThreadSeen> = BTreeMap::new();
    let mut handed: BTreeSet<NonZeroU64> = BTreeSet::new();
    let mut lost: Vec<(NonZeroU64, NonZeroU64)> = Vec::new();
    let mut given: BTreeSet<ObjectId> = BTreeSet::new();
    let mut ended: Option<u32> = None;
    let mut next = NonZeroU64::MIN;
    for line in lines {
        if let Kind::Gap(gap) = &line.kind {
            let first = next;
            next = next.saturating_add(gap.lost.get());
            lost.push((first, next));
        }
        let n = next;
        next = next.saturating_add(1);
        let rule = |why: String| LoadError::Rule { log: id, n, why };
        if line.p != id {
            return Err(rule(format!("a line of {} in {id}'s log", line.p)));
        }
        if ended.is_some() {
            return Err(rule("a line after the log's end".to_owned()));
        }
        let thread = match line.th {
            Origin::Thread(thread) => thread,
            Origin::Finalizer => {
                match &line.kind {
                    Kind::Cut(_) => {}
                    Kind::End(end) => ended = Some(end.exit),
                    Kind::Process(_)
                    | Kind::Thread(_)
                    | Kind::Call(_)
                    | Kind::Answer(_)
                    | Kind::Release(_)
                    | Kind::Callback(_)
                    | Kind::Send(_)
                    | Kind::Take(_)
                    | Kind::Receive(_)
                    | Kind::Clock(_)
                    | Kind::Panic(_)
                    | Kind::Gap(_)
                    | Kind::Stopped(_) => {
                        return Err(rule(format!(
                            "the finalizing wrote a {} line, which only a process writes",
                            line.kind.name()
                        )));
                    }
                }
                numbered.push(Numbered { n, line });
                continue;
            }
        };
        let first = n == NonZeroU64::MIN;
        match (&line.kind, first) {
            (Kind::Process(_), true) => {
                if thread.0 != NonZeroU32::MIN {
                    return Err(rule(
                        "the process's line is not its first thread's".to_owned(),
                    ));
                }
                numbered.push(Numbered { n, line });
                continue;
            }
            (Kind::Process(_), false) => return Err(rule("a second process line".to_owned())),
            (_, true) => {
                return Err(rule(
                    "the log does not begin with its process line".to_owned(),
                ));
            }
            (_, false) => {}
        }
        if let Kind::Thread(_) = &line.kind {
            let expected = ThreadNo(
                NonZeroU32::MIN.saturating_add(u32::try_from(threads.len()).unwrap_or(u32::MAX)),
            );
            if thread != expected {
                return Err(rule(format!(
                    "thread {} is numbered where thread {} is next",
                    thread.0, expected.0
                )));
            }
            threads.insert(thread, ThreadSeen::default());
            numbered.push(Numbered { n, line });
            continue;
        }
        let gapped = !lost.is_empty();
        let seen = threads
            .get_mut(&thread)
            .ok_or_else(|| rule(format!("thread {} writes before its thread line", thread.0)))?;
        match &line.kind {
            Kind::Call(call) => {
                refuse_unknown(&call.args, &given, gapped).map_err(rule)?;
                seen.open.insert(n);
            }
            Kind::Answer(answer) => {
                if !seen.open.remove(&answer.call) {
                    return Err(rule(format!(
                        "an answer to line {}, which is no call of this thread awaiting one",
                        answer.call
                    )));
                }
                give_objects(&answer.result, &mut given);
            }
            Kind::Release(release) => {
                if !gapped && !given.contains(&release.object) {
                    return Err(rule(format!(
                        "a release of {}, which no answer or callback gave",
                        release.object
                    )));
                }
            }
            Kind::Callback(callback) => {
                for arg in &callback.args {
                    give_objects(arg, &mut given);
                }
            }
            Kind::Send(Sent::Hand(_)) | Kind::Receive(_) => {
                handed.insert(n);
            }
            Kind::Take(Take::Line(stamp)) => {
                let lost_there = lost.iter().any(|&(from, to)| from <= *stamp && *stamp < to);
                if !handed.contains(stamp) && !lost_there {
                    return Err(rule(format!(
                        "a take of line {stamp}, which is no send or receive line"
                    )));
                }
            }
            Kind::Send(Sent::Pipe(_))
            | Kind::Take(Take::Key { .. } | Take::Pass { .. } | Take::Off { .. })
            | Kind::Clock(_)
            | Kind::Panic(_)
            | Kind::Gap(_)
            | Kind::Stopped(_) => {}
            Kind::Process(_) | Kind::Thread(_) | Kind::Cut(_) | Kind::End(_) => {
                return Err(rule(format!(
                    "a thread wrote a {} line, which only the finalizing writes",
                    line.kind.name()
                )));
            }
        }
        numbered.push(Numbered { n, line });
    }
    let ending = match ended {
        Some(exit) => Ending::Finalized { exit },
        None => Ending::Unfinalized { torn },
    };
    Ok(Log {
        id,
        header,
        lines: numbered,
        ending,
    })
}

/// Refuses an object in `args` that no earlier answer or callback gave,
/// unless lines were lost before.
fn refuse_unknown(args: &[Raw], given: &BTreeSet<ObjectId>, gapped: bool) -> Result<(), String> {
    let mut used = BTreeSet::new();
    for arg in args {
        give_objects(arg, &mut used);
    }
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
        | Raw::Bytes(_)
        | Raw::Hresult(_)
        | Raw::Null => {}
    }
}
