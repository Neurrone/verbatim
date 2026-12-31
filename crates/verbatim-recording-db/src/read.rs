//! The sealed database's reader: the logs read back into the [`Folder`]
//! the live loader gives, each line parsed once into the line types and
//! checked by the loader's own rules, and the view `lines` written out as
//! JSON Lines.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::Write;
use std::num::NonZeroU64;
use std::path::Path;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use verbatim_recording::blob::Hash;
use verbatim_recording::ids::{LogId, ThreadNo};
use verbatim_recording::line::{
    Json, Kind, Line, Origin, Pass, Released, Returned, Typed, VERSION,
};
use verbatim_recording::load::{Folder, Lacks, LoadError, load_sealed_log, numbers, sealed_header};
use verbatim_recording::markers::{Marker, PlacedMarker};
use verbatim_recording::pairs::{PairError, check_pairs};
use verbatim_recording::video::{Video, VideoLine};

use crate::schema::{
    APPLICATION, BlobRow, HeaderRow, KindId, KindRow, LacksRow, LineRow, LogKey, LogRow, MarkerRow,
    PassRow, TextId, TextRow, VideoCutRow, VideoRow, temporary_views,
};
use crate::table::Table as _;

/// Why a sealed database could not be read.
#[derive(Debug)]
pub enum LoadDbError {
    /// SQLite could not open or read it.
    Database(rusqlite::Error),
    /// It is an SQLite file that says it is no recording.
    Foreign,
    /// It is a recording of this version of the format, which this build does not read.
    Version(i64),
    /// Its header, or a log built from its rows, broke the loader's rules.
    Load(LoadError),
    /// The messages between its processes do not pair.
    Pairs(PairError),
    /// A row does not parse.
    Row {
        /// Its table.
        table: &'static str,
        /// Which row: its log and number, or its key.
        row: String,
        /// Why.
        why: String,
    },
    /// The database's folder could not be listed.
    Folder {
        /// The folder.
        path: std::path::PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// Writing the lines or the list out failed.
    Out(std::io::Error),
}

impl fmt::Display for LoadDbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(error) => write!(f, "the database: {error}"),
            Self::Foreign => f.write_str("not a Verbatim recording, or one made before version 1"),
            Self::Version(version) => write!(
                f,
                "a recording of version {version}; this build reads version {VERSION}"
            ),
            Self::Load(error) => error.fmt(f),
            Self::Pairs(error) => error.fmt(f),
            Self::Row { table, row, why } => write!(f, "{table}, row {row}: {why}"),
            Self::Folder { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Out(error) => write!(f, "writing the lines: {error}"),
        }
    }
}

impl std::error::Error for LoadDbError {}

impl From<rusqlite::Error> for LoadDbError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

/// A sealed database of this build's version, opened to read, with today's views in
/// place of those it was sealed with.
pub(crate) fn open(path: &Path) -> Result<Connection, LoadDbError> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let says = |what: &str| db.pragma_query_value(None, what, |row| row.get::<_, i64>(0));
    if says("application_id")? != APPLICATION {
        return Err(LoadDbError::Foreign);
    }
    match says("user_version")? {
        version if version == i64::from(VERSION) => {
            db.execute_batch(&temporary_views())?;
            Ok(db)
        }
        version => Err(LoadDbError::Version(version)),
    }
}

