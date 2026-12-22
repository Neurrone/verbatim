//! Sealing: a folder's
//! finalized logs, its runner's markers, its video's lines and its blobs
//! written into one database, `recording.sqlite`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Transaction, params};
use serde::Serialize;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Header, Kind, Origin, Pass, VideoStart, header_text};
use verbatim_recording::load::{Folder, LoadError};
use verbatim_recording::markers::{MARKERS, MarkersError, PlacedMarker, load_markers};
use verbatim_recording::seal::{SealError, Sealed, seal};
use verbatim_recording::video::{Video, line_text};

use crate::files::{self, ListedFile};
use crate::schema::{INDEXES, SCHEMA, VIEW};
use crate::state::{SealedFolder, Unsealed};
use crate::{DATABASE, DATABASE_PART, VideoReadError};

/// Why a folder was not sealed; its logs are kept as they were.
#[derive(Debug)]
pub enum SealFolderError {
    /// The folder could not be loaded.
    Load(LoadError),
    /// These logs are not finalized, so their processes may still write.
    Unfinalized(Vec<LogId>),
    /// The logs could not be merged into one order.
    Seal(SealError),
    /// The folder's `video.jsonl` could not be read.
    Video(VideoReadError),
    /// A line of the runner's `markers.jsonl` does not parse, or has no
    /// place on the run's clock.
    Markers(MarkersError),
    /// The database could not be written.
    Database(rusqlite::Error),
    /// A line's content could not be written as JSON.
    Encode(serde_json::Error),
    /// A call's line does not begin with its kind, as a call is written.
    Shape {
        /// Its log.
        log: LogId,
        /// Its number.
        n: NonZeroU64,
    },
    /// The merged order names a line the folder lacks, or leaves one out:
    /// a defect of the seal's order.
    Order,
    /// A number does not fit SQLite's integers.
    Range {
        /// What it numbers.
        what: &'static str,
    },
    /// A file could not be read, written, renamed or deleted.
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
            Self::Markers(error) => error.fmt(f),
            Self::Database(error) => write!(f, "the database: {error}"),
            Self::Encode(error) => write!(f, "a line cannot be written as JSON: {error}"),
            Self::Shape { log, n } => {
                write!(
                    f,
                    "{log}, line {n}: a call that does not begin with its kind"
                )
            }
            Self::Order => f.write_str(
                "the sealed order does not place each line of the folder once, a defect",
            ),
            Self::Range { what } => write!(f, "{what} does not fit SQLite's integers"),
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for SealFolderError {}

impl From<rusqlite::Error> for SealFolderError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

impl From<serde_json::Error> for SealFolderError {
    fn from(error: serde_json::Error) -> Self {
        Self::Encode(error)
    }
}

/// `value` as SQLite's integer.
pub(crate) fn int(value: u64, what: &'static str) -> Result<i64, SealFolderError> {
    i64::try_from(value).map_err(|_out_of_range| SealFolderError::Range { what })
}

/// A count or index as SQLite's integer.
fn index(value: usize, what: &'static str) -> Result<i64, SealFolderError> {
    i64::try_from(value).map_err(|_out_of_range| SealFolderError::Range { what })
}

impl Unsealed {
    /// Seals the folder, whose logs are `loaded`, all finalized, into its
    /// `recording.sqlite`, which lists the extra files that stay beside it,
    /// written whole under `recording.sqlite.part` and renamed. The files
    /// the database holds are then deleted by
    /// [`SealedFolder::delete_sealed`].
    ///
    /// # Errors
    ///
    /// The folder holds what no recording does, a log is not finalized, the logs cannot
    /// be merged, the runner's markers cannot be read or placed, or the
    /// database cannot be written or renamed. Every file is then kept as it
    /// was.
    pub fn seal(self, loaded: &Folder) -> Result<SealedFolder, SealFolderError> {
        let folder = self.path();
        let io = |path: &Path, error| SealFolderError::Io {
            path: path.to_owned(),
            error,
        };
        let video = self.video().map_err(SealFolderError::Video)?;
        let start = match video.as_ref().and_then(Video::start) {
            Some(at) => VideoStart::At(at),
            None => VideoStart::None,
        };
        let sealed = seal(loaded, start).map_err(SealFolderError::Seal)?;
        if !sealed.unfinalized.is_empty() {
            return Err(SealFolderError::Unfinalized(sealed.unfinalized));
        }
        let markers = markers_of(folder, &sealed.header)?;
        let part = folder.join(DATABASE_PART);
        // A seal that crashed leaves only this file.
        match fs::remove_file(&part) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io(&part, error)),
        }
        // A write that fails leaves the part file, which the next seal
        // deletes, as it does a crashed seal's.
        let extra = files::found(folder)?;
        write(&part, loaded, &sealed, &markers, video.as_ref(), &extra)?;
        let path = folder.join(DATABASE);
        fs::rename(&part, &path).map_err(|error| io(&path, error))?;
        Ok(SealedFolder::new(folder.to_owned()))
    }
}

