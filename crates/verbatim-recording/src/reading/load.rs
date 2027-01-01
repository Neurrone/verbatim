//! The loader: a
//! recording's folder, or a sealed recording, read into logs that hold
//! only what a recording may, each line numbered as its process numbered
//! it.
//!
//! What it refuses, once, so the replay sees only loaded types: a line
//! of another process; a thread's line before its `thread` line; a thread
//! numbered out of order or twice; a `returned` to no call of its thread, or
//! a second one to one; a `take` of a stamp no `send` or `receive` line
//! holds; a reference to an object no answer or callback gave; a `copy`
//! numbered as another reference; an object given under a clone's number;
//! a `release` of a reference no line gave;
//! any line
//! after the `stopped` line but finalizing's; and any line after
//! finalizing's `end`. Every line, written or lost, took a number, so after
//! a `gap` it accepts what refers to a line lost in it: a `take` of a lost
//! stamp, a `returned` to a lost call, a reference to an object a lost line
//! gave, and the lines of a thread whose `thread` line was lost. A `gap` or
//! `stopped` line may be written by a thread before its `thread` line,
//! since it is written by whichever thread writes next.
//!
//! It owns the rule for a blob too: one is good when the log's ring or the
//! sealed database holds it and its bytes hash to its name. In a sealed log a
//! line that names one that is not is a malformed recording; in a ring's, no
//! replay starts at or before it.

mod blobs;
mod check;
mod dump;
mod frames;
mod given;
mod parts;
mod queues;
mod spans;
mod start;

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::sync::Arc;

use crate::blob::Hash;
use crate::copying::LOGS;
use crate::extra::Extra;
use crate::ids::LogId;
use crate::line::{Exit, Header, HeaderLine, Kind, Line, StopWhy, VERSION};
use crate::markers::MARKERS;

use check::check;
pub use check::numbers;
pub use dump::{Section, load_dump, load_dump_folder};
#[cfg(any(test, feature = "test-support"))]
pub use frames::load_recorded;
pub use frames::{FramesLog, LogReader, LogsFolder, frames_logs, load_frames, process_of};
pub use start::{Unusable, start_points, startless, usable};

/// One process's log, loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct Log {
    /// The process's log.
    pub id: LogId,
    /// Its header.
    pub header: Header,
    /// What it lacks after its process's first lines; none where it holds
    /// every line from its process's start.
    pub lacks: Option<Lacks>,
    /// Its lines in order, each with its number.
    pub lines: Vec<Numbered>,
    /// How it ended.
    pub ending: Ending,
    /// The blobs its lines name, each read from its store once and found
    /// good, by hash.
    pub blobs: BTreeMap<Hash, Arc<[u8]>>,
}

/// What a log lacks between its process's first lines, which every ring keeps
/// ([`crate::ring`]), and the rest it holds: what a dumped ring had
/// overwritten, or what was written before a recording began in mid-run. They
/// count as lost, as after a `gap`, though no line stands for them: a `gap`
/// line takes a number, and every number here is a line's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lacks {
    /// The number after the last of the first lines.
    pub first: NonZeroU64,
    /// How many lines: 0 where only blobs are lacking.
    pub count: u64,
}

/// A line with its number in its process's log.
#[derive(Clone, Debug, PartialEq)]
pub struct Numbered {
    /// Its number.
    pub n: NonZeroU64,
    /// The line.
    pub line: Line,
}

/// A piece of a log read forward ([`LogReader`]), a blob before the first
/// line that names it.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// A blob, whose bytes hash to its name.
    Blob(Hash, Vec<u8>),
    /// A line, with the number its process gave it.
    Line(Numbered),
}

/// What a log read forward is besides its pieces.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    /// Its header.
    pub header: Header,
    /// What it lacks after its process's first lines, as [`Log::lacks`].
    pub lacks: Option<Lacks>,
    /// Its last line's number.
    pub last: NonZeroU64,
    /// Why its recorder stopped, where its last line says so.
    pub stopped: Option<StopWhy>,
    /// Whether no replay of it can start ([`startless`]).
    pub startless: bool,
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
    Unfinalized,
}

