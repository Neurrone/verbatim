//! Sealing: a folder's logs, written a piece at a time as they are read, then its
//! runner's markers, its video's lines and the list of its extra files, all into
//! one database, `recording.sqlite`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use verbatim_recording::blob::Hash;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Header, Kind, Origin, Released, VERSION, VideoStart, header_text};
use verbatim_recording::load::{Lacks, LoadError, Numbered, Piece};
use verbatim_recording::markers::{MARKERS, MarkersError, PlacedMarker, load_markers};
use verbatim_recording::video::{Video, line_text};

use crate::files;
use crate::schema::{
    APPLICATION, BlobRow, HeaderRow, KindId, KindRow, LacksRow, LineRow, LogKey, LogRow, MarkerRow,
    PassRow, TextId, TextRow, VideoCutRow, VideoRow, schema,
};
use crate::state::{SealedFolder, Unsealed};
use crate::table::Table as _;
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

/// The most a seal holds of the texts it has written, to store each once: their
/// text, with [`ENTRY`] for each.
const HELD: usize = 16 << 20;

/// About what the map and the heap take for a text besides itself.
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

    /// [`Unsealed::begin`], holding at most `most` of the texts written.
    pub(crate) fn begin_holding(&self, most: usize) -> Result<Sealing, SealFolderError> {
        let part = Part(self.path().join(DATABASE_PART));
        part.remove().map_err(|error| SealFolderError::Io {
            path: part.0.clone(),
            error,
        })?;
        let db = Connection::open(&part.0)?;
        // The commit still flushes the file to the disk, since the logs are deleted
        // after it. Every id a row names is one this writer was given, so SQLite
        // looks none up.
        db.execute_batch(&format!(
            "PRAGMA application_id = {APPLICATION}; PRAGMA user_version = {VERSION}; \
             PRAGMA foreign_keys = OFF; PRAGMA journal_mode = OFF; BEGIN;"
        ))?;
        db.execute_batch(&schema())?;
        Ok(Sealing {
            db,
            part,
            header: None,
            logs: BTreeMap::new(),
            open: BTreeSet::new(),
            lines: Vec::with_capacity(LINES),
            blobs: BTreeSet::new(),
            kinds: HashMap::new(),
            texts: Texts {
                ids: HashMap::new(),
                last: 0,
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
            lines,
            ..
        } = sealing;
        let header = header.ok_or(SealFolderError::Empty)?;
        if !open.is_empty() {
            return Err(SealFolderError::Unfinalized(open.into_iter().collect()));
        }
        LineRow::insert(&db, &lines)?;
        let video = self.video().map_err(SealFolderError::Video)?;
        let start = match video.as_ref().and_then(Video::start) {
            Some(at) => VideoStart::At(at),
            None => VideoStart::None,
        };
        let header = Header {
            video: start,
            ..header
        };
        let json = header_text(&header)?.trim_end().to_owned();
        HeaderRow::insert(&db, &[HeaderRow { json }])?;
        write_markers(&db, &markers_of(folder, &header)?)?;
        if let Some(video) = &video {
            write_video(&db, video)?;
        }
        files::write(&db, &files::found(folder)?)?;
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
    logs: BTreeMap<LogId, LogKey>,
    /// The logs with no `end` line yet.
    open: BTreeSet<LogId>,
    /// The next `line` rows, written [`LINES`] at a time.
    lines: Vec<LineRow>,
    /// The blobs written.
    blobs: BTreeSet<Hash>,
    /// Each kind's row, by its name and its call's.
    kinds: HashMap<(&'static str, Option<String>), KindId>,
    texts: Texts,
}

/// How many `line` rows one statement writes: a statement for each took a
/// second longer of the six that 250 MiB of logs take.
pub(crate) const LINES: usize = 32;

/// The id of the row after `count` others.
fn next_id(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX).saturating_add(1)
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
                    let (hash, bytes) = (hash.to_string(), bytes.clone());
                    BlobRow::insert(&self.db, &[BlobRow { hash, bytes }])?;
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
            let log = self.row(id)?;
            let Lacks { first, count } = lacks;
            LacksRow::insert(&self.db, &[LacksRow { log, first, count }])?;
        }
        Ok(())
    }

    /// The row of `log`, written the first time.
    fn row(&mut self, log: LogId) -> Result<LogKey, SealFolderError> {
        if let Some(id) = self.logs.get(&log) {
            return Ok(*id);
        }
        let id = LogKey(next_id(self.logs.len()));
        let name = log.to_string();
        LogRow::insert(&self.db, &[LogRow { id, name }])?;
        self.logs.insert(log, id);
        self.open.insert(log);
        Ok(id)
    }

    /// Writes a line into its process's log.
    ///
    /// # Errors
    ///
    /// As [`Sealing::piece`].
    pub fn line(&mut self, numbered: &Numbered) -> Result<(), SealFolderError> {
        let Numbered { n, line } = numbered;
        let log = self.row(line.p)?;
        let mut call = None;
        let mut answers = None;
        let text = if let Kind::Typed(typed) = &line.kind {
            let name = typed.0.kind();
            let args = args_of(&line.kind.content()?, &name)?;
            call = Some(name);
            args.ok_or(SealFolderError::Shape { log: line.p, n: *n })?
        } else if let Kind::Returned(returned) = &line.kind {
            answers = Some(returned.call);
            returned.answer.text().to_owned()
        } else if let Kind::Released(Released(release)) = &line.kind {
            answers = Some(*release);
            "null".to_owned()
        } else if let Kind::Pass(pass) = &line.kind {
            let row = PassRow {
                log,
                n: *n,
                pass: pass.n,
                at: pass.at,
                padding: pass.padding,
                frames: pass.frames,
                hash: pass.hash.cast_signed(),
                loudest: pass.loudest,
                underrun: pass.underrun,
            };
            PassRow::insert(&self.db, &[row])?;
            pass.inputs.text().to_owned()
        } else {
            line.kind.content()?
        };
        let row = LineRow {
            log,
            n: *n,
            thread: match line.th {
                Origin::Thread(thread) => Some(thread.0),
                Origin::Finalizer => None,
            },
            t: line.t,
            kind: self.kind(line.kind.name(), call)?,
            answers,
            text: self.texts.id(&self.db, text)?,
        };
        self.lines.push(row);
        if self.lines.len() >= LINES {
            LineRow::insert(&self.db, &self.lines)?;
            self.lines.clear();
        }
        if let Kind::End(_) = &line.kind {
            self.open.remove(&line.p);
        }
        Ok(())
    }

    /// The row of the kind `name`, or of the calls `call` of it, written the first time.
    fn kind(
        &mut self,
        name: &'static str,
        call: Option<String>,
    ) -> Result<KindId, SealFolderError> {
        let key = (name, call);
        if let Some(id) = self.kinds.get(&key) {
            return Ok(*id);
        }
        let id = KindId(next_id(self.kinds.len()));
        let (name, call) = (name.to_owned(), key.1.clone());
        KindRow::insert(&self.db, &[KindRow { id, name, call }])?;
        self.kinds.insert(key, id);
        Ok(id)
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
    for (place, PlacedMarker { t, marker }) in (1..).zip(markers) {
        let (t, json) = (*t, marker.text()?.trim_end().to_owned());
        MarkerRow::insert(db, &[MarkerRow { place, t, json }])?;
    }
    Ok(())
}

/// Writes the video's lines.
fn write_video(db: &Connection, video: &Video) -> Result<(), SealFolderError> {
    for (place, line) in (1..).zip(&video.lines) {
        let json = line_text(line)?.trim_end().to_owned();
        VideoRow::insert(db, &[VideoRow { place, json }])?;
    }
    if let Some(bytes) = video.torn {
        VideoCutRow::insert(db, &[VideoCutRow { bytes }])?;
    }
    Ok(())
}

/// The texts written so far, each with its row's id: the writer's map, so the table
/// needs no unique index. It is emptied once it holds `most`, and a text that comes
/// again is then stored again.
struct Texts {
    ids: HashMap<String, TextId>,
    /// The last row's id.
    last: i64,
    /// How much it holds, as [`HELD`] counts it.
    held: usize,
    most: usize,
}

impl Texts {
    /// The id of `json`, written the first time.
    fn id(&mut self, db: &Connection, json: String) -> Result<TextId, SealFolderError> {
        if let Some(id) = self.ids.get(&json) {
            return Ok(*id);
        }
        self.last = self.last.saturating_add(1);
        let id = TextId(self.last);
        let row = TextRow { id, json };
        TextRow::insert(db, std::slice::from_ref(&row))?;
        let size = row.json.len().saturating_add(ENTRY);
        if self.held.saturating_add(size) > self.most {
            self.ids.clear();
            self.held = 0;
        }
        self.held = self.held.saturating_add(size);
        self.ids.insert(row.json, id);
        Ok(id)
    }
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
