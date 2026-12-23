//! Sealing: a folder's logs, written a piece at a time as they are read, then its
//! runner's markers, its video's lines and the list of its extra files, all into
//! one database, `recording.sqlite`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Params, params, params_from_iter};
use serde::Serialize;
use verbatim_recording::blob::Hash;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Header, Kind, Origin, Pass, VideoStart, header_text};
use verbatim_recording::load::{Lacks, LoadError, Numbered, Piece};
use verbatim_recording::markers::{MARKERS, MarkersError, PlacedMarker, load_markers};
use verbatim_recording::video::{Video, line_text};

use crate::files;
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
    /// The folder holds no log.
    Empty,
    /// This log's header differs from the first log's.
    Headers(LogId),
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
            Self::Empty => f.write_str("the recording holds no log"),
            Self::Headers(log) => write!(f, "{log}'s header differs from the recording's"),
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

/// The most a seal holds of the values it has written, to store each once: their
/// text, with [`ENTRY`] for each.
const HELD: usize = 16 << 20;

/// About what the map and the heap take for a value besides its text.
const ENTRY: usize = 96;

impl Unsealed {
    /// Begins the folder's database, `recording.sqlite.part`, in place of any that a
    /// crashed seal left.
    ///
    /// # Errors
    ///
    /// It cannot be made.
    pub fn begin(&self) -> Result<Sealing, SealFolderError> {
        self.begin_holding(HELD)
    }

    /// [`Unsealed::begin`], holding at most `most` of the values written.
    pub(crate) fn begin_holding(&self, most: usize) -> Result<Sealing, SealFolderError> {
        let part = Part(self.path().join(DATABASE_PART));
        part.remove().map_err(|error| SealFolderError::Io {
            path: part.0.clone(),
            error,
        })?;
        let db = Connection::open(&part.0)?;
        // The commit still flushes the file to the disk, since the logs are deleted
        // after it. Every id a row names is one this writer was given, so SQLite
        // looks none up; larger pages are fewer to fill.
        db.execute_batch(
            "PRAGMA page_size = 16384; PRAGMA foreign_keys = OFF; \
             PRAGMA journal_mode = OFF; BEGIN;",
        )?;
        db.execute_batch(SCHEMA)?;
        Ok(Sealing {
            db,
            part,
            header: None,
            logs: BTreeMap::new(),
            open: BTreeSet::new(),
            calls: BTreeMap::new(),
            lines: Vec::with_capacity(LINES),
            blobs: BTreeSet::new(),
            distinct: Distinct {
                ids: HashMap::new(),
                held: 0,
                most,
            },
        })
    }

    /// Seals the folder, whose logs `sealing` was given whole, into its
    /// `recording.sqlite`, which lists the extra files that stay beside it: the
    /// part file, committed and renamed. The files
    /// the database holds are then deleted by
    /// [`SealedFolder::delete_sealed`].
    ///
    /// # Errors
    ///
    /// The folder holds what no recording does, or no log, a log has no `end`,
    /// the runner's markers cannot be read or placed, or the
    /// database cannot be written or renamed. Every file is then kept as it
    /// was, and the part file is deleted.
    pub fn seal(self, sealing: Sealing) -> Result<SealedFolder, SealFolderError> {
        let folder = self.path();
        let Sealing {
            part,
            db,
            header,
            open,
            calls,
            mut lines,
            ..
        } = sealing;
        let header = header.ok_or(SealFolderError::Empty)?;
        if !open.is_empty() {
            return Err(SealFolderError::Unfinalized(open.into_iter().collect()));
        }
        write_lines(&db, &mut lines)?;
        for ((log, n), shape) in calls {
            insert(&db, CALL, params![log, n, shape, None::<i64>, None::<i64>])?;
        }
        let video = self.video().map_err(SealFolderError::Video)?;
        let start = match video.as_ref().and_then(Video::start) {
            Some(at) => VideoStart::At(at),
            None => VideoStart::None,
        };
        let header = Header {
            video: start,
            ..header
        };
        db.execute(
            "INSERT INTO header (json) VALUES (?1)",
            params![header_text(&header)?.trim_end()],
        )?;
        write_markers(&db, &markers_of(folder, &header)?)?;
        if let Some(video) = &video {
            write_video(&db, video)?;
        }
        files::write(&db, &files::found(folder)?)?;
        db.execute_batch(INDEXES)?;
        db.execute_batch(VIEW)?;
        db.execute_batch("COMMIT")?;
        // Windows renames no file that is open.
        db.close()
            .map_err(|(_, error)| SealFolderError::Database(error))?;
        let path = folder.join(DATABASE);
        fs::rename(&part.0, &path).map_err(|error| SealFolderError::Io {
            path: path.clone(),
            error,
        })?;
        Ok(SealedFolder::new(folder.to_owned()))
    }
}