/// The runner's markers in `folder`, placed on the clock of `header`; none
/// for a recording no scenario made, which holds no `markers.jsonl`.
fn markers_of(folder: &Path, header: &Header) -> Result<Vec<PlacedMarker>, SealFolderError> {
    let path = folder.join(MARKERS);
    match fs::read(&path) {
        Ok(bytes) => load_markers(&bytes, header).map_err(SealFolderError::Markers),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(SealFolderError::Io { path, error }),
    }
}

/// Writes the database at `part` in one transaction, with no journal, and
/// closes it, since Windows renames no file that is open.
fn write(
    part: &Path,
    folder: &Folder,
    sealed: &Sealed,
    markers: &[PlacedMarker],
    video: Option<&Video>,
    extra: &[ListedFile],
) -> Result<(), SealFolderError> {
    let mut db = Connection::open(part)?;
    db.execute_batch("PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;")?;
    db.execute_batch(SCHEMA)?;
    let tx = db.transaction()?;
    let header = header_text(&sealed.header)?;
    tx.execute(
        "INSERT INTO header (json) VALUES (?1)",
        params![header.trim_end()],
    )?;
    let lengths: Vec<usize> = folder.logs.iter().map(|log| log.lines.len()).collect();
    let places = places_of(&lengths, &sealed.order)?;
    let mut distinct = Distinct::default();
    for ((number, log), places) in (1_i64..).zip(&folder.logs).zip(&places) {
        tx.execute(
            "INSERT INTO log (id, name) VALUES (?1, ?2)",
            params![number, log.id.to_string()],
        )?;
        if let Some(lacks) = log.lacks {
            tx.execute(
                "INSERT INTO lacks (log, first, count) VALUES (?1, ?2, ?3)",
                params![
                    number,
                    int(lacks.first.get(), "a line's number")?,
                    int(lacks.count, "a count of lines")?
                ],
            )?;
        }
        write_log(&tx, &mut distinct, number, log, places)?;
    }
    let mut blobs: BTreeMap<String, &[u8]> = BTreeMap::new();
    for log in &folder.logs {
        for (hash, bytes) in &log.blobs {
            blobs.insert(hash.to_string(), bytes);
        }
    }
    for (hash, bytes) in blobs {
        tx.execute(
            "INSERT INTO blob (hash, bytes) VALUES (?1, ?2)",
            params![hash, bytes],
        )?;
    }
    for (place, placed) in (1_i64..).zip(markers) {
        tx.execute(
            "INSERT INTO marker (place, t, json) VALUES (?1, ?2, ?3)",
            params![
                place,
                int(placed.t, "a marker's time")?,
                placed.marker.text()?.trim_end()
            ],
        )?;
    }
    if let Some(video) = video {
        for (place, line) in (1_i64..).zip(&video.lines) {
            tx.execute(
                "INSERT INTO video (place, json) VALUES (?1, ?2)",
                params![place, line_text(line)?.trim_end()],
            )?;
        }
        if let Some(torn) = video.torn {
            tx.execute(
                "INSERT INTO video_cut (bytes) VALUES (?1)",
                params![int(torn.get(), "a torn video line's length")?],
            )?;
        }
    }
    files::write(&tx, extra)?;
    tx.execute_batch(INDEXES)?;
    tx.execute_batch(VIEW)?;
    tx.commit()?;
    db.close()
        .map_err(|(_, error)| SealFolderError::Database(error))
}