/// What a log does at a line that names a blob its store does not hold
/// whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cuts {
    /// It is refused: a sealed recording's, but for one before the first root
    /// part of a log that lacks lines, whose blob they may have named or come
    /// after: a blob is written just before its line, and no checkpoint comes
    /// between.
    Refused,
    /// The line is kept, and no replay starts at or before it
    /// ([`usable`]): a ring's window, whose blob frames the ring may have
    /// overwritten.
    Kept,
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

/// The sealed recording's name in its folder.
pub const DATABASE: &str = "recording.sqlite";

/// Each named file, with its name.
const NAMED_ENTRIES: [(&str, Named); 6] = [
    (MARKERS, Named::Markers),
    ("recorder.jsonl", Named::Account),
    ("recorder.jsonl.part", Named::Token),
    (DATABASE, Named::Database),
    ("recording.sqlite.part", Named::DatabasePart),
    ("video.jsonl", Named::Video),
];

/// What an entry of a recording's folder is: the one rule for what a
/// folder may hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// The logs' files, the folder [`LOGS`].
    Logs,
    /// A file that stays beside the database, which lists it.
    Extra(Extra),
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
        if name == LOGS {
            return Some(Self::Logs);
        }
        Extra::parse(name).map(Self::Extra)
    }

    /// Whether a sealed recording's database holds what is in it, so that
    /// it is deleted once the folder is sealed.
    #[must_use]
    pub const fn is_sealed(&self) -> bool {
        match self {
            Self::Logs | Self::Named(Named::Markers | Named::Video) => true,
            Self::Extra(_)
            | Self::Named(Named::Account | Named::Token | Named::Database | Named::DatabasePart) => {
                false
            }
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
        /// The line's place among its log's, from 1.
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

/// Loads one log from its lines' `text`, the header's first, its blobs read
/// from `store`: what a test's recorder wrote to a buffer.
///
/// # Errors
///
/// A line is not a recording's line or breaks one of the format's rules.
pub fn load_log(id: LogId, text: &[u8], store: &BTreeMap<Hash, Vec<u8>>) -> Result<Log, LoadError> {
    let mut texts = text.split(|&byte| byte == b'\n').zip(1_usize..);
    let (header, _) = texts.next().ok_or_else(|| LoadError::Header {
        why: format!("{id}'s log is empty"),
    })?;
    let header = header_of(header)?;
    let lines = texts
        .filter(|(text, _)| !text.is_empty())
        .map(|(text, place)| {
            serde_json::from_slice::<Line>(text).map_err(|error| LoadError::Line {
                source: id.to_string(),
                place,
                why: error.to_string(),
            })
        })
        .collect::<Result<_, _>>()?;
    check(id, header, None, lines, (store, Cuts::Kept))
}

/// A recording's logs, in the order of their ids.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    /// The logs.
    pub logs: Vec<Log>,
}

/// Loads `id`'s log from a sealed recording: its `lines` in order, each
/// numbered by the loader as a log's are, under the recording's `header`, after
/// what it `lacks`, their blobs read from `store`, which must hold every blob a line names
/// whole.
///
/// # Errors
///
/// A line is not a recording's line or breaks one of the format's rules,
/// a line names a blob the store does not hold whole, or no line says how the
/// process ended, or that it quit where it ended with code 0.
pub fn load_sealed_log(
    id: LogId,
    header: Header,
    lacks: Option<Lacks>,
    lines: Vec<Line>,
    store: &BTreeMap<Hash, Vec<u8>>,
) -> Result<Log, LoadError> {
    let log = check(id, header, lacks, lines, (store, Cuts::Refused))?;
    let whole = |line: &Numbered| !matches!(line.line.kind, Kind::Gap(_) | Kind::Cut(_));
    let quits = |line: &Numbered| matches!(line.line.kind, Kind::Stopped(_));
    let why = match log.ending {
        Ending::Finalized {
            exit: Exit::Code(0),
        } if log.lines.iter().all(whole) && !log.lines.iter().any(quits) => {
            "its process ended with code 0, and no line says that it quit"
        }
        Ending::Finalized { .. } => return Ok(log),
        Ending::Unfinalized => "no line says how it ended",
    };
    Err(LoadError::Rule {
        log: id,
        n: log.lines.last().map_or(NonZeroU64::MIN, |last| last.n),
        why: why.to_owned(),
    })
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