/// The database's file until it is whole, deleted where it never is.
struct Part(PathBuf);

impl Part {
    /// Deletes it, where there is one.
    fn remove(&self) -> std::io::Result<()> {
        match fs::remove_file(&self.0) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // One that stays is deleted by the next seal.
        let _ = self.remove();
    }
}

/// A folder's database as its logs are written into it, in one transaction, with
/// no journal ([`Unsealed::begin`]). Of the lines it holds only their next few rows.
pub struct Sealing {
    // Closed before its file is deleted.
    db: Connection,
    part: Part,
    /// The logs' one header, once one is read.
    header: Option<Header>,
    /// Each log's row.
    logs: BTreeMap<LogId, i64>,
    /// The logs with no `end` line yet.
    open: BTreeSet<LogId>,
    /// The shape of each call not yet answered, by its log's row and its number: its
    /// row holds its answer.
    calls: BTreeMap<(i64, i64), i64>,
    /// The next `line` rows, written [`LINES`] at a time.
    lines: Vec<LineRow>,
    /// The blobs written.
    blobs: BTreeSet<Hash>,
    distinct: Distinct,
}

/// A `call` row.
const CALL: &str = "INSERT INTO call (log, n, shape, answer_n, answer) VALUES (?1, ?2, ?3, ?4, ?5)";

/// A `line` row, by its columns' order.
type LineRow = [Option<i64>; 7];

/// How many `line` rows one statement writes: a statement for each took a
/// second longer of the six that 250 MiB of logs take.
pub(crate) const LINES: usize = 32;

/// Writes `rows` in one statement, and empties it.
fn write_lines(db: &Connection, rows: &mut Vec<LineRow>) -> Result<(), SealFolderError> {
    if !rows.is_empty() {
        let values = vec!["(?, ?, ?, ?, ?, ?, ?)"; rows.len()].join(", ");
        let columns = "log, n, thread, t, kind, body, inputs";
        let row = params_from_iter(rows.iter().flatten());
        insert(
            db,
            &format!("INSERT INTO line ({columns}) VALUES {values}"),
            row,
        )?;
        rows.clear();
    }
    Ok(())
}

/// Runs `sql`, prepared once, and gives its row's id.
fn insert(db: &Connection, sql: &str, row: impl Params) -> Result<i64, SealFolderError> {
    db.prepare_cached(sql)?.execute(row)?;
    Ok(db.last_insert_rowid())
}

impl Sealing {
    /// Writes the next piece of a log.
    ///
    /// # Errors
    ///
    /// The database cannot be written, or a line's content cannot be written as its rows.
    pub fn piece(&mut self, piece: &Piece) -> Result<(), SealFolderError> {
        match piece {
            Piece::Blob(hash, bytes) => {
                if self.blobs.insert(*hash) {
                    let row = params![hash.to_string(), bytes];
                    insert(
                        &self.db,
                        "INSERT INTO blob (hash, bytes) VALUES (?1, ?2)",
                        row,
                    )?;
                }
                Ok(())
            }
            Piece::Line(line) => self.line(line),
        }
    }

    /// Writes what the log `id` is besides its lines, some of which are written.
    ///
    /// # Errors
    ///
    /// Its header is not the first log's, or the database cannot be written.
    pub fn log(
        &mut self,
        id: LogId,
        header: &Header,
        lacks: Option<Lacks>,
    ) -> Result<(), SealFolderError> {
        if self.header.get_or_insert_with(|| header.clone()) != header {
            return Err(SealFolderError::Headers(id));
        }
        if let Some(lacks) = lacks {
            let row = params![
                self.row(id)?,
                int(lacks.first.get(), "a line's number")?,
                int(lacks.count, "a count of lines")?
            ];
            insert(
                &self.db,
                "INSERT INTO lacks (log, first, count) VALUES (?1, ?2, ?3)",
                row,
            )?;
        }
        Ok(())
    }

    /// The row of the log `id`, written the first time.
    fn row(&mut self, id: LogId) -> Result<i64, SealFolderError> {
        if let Some(row) = self.logs.get(&id) {
            return Ok(*row);
        }
        let name = params![id.to_string()];
        let row = insert(&self.db, "INSERT INTO log (name) VALUES (?1)", name)?;
        self.logs.insert(id, row);
        self.open.insert(id);
        Ok(row)
    }