/// The distinct values written so far, each with its row's id: the
/// writer's map, so the tables need no unique index.
#[derive(Default)]
struct Distinct {
    /// Kinds of a line or a call, by name.
    kinds: BTreeMap<String, i64>,
    /// Calls, by their kind's id and their arguments.
    shapes: BTreeMap<(i64, String), i64>,
    /// Answers.
    answers: BTreeMap<String, i64>,
    /// Payloads.
    bodies: BTreeMap<String, i64>,
}

impl Distinct {
    /// The id of `value` in `table`, inserting it the first time.
    fn id(
        tx: &Transaction<'_>,
        map: &mut BTreeMap<String, i64>,
        insert: &str,
        value: String,
    ) -> Result<i64, SealFolderError> {
        if let Some(&id) = map.get(&value) {
            return Ok(id);
        }
        let id = index(map.len(), "a distinct value's id")?.saturating_add(1);
        tx.execute(insert, params![id, value])?;
        map.insert(value, id);
        Ok(id)
    }

    fn kind(&mut self, tx: &Transaction<'_>, name: &str) -> Result<i64, SealFolderError> {
        Self::id(
            tx,
            &mut self.kinds,
            "INSERT INTO kind (id, name) VALUES (?1, ?2)",
            name.to_owned(),
        )
    }

    fn body(&mut self, tx: &Transaction<'_>, json: String) -> Result<i64, SealFolderError> {
        Self::id(
            tx,
            &mut self.bodies,
            "INSERT INTO body (id, json) VALUES (?1, ?2)",
            json,
        )
    }

    fn answer(&mut self, tx: &Transaction<'_>, json: String) -> Result<i64, SealFolderError> {
        Self::id(
            tx,
            &mut self.answers,
            "INSERT INTO answer (id, json) VALUES (?1, ?2)",
            json,
        )
    }

    fn shape(
        &mut self,
        tx: &Transaction<'_>,
        kind: i64,
        args: String,
    ) -> Result<i64, SealFolderError> {
        let key = (kind, args);
        if let Some(&id) = self.shapes.get(&key) {
            return Ok(id);
        }
        let id = index(self.shapes.len(), "a call's id")?.saturating_add(1);
        tx.execute(
            "INSERT INTO shape (id, kind, args) VALUES (?1, ?2, ?3)",
            params![id, kind, &key.1],
        )?;
        self.shapes.insert(key, id);
        Ok(id)
    }
}

/// A `pass` line's content less its inputs, which the line names apart,
/// since they repeat where the pass's own numbers do not.
#[derive(Serialize)]
struct PassRest {
    n: u64,
    at: u64,
    padding: u64,
    frames: u64,
    hash: u64,
    underrun: bool,
}

/// A call's arguments as a JSON array, from its line's content
/// `[kind, args...]`: none when the content does not begin with the kind.
pub(crate) fn args_of(content: &str, kind: &str) -> Result<Option<String>, serde_json::Error> {
    let prefix = serde_json::to_string(kind)?;
    let Some(rest) = content
        .strip_prefix('[')
        .and_then(|rest| rest.strip_prefix(prefix.as_str()))
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return Ok(None);
    };
    Ok(if rest.is_empty() {
        Some("[]".to_owned())
    } else {
        rest.strip_prefix(',').map(|args| format!("[{args}]"))
    })
}

/// Each line's place in the merged `order`, by log and by line, for logs
/// of `lengths` lines each.
///
/// # Errors
///
/// [`SealFolderError::Order`] when the order names a line no log has, or
/// leaves one out.
pub(crate) fn places_of(
    lengths: &[usize],
    order: &[(usize, usize)],
) -> Result<Vec<Vec<i64>>, SealFolderError> {
    let mut placed: Vec<Vec<Option<i64>>> =
        lengths.iter().map(|length| vec![None; *length]).collect();
    for (place, &(log, at)) in order.iter().enumerate() {
        let slot = placed
            .get_mut(log)
            .and_then(|lines| lines.get_mut(at))
            .ok_or(SealFolderError::Order)?;
        *slot = Some(index(place, "a line's place")?);
    }
    placed
        .into_iter()
        .map(|lines| lines.into_iter().collect::<Option<Vec<i64>>>())
        .collect::<Option<_>>()
        .ok_or(SealFolderError::Order)
}

