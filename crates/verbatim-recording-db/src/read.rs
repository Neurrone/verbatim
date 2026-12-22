//! The sealed database's reader: the logs read back into the [`Folder`]
//! the live loader gives, each line parsed once into the line types and
//! checked by the loader's own rules, and the view `lines` written out as
//! JSON Lines.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use verbatim_recording::blob::Hash;
use verbatim_recording::ids::{LogId, ThreadNo};
use verbatim_recording::line::{Line, Origin, assemble, key_of};
use verbatim_recording::load::{Folder, Lacks, LoadError, load_sealed_log, sealed_header};
use verbatim_recording::markers::{Marker, PlacedMarker};
use verbatim_recording::pairs::{PairError, check_pairs};
use verbatim_recording::video::{Video, VideoLine};

/// Why a sealed database could not be read.
#[derive(Debug)]
pub enum LoadDbError {
    /// SQLite could not open or read it.
    Database(rusqlite::Error),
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

/// A sealed database, opened to read.
pub(crate) fn open(path: &Path) -> Result<Connection, LoadDbError> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

/// One `line` row, joined to what it names.
struct Row {
    n: i64,
    thread: Option<i64>,
    t: i64,
    kind: String,
    body: Option<String>,
    inputs: Option<String>,
    call: Option<(String, String)>,
    answers: Option<(i64, String)>,
}

/// The query of one log's rows, in their order.
const ROWS: &str = "
SELECT line.n, line.thread, line.t, kind.name, body.json, inputs.json,
       called.name, shape.args, answered.n, given.json
FROM line
JOIN kind ON kind.id = line.kind
LEFT JOIN body ON body.id = line.body
LEFT JOIN body AS inputs ON inputs.id = line.inputs
LEFT JOIN call ON call.log = line.log AND call.n = line.n
LEFT JOIN shape ON shape.id = call.shape
LEFT JOIN kind AS called ON called.id = shape.kind
LEFT JOIN call AS answered ON answered.log = line.log AND answered.answer_n = line.n
LEFT JOIN answer AS given ON given.id = answered.answer
WHERE line.log = ?1
ORDER BY line.n
";

/// Loads the sealed recording at `path` into the logs it was sealed from,
/// their blobs from its `blob` table.
///
/// # Errors
///
/// The database cannot be read, a row does not parse, a log breaks one
/// of the loader's rules, or the messages between the processes do not pair.
pub fn load(path: &Path) -> Result<Folder, LoadDbError> {
    let db = open(path)?;
    let headers: Vec<String> = db
        .prepare("SELECT json FROM header")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let [header] = headers.as_slice() else {
        return Err(LoadDbError::Row {
            table: "header",
            row: "all".to_owned(),
            why: format!("{} rows, not one", headers.len()),
        });
    };
    let header = sealed_header(header.as_bytes()).map_err(LoadDbError::Load)?;
    let mut blobs: BTreeMap<Hash, Vec<u8>> = BTreeMap::new();
    let mut query = db.prepare("SELECT hash, bytes FROM blob")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let hash = Hash::parse(&name).ok_or_else(|| LoadDbError::Row {
            table: "blob",
            row: name.clone(),
            why: "the name is no hash".to_owned(),
        })?;
        blobs.insert(hash, row.get(1)?);
    }
    let named: Vec<(i64, String)> = db
        .prepare("SELECT id, name FROM log ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut logs = Vec::with_capacity(named.len());
    let mut query = db.prepare(ROWS)?;
    for (number, name) in named {
        let id: LogId = name
            .parse()
            .map_err(|error: verbatim_recording::ids::BadName| LoadDbError::Row {
                table: "log",
                row: name.clone(),
                why: error.to_string(),
            })?;
        let rows: Vec<Row> = query
            .query_map([number], |row| {
                let call = match (row.get(6)?, row.get(7)?) {
                    (Some(kind), Some(args)) => Some((kind, args)),
                    _ => None,
                };
                let answers = match (row.get(8)?, row.get(9)?) {
                    (Some(call), Some(answer)) => Some((call, answer)),
                    _ => None,
                };
                Ok(Row {
                    n: row.get(0)?,
                    thread: row.get(1)?,
                    t: row.get(2)?,
                    kind: row.get(3)?,
                    body: row.get(4)?,
                    inputs: row.get(5)?,
                    call,
                    answers,
                })
            })?
            .collect::<Result<_, _>>()?;
        let mut numbers = Vec::with_capacity(rows.len());
        let mut lines = Vec::with_capacity(rows.len());
        for row in rows {
            numbers.push(row.n);
            lines.push(line_of(id, &row)?);
        }
        let lacks = lacks_of(&db, number, id)?;
        let log =
            load_sealed_log(id, header.clone(), lacks, lines, &blobs).map_err(LoadDbError::Load)?;
        // The loader numbers the lines as their log did; a row that names
        // another number was not sealed from this log.
        for (numbered, n) in log.lines.iter().zip(&numbers) {
            if i64::try_from(numbered.n.get()).ok() != Some(*n) {
                return Err(LoadDbError::Row {
                    table: "line",
                    row: format!("{id} {n}"),
                    why: format!("the loader numbers it {}", numbered.n),
                });
            }
        }
        logs.push(log);
    }
    logs.sort_by_key(|log| log.id);
    let folder = Folder { logs };
    check_pairs(&folder).map_err(LoadDbError::Pairs)?;
    Ok(folder)
}

/// What the log numbered `number`, `id`'s, lacks; none where it has no row.
fn lacks_of(db: &Connection, number: i64, id: LogId) -> Result<Option<Lacks>, LoadDbError> {
    let mut query = db.prepare("SELECT first, count FROM lacks WHERE log = ?1")?;
    let mut rows = query.query([number])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let (first, count): (i64, i64) = (row.get(0)?, row.get(1)?);
    let first = u64::try_from(first).ok().and_then(NonZeroU64::new);
    match (first, u64::try_from(count)) {
        (Some(first), Ok(count)) => Ok(Some(Lacks { first, count })),
        _ => Err(LoadDbError::Row {
            table: "lacks",
            row: id.to_string(),
            why: "no line's number and count".to_owned(),
        }),
    }
}

/// The line one row holds, parsed by the line types.
fn line_of(id: LogId, row: &Row) -> Result<Line, LoadDbError> {
    let refuse = |why: String| LoadDbError::Row {
        table: "line",
        row: format!("{id} {}", row.n),
        why,
    };
    let th = match row.thread {
        None => Origin::Finalizer,
        Some(thread) => Origin::Thread(ThreadNo(
            u32::try_from(thread)
                .ok()
                .and_then(NonZeroU32::new)
                .ok_or_else(|| refuse(format!("{thread} is no thread's number")))?,
        )),
    };
    let t =
        u64::try_from(row.t).map_err(|error| refuse(format!("{} is no time: {error}", row.t)))?;
    let key = key_of(&row.kind).ok_or_else(|| refuse(format!("{:?} is no kind", row.kind)))?;
    let content = match (&row.body, &row.inputs, &row.call, &row.answers) {
        (Some(body), None, None, None) => body.clone(),
        (Some(rest), Some(inputs), None, None) if row.kind == "pass" => {
            let open = rest
                .strip_suffix('}')
                .ok_or_else(|| refuse("a pass's content is no object".to_owned()))?;
            format!("{open},\"inputs\":{inputs}}}")
        }
        (None, None, Some((kind, args)), None) if row.kind == "typed" => {
            let kind = serde_json::to_string(kind).map_err(|error| refuse(error.to_string()))?;
            let inner = args
                .strip_prefix('[')
                .and_then(|args| args.strip_suffix(']'))
                .ok_or_else(|| refuse("a call's arguments are no array".to_owned()))?;
            if inner.is_empty() {
                format!("[{kind}]")
            } else {
                format!("[{kind},{inner}]")
            }
        }
        (None, None, None, Some((call, answer))) if row.kind == "returned" => {
            format!("[{call},{answer}]")
        }
        _ => {
            return Err(refuse(format!(
                "a {} line's row holds no content of its kind",
                row.kind
            )));
        }
    };
    let text = assemble(id, th, t, key, &content);
    serde_json::from_str(&text).map_err(|error| refuse(error.to_string()))
}

/// The video's lines the database holds: none for a recording with no
/// video.
///
/// # Errors
///
/// The database cannot be read, or a row is no video line.
pub(crate) fn video(path: &Path) -> Result<Option<Video>, LoadDbError> {
    let db = open(path)?;
    let texts: Vec<(i64, String)> = db
        .prepare("SELECT place, json FROM video ORDER BY place")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let cuts: Vec<i64> = db
        .prepare("SELECT bytes FROM video_cut")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let torn = match cuts.as_slice() {
        [] => None,
        [bytes] => Some(
            u64::try_from(*bytes)
                .ok()
                .and_then(std::num::NonZeroU64::new)
                .ok_or_else(|| LoadDbError::Row {
                    table: "video_cut",
                    row: bytes.to_string(),
                    why: "no length".to_owned(),
                })?,
        ),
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
        .map(|(place, text)| {
            serde_json::from_str::<VideoLine>(&text).map_err(|error| LoadDbError::Row {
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
    let rows: Vec<(i64, i64, String)> = db
        .prepare("SELECT place, t, json FROM marker ORDER BY t, place")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|(place, t, text)| {
            let refuse = |why: String| LoadDbError::Row {
                table: "marker",
                row: place.to_string(),
                why,
            };
            Ok(PlacedMarker {
                t: u64::try_from(t).map_err(|error| refuse(format!("{t} is no time: {error}")))?,
                marker: serde_json::from_str::<Marker>(&text)
                    .map_err(|error| refuse(error.to_string()))?,
            })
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
    let line = format!(
        "{{\"process\":null,\"n\":null,\"thread\":null,\"t\":{},\"kind\":\"marker\",\"call\":null,\"content\":{content},\"inputs\":null,\"answer\":null,\"answers\":null}}\n",
        placed.t
    );
    out.write_all(line.as_bytes()).map_err(LoadDbError::Out)
}

/// Writes the view `lines` of the sealed recording at `path` into `out`,
/// one JSON object a line, by time, for jq, with the runner's
/// markers among them by time: each before the first line that is no
/// earlier than it, with a line's columns and the kind `marker`.
///
/// # Errors
///
/// The database cannot be read, or `out` cannot be written.
pub fn print_lines(path: &Path, out: &mut dyn Write) -> Result<(), LoadDbError> {
    let db = open(path)?;
    let mut query = db.prepare(
        "SELECT process, n, thread, t, kind, call, content, inputs, answer, answers \
         FROM lines",
    )?;
    let mut rows = query.query([])?;
    let mut markers = markers_in(&db)?.into_iter().peekable();
    let text = |value: Option<String>| -> Result<String, LoadDbError> {
        match value {
            Some(value) => serde_json::to_string(&value).map_err(|error| LoadDbError::Row {
                table: "lines",
                row: value.clone(),
                why: error.to_string(),
            }),
            None => Ok("null".to_owned()),
        }
    };
    let json = |value: Option<String>| value.unwrap_or_else(|| "null".to_owned());
    let number = |value: Option<i64>| value.map_or_else(|| "null".to_owned(), |n| n.to_string());
    while let Some(row) = rows.next()? {
        let t: i64 = row.get(3)?;
        while let Some(marker) =
            markers.next_if(|marker| i64::try_from(marker.t).is_ok_and(|at| at <= t))
        {
            print_marker(&marker, out)?;
        }
        let line = format!(
            "{{\"process\":{},\"n\":{},\"thread\":{},\"t\":{},\"kind\":{},\"call\":{},\"content\":{},\"inputs\":{},\"answer\":{},\"answers\":{}}}\n",
            text(row.get(0)?)?,
            row.get::<_, i64>(1)?,
            number(row.get(2)?),
            t,
            text(row.get(4)?)?,
            text(row.get(5)?)?,
            json(row.get(6)?),
            json(row.get(7)?),
            json(row.get(8)?),
            number(row.get(9)?),
        );
        out.write_all(line.as_bytes()).map_err(LoadDbError::Out)?;
    }
    for marker in markers {
        print_marker(&marker, out)?;
    }
    Ok(())
}