/// Loads the sealed recording at `path` into the logs it was sealed from,
/// their blobs from its `blob` table.
///
/// # Errors
///
/// The database cannot be read, a row does not parse, a log breaks one
/// of the loader's rules, or the messages between the processes do not pair.
pub fn load(path: &Path) -> Result<Folder, LoadDbError> {
    let db = open(path)?;
    let headers = HeaderRow::select(&db, "")?;
    let [header] = headers.as_slice() else {
        return Err(LoadDbError::Row {
            table: "header",
            row: "all".to_owned(),
            why: format!("{} rows, not one", headers.len()),
        });
    };
    let header = sealed_header(header.json.as_bytes()).map_err(LoadDbError::Load)?;
    let mut blobs: BTreeMap<Hash, Vec<u8>> = BTreeMap::new();
    for row in BlobRow::select(&db, "")? {
        let hash = Hash::parse(&row.hash).ok_or_else(|| LoadDbError::Row {
            table: "blob",
            row: row.hash.clone(),
            why: "the name is no hash".to_owned(),
        })?;
        blobs.insert(hash, row.bytes);
    }
    let mut lacks: BTreeMap<LogKey, Lacks> = LacksRow::select(&db, "")?
        .into_iter()
        .map(|LacksRow { log, first, count }| (log, Lacks { first, count }))
        .collect();
    let mut lines: BTreeMap<LogKey, Vec<LineRow>> = BTreeMap::new();
    for row in LineRow::select(&db, "ORDER BY log, n")? {
        lines.entry(row.log).or_default().push(row);
    }
    let mut contents = Contents::of(&db)?;
    let mut logs = Vec::new();
    for LogRow { id: key, name } in LogRow::select(&db, "")? {
        let id: LogId = name
            .parse()
            .map_err(|error: verbatim_recording::ids::BadName| LoadDbError::Row {
                table: "log",
                row: name.clone(),
                why: error.to_string(),
            })?;
        let rows = lines.remove(&key).unwrap_or_default();
        let lacks = lacks.remove(&key);
        let given: Vec<NonZeroU64> = rows.iter().map(|row| row.n).collect();
        let refuse = |n: NonZeroU64, why: String| LoadDbError::Row {
            table: "line",
            row: format!("{id} {n}"),
            why,
        };
        let mut read = Vec::with_capacity(rows.len());
        for row in &rows {
            let kind = contents.kind(row).map_err(|why| refuse(row.n, why))?;
            let th = row
                .thread
                .map_or(Origin::Finalizer, |n| Origin::Thread(ThreadNo(n)));
            let (p, t) = (id, row.t);
            read.push(Line { p, th, t, kind });
        }
        // The lines are numbered as their process numbered them; a row that names
        // another number is not the next of this log.
        let kinds = read.iter().map(|line| &line.kind);
        let numbers = numbers(id, lacks, kinds).map_err(LoadDbError::Load)?;
        if let Some((n, next)) = given.iter().zip(&numbers).find(|(n, next)| n != next) {
            return Err(refuse(*n, format!("the loader numbers it {next}")));
        }
        let log =
            load_sealed_log(id, header.clone(), lacks, read, &blobs).map_err(LoadDbError::Load)?;
        logs.push(log);
    }
    let unnamed = lines.keys().map(|log| ("line", *log));
    let unnamed = unnamed.chain(lacks.keys().map(|log| ("lacks", *log)));
    let passes = contents.passes.keys().map(|(log, _)| ("pass", *log));
    if let Some((table, LogKey(log))) = unnamed.chain(passes).next() {
        return Err(LoadDbError::Row {
            table,
            row: format!("log {log}"),
            why: "there is no line or no log of its own".to_owned(),
        });
    }
    logs.sort_by_key(|log| log.id);
    let folder = Folder { logs };
    check_pairs(&folder).map_err(LoadDbError::Pairs)?;
    Ok(folder)
}

/// What the lines' rows name.
struct Contents {
    kinds: HashMap<KindId, KindRow>,
    texts: HashMap<TextId, String>,
    /// The passes whose lines are not read yet.
    passes: BTreeMap<(LogKey, NonZeroU64), PassRow>,
    /// Each distinct call read so far, parsed once.
    calls: HashMap<(KindId, TextId), Typed>,
}

impl Contents {
    /// The database's.
    fn of(db: &Connection) -> Result<Self, LoadDbError> {
        let kinds = KindRow::select(db, "")?.into_iter();
        let texts = TextRow::select(db, "")?.into_iter();
        let passes = PassRow::select(db, "")?.into_iter();
        Ok(Self {
            kinds: kinds.map(|row| (row.id, row)).collect(),
            texts: texts.map(|row| (row.id, row.json)).collect(),
            passes: passes.map(|row| ((row.log, row.n), row)).collect(),
            calls: HashMap::new(),
        })
    }

    /// What the line of `row` records, or why the row is none's.
    fn kind(&mut self, row: &LineRow) -> Result<Kind, String> {
        let unread = |error: serde_json::Error| error.to_string();
        let kind = self.kinds.get(&row.kind);
        let KindRow { name, call, .. } =
            kind.ok_or_else(|| format!("its kind {} is not there", row.kind.0))?;
        let text = self.texts.get(&row.text);
        let text = text.ok_or_else(|| format!("its text {} is not there", row.text.0))?;
        match (name.as_str(), call, row.answers) {
            ("typed", Some(call), None) => {
                let key = (row.kind, row.text);
                if let Some(typed) = self.calls.get(&key) {
                    return Ok(Kind::Typed(typed.clone()));
                }
                let content = content_of(call, text)
                    .ok_or_else(|| "a call's arguments are no array".to_owned())?;
                let typed: Typed = serde_json::from_str(&content).map_err(unread)?;
                self.calls.insert(key, typed.clone());
                Ok(Kind::Typed(typed))
            }
            ("returned", None, Some(call)) => {
                let answer = Json::parse(text.as_bytes()).map_err(unread)?;
                Ok(Kind::Returned(Returned { call, answer }))
            }
            ("released", None, Some(release)) if text == "null" => {
                Ok(Kind::Released(Released(release)))
            }
            ("pass", None, None) => {
                let pass = self.passes.remove(&(row.log, row.n));
                let pass = pass.ok_or_else(|| "it has no row in the table pass".to_owned())?;
                Ok(Kind::Pass(Pass {
                    n: pass.pass,
                    at: pass.at,
                    padding: pass.padding,
                    frames: pass.frames,
                    hash: pass.hash.cast_unsigned(),
                    loudest: pass.loudest,
                    underrun: pass.underrun,
                    inputs: Json::parse(text.as_bytes()).map_err(unread)?,
                }))
            }
            ("typed" | "returned" | "released", _, _) | (_, Some(_), _) | (_, _, Some(_)) => {
                Err(format!("a {name} line's row holds what its kind does not"))
            }
            (name, None, None) => (Kind::named(name, text).map_err(unread)?)
                .ok_or_else(|| format!("{name:?} is no kind")),
        }
    }
}