/// Writes `log`'s lines, its calls and their answers.
fn write_log(
    tx: &Transaction<'_>,
    distinct: &mut Distinct,
    number: i64,
    log: &verbatim_recording::load::Log,
    places: &[i64],
) -> Result<(), SealFolderError> {
    // Each answer whose call's line is in this log, by the call's number:
    // its call's row holds it, so its own line holds no body.
    let calls: BTreeSet<NonZeroU64> = log
        .lines
        .iter()
        .filter(|numbered| matches!(numbered.line.kind, Kind::Typed(_)))
        .map(|numbered| numbered.n)
        .collect();
    let mut answers: BTreeMap<NonZeroU64, (NonZeroU64, String)> = BTreeMap::new();
    for numbered in &log.lines {
        if let Kind::Returned(returned) = &numbered.line.kind
            && calls.contains(&returned.call)
        {
            answers.insert(
                returned.call,
                (numbered.n, returned.answer.text().to_owned()),
            );
        }
    }
    let mut insert_line = tx.prepare(
        "INSERT INTO line (log, n, thread, t, kind, body, inputs, place) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    let mut insert_call = tx.prepare(
        "INSERT INTO call (log, n, shape, answer_n, answer) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (numbered, &place) in log.lines.iter().zip(places) {
        let line = &numbered.line;
        let n = int(numbered.n.get(), "a line's number")?;
        let thread = match line.th {
            Origin::Thread(thread) => Some(i64::from(thread.0.get())),
            Origin::Finalizer => None,
        };
        let kind = distinct.kind(tx, line.kind.name())?;
        let (body, inputs) = match &line.kind {
            Kind::Typed(typed) => {
                let call_kind = typed.0.kind();
                let args =
                    args_of(&line.kind.content()?, &call_kind)?.ok_or(SealFolderError::Shape {
                        log: log.id,
                        n: numbered.n,
                    })?;
                let call_kind = distinct.kind(tx, &call_kind)?;
                let shape = distinct.shape(tx, call_kind, args)?;
                let (answer_n, answer) = match answers.remove(&numbered.n) {
                    Some((answer_n, json)) => (
                        Some(int(answer_n.get(), "a line's number")?),
                        Some(distinct.answer(tx, json)?),
                    ),
                    None => (None, None),
                };
                insert_call.execute(params![number, n, shape, answer_n, answer])?;
                (None, None)
            }
            Kind::Returned(returned) if calls.contains(&returned.call) => (None, None),
            Kind::Pass(Pass {
                n: pass,
                at,
                padding,
                frames,
                hash,
                underrun,
                inputs,
            }) => {
                let rest = serde_json::to_string(&PassRest {
                    n: *pass,
                    at: *at,
                    padding: *padding,
                    frames: *frames,
                    hash: *hash,
                    underrun: *underrun,
                })?;
                (
                    Some(distinct.body(tx, rest)?),
                    Some(distinct.body(tx, inputs.text().to_owned())?),
                )
            }
            other @ (Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Release(_)
            | Kind::Send(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Panic(_)
            | Kind::Gap(_)
            | Kind::Stopped(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Generation(_)
            | Kind::Exit(_)
            | Kind::Returned(_)
            | Kind::Copy(_)
            | Kind::Delivered(_)
            | Kind::Refused(_)
            | Kind::Unwritten(_)
            | Kind::Halt(_)
            | Kind::Due(_)
            | Kind::Ended(_)
            | Kind::Over(_)
            | Kind::Checkpoint(_)) => (Some(distinct.body(tx, other.content()?)?), None),
        };
        insert_line.execute(params![
            number,
            n,
            thread,
            int(line.t, "a line's time")?,
            kind,
            body,
            inputs,
            place
        ])?;
    }
    Ok(())
}