    /// Writes a line into its process's log.
    ///
    /// # Errors
    ///
    /// As [`Sealing::piece`].
    pub fn line(&mut self, numbered: &Numbered) -> Result<(), SealFolderError> {
        let line = &numbered.line;
        let log = self.row(line.p)?;
        let n = int(numbered.n.get(), "a line's number")?;
        let thread = match line.th {
            Origin::Thread(thread) => Some(i64::from(thread.0.get())),
            Origin::Finalizer => None,
        };
        let (db, distinct) = (&self.db, &mut self.distinct);
        let kind = distinct.id(db, Table::Kind, line.kind.name().to_owned())?;
        let (body, inputs) = match &line.kind {
            Kind::Typed(typed) => {
                let call_kind = typed.0.kind();
                let args =
                    args_of(&line.kind.content()?, &call_kind)?.ok_or(SealFolderError::Shape {
                        log: line.p,
                        n: numbered.n,
                    })?;
                let call_kind = distinct.id(db, Table::Kind, call_kind)?;
                let shape = distinct.id(db, Table::Shape { kind: call_kind }, args)?;
                self.calls.insert((log, n), shape);
                (None, None)
            }
            Kind::Returned(returned) => {
                let call = int(returned.call.get(), "a line's number")?;
                if let Some(shape) = self.calls.remove(&(log, call)) {
                    let answer = returned.answer.text().to_owned();
                    let answer = distinct.id(db, Table::Answer, answer)?;
                    insert(db, CALL, params![log, call, shape, n, answer])?;
                    (None, None)
                } else {
                    // Its call was not recorded.
                    let content = line.kind.content()?;
                    (Some(distinct.id(db, Table::Body, content)?), None)
                }
            }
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
                    Some(distinct.id(db, Table::Body, rest)?),
                    Some(distinct.id(db, Table::Body, inputs.text().to_owned())?),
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
            | Kind::Copy(_)
            | Kind::Delivered(_)
            | Kind::Refused(_)
            | Kind::Unwritten(_)
            | Kind::Halt(_)
            | Kind::Due(_)
            | Kind::Ended(_)
            | Kind::Over(_)
            | Kind::Checkpoint(_)) => (Some(distinct.id(db, Table::Body, other.content()?)?), None),
        };
        let t = int(line.t, "a line's time")?;
        self.lines.push([
            Some(log),
            Some(n),
            thread,
            Some(t),
            Some(kind),
            body,
            inputs,
        ]);
        if self.lines.len() >= LINES {
            write_lines(db, &mut self.lines)?;
        }
        if let Kind::End(_) = &line.kind {
            self.open.remove(&line.p);
        }
        Ok(())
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

/// Writes the runner's markers.
fn write_markers(db: &Connection, markers: &[PlacedMarker]) -> Result<(), SealFolderError> {
    for (place, placed) in (1_i64..).zip(markers) {
        db.execute(
            "INSERT INTO marker (place, t, json) VALUES (?1, ?2, ?3)",
            params![
                place,
                int(placed.t, "a marker's time")?,
                placed.marker.text()?.trim_end()
            ],
        )?;
    }
    Ok(())
}

/// Writes the video's lines.
fn write_video(db: &Connection, video: &Video) -> Result<(), SealFolderError> {
    for (place, line) in (1_i64..).zip(&video.lines) {
        db.execute(
            "INSERT INTO video (place, json) VALUES (?1, ?2)",
            params![place, line_text(line)?.trim_end()],
        )?;
    }
    if let Some(torn) = video.torn {
        db.execute(
            "INSERT INTO video_cut (bytes) VALUES (?1)",
            params![int(torn.get(), "a torn video line's length")?],
        )?;
    }
    Ok(())
}

/// A table of distinct values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Table {
    /// Kinds of a line or a call, by name.
    Kind,
    /// Calls, by their kind's row and their arguments.
    Shape {
        /// The kind's row.
        kind: i64,
    },
    /// Answers.
    Answer,
    /// Payloads.
    Body,
}

/// The distinct values written so far, each with its row's id: the
/// writer's map, so the tables need no unique index. It is emptied once it holds
/// `most`, and a value that comes again is then stored again.
struct Distinct {
    ids: HashMap<(Table, String), i64>,
    /// How much it holds, as [`HELD`] counts it.
    held: usize,
    most: usize,
}

impl Distinct {
    /// The id of `value` in `table`, inserting it the first time.
    fn id(&mut self, db: &Connection, table: Table, value: String) -> Result<i64, SealFolderError> {
        let key = (table, value);
        if let Some(&id) = self.ids.get(&key) {
            return Ok(id);
        }
        let value = &key.1;
        let id = match table {
            Table::Kind => insert(db, "INSERT INTO kind (name) VALUES (?1)", params![value]),
            Table::Shape { kind } => insert(
                db,
                "INSERT INTO shape (kind, args) VALUES (?1, ?2)",
                params![kind, value],
            ),
            Table::Answer => insert(db, "INSERT INTO answer (json) VALUES (?1)", params![value]),
            Table::Body => insert(db, "INSERT INTO body (json) VALUES (?1)", params![value]),
        }?;
        let size = value.len().saturating_add(ENTRY);
        if self.held.saturating_add(size) > self.most {
            self.ids.clear();
            self.held = 0;
        }
        self.held = self.held.saturating_add(size);
        self.ids.insert(key, id);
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