/// A call's line's content, `[kind, args...]`, from its `call` and its arguments as a
/// JSON array, as [`crate::write::args_of`] split it; none for `args` of another form.
fn content_of(call: &str, args: &str) -> Option<String> {
    let args = args.strip_prefix('[')?.strip_suffix(']')?;
    let comma = if args.is_empty() { "" } else { "," };
    Some(format!("[\"{call}\"{comma}{args}]"))
}

/// The video's lines the database holds: none for a recording with no
/// video.
///
/// # Errors
///
/// The database cannot be read, or a row is no video line.
pub(crate) fn video(path: &Path) -> Result<Option<Video>, LoadDbError> {
    let db = open(path)?;
    let texts = VideoRow::select(&db, "ORDER BY place")?;
    let cuts = VideoCutRow::select(&db, "")?;
    let torn = match cuts.as_slice() {
        [] => None,
        [cut] => Some(cut.bytes),
        _ => {
            return Err(LoadDbError::Row {
                table: "video_cut",
                row: "all".to_owned(),
                why: format!("{} rows, not one", cuts.len()),
            });
        }
    };
    if texts.is_empty() && torn.is_none() {
        return Ok(None);
    }
    let lines = texts
        .into_iter()
        .map(|VideoRow { place, json }| {
            serde_json::from_str::<VideoLine>(&json).map_err(|error| LoadDbError::Row {
                table: "video",
                row: place.to_string(),
                why: error.to_string(),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Some(Video { lines, torn }))
}

/// The runner's markers in the sealed recording at `path`, by time; none in a
/// recording no scenario made.
///
/// # Errors
///
/// The database cannot be read, or holds a marker that does not parse.
pub fn markers(path: &Path) -> Result<Vec<PlacedMarker>, LoadDbError> {
    markers_in(&open(path)?)
}

/// The runner's markers `db` holds, by time.
fn markers_in(db: &Connection) -> Result<Vec<PlacedMarker>, LoadDbError> {
    let rows = MarkerRow::select(db, "ORDER BY t, place")?.into_iter();
    rows.map(|MarkerRow { place, t, json }| {
        let marker = serde_json::from_str::<Marker>(&json).map_err(|error| LoadDbError::Row {
            table: "marker",
            row: place.to_string(),
            why: error.to_string(),
        })?;
        Ok(PlacedMarker { t, marker })
    })
    .collect()
}

/// Writes `placed` into `out` as [`print_lines`] shows a marker: an object
/// of a line's columns, of which it has a time, a kind and a content.
fn print_marker(placed: &PlacedMarker, out: &mut dyn Write) -> Result<(), LoadDbError> {
    let content = serde_json::to_string(&placed.marker).map_err(|error| LoadDbError::Row {
        table: "marker",
        row: placed.marker.did.to_string(),
        why: error.to_string(),
    })?;
    let t = placed.t;
    writeln!(
        out,
        "{{\"t\":{t},\"kind\":\"marker\",\"content\":{content}}}"
    )
    .map_err(LoadDbError::Out)
}

/// Writes the view `lines` of the sealed recording at `path` into `out`,
/// one JSON object a line, by time, for jq, each with the view's columns that hold
/// something, with the runner's
/// markers among them by time: each before the first line that is no
/// earlier than it, with a time, the kind `marker` and a content.
///
/// # Errors
///
/// The database cannot be read, or `out` cannot be written.
pub fn print_lines(path: &Path, out: &mut dyn Write) -> Result<(), LoadDbError> {
    let db = open(path)?;
    let mut query = db.prepare("SELECT * FROM lines")?;
    let names: Vec<String> = query.column_names().map(str::to_owned).collect();
    let mut rows = query.query([])?;
    let mut markers = markers_in(&db)?.into_iter().peekable();
    while let Some(row) = rows.next()? {
        let t: u64 = row.get("t")?;
        while let Some(marker) = markers.next_if(|marker| marker.t <= t) {
            print_marker(&marker, out)?;
        }
        let mut held = Vec::with_capacity(names.len());
        for (at, name) in names.iter().enumerate() {
            let value = match row.get_ref(at)? {
                ValueRef::Null => continue,
                ValueRef::Integer(number) => number.to_string(),
                ValueRef::Real(number) => number.to_string(),
                ValueRef::Text(text) | ValueRef::Blob(text) => {
                    let text = String::from_utf8_lossy(text);
                    if name == "content" {
                        text.into_owned()
                    } else {
                        serde_json::Value::from(text).to_string()
                    }
                }
            };
            held.push(format!("\"{name}\":{value}"));
        }
        writeln!(out, "{{{}}}", held.join(",")).map_err(LoadDbError::Out)?;
    }
    for marker in markers {
        print_marker(&marker, out)?;
    }
    Ok(())
}
