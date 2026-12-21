//! The list of a recording's extra files, the table `file`: written as the
//! folder is sealed, and read back to say which of them still lie beside
//! the database. Nothing else reads it, so a database shared alone loads
//! and replays.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rusqlite::{Transaction, params};
use verbatim_recording::extra::{CrashDump, Extra};
use verbatim_recording::load::{Entry, LoadError, Named};

use crate::read::{LoadDbError, open};
use crate::write::{SealFolderError, int};

/// One extra file, as the folder held it at the seal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedFile {
    /// Its name.
    pub name: String,
    /// What it is, as its name says.
    pub extra: Extra,
    /// When it was made: its last write, in microseconds since the Unix
    /// epoch, as the lines' own times read.
    pub t: u64,
    /// Its size.
    pub bytes: u64,
}

/// The extra files `folder` holds, by name.
///
/// # Errors
///
/// The folder or a file's size and time cannot be read, or it holds an
/// entry no recording does.
pub(crate) fn found(folder: &Path) -> Result<Vec<ListedFile>, SealFolderError> {
    let failed = |path: &Path, error| SealFolderError::Io {
        path: path.to_owned(),
        error,
    };
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(|error| failed(folder, error))? {
        let path = entry.map_err(|error| failed(folder, error))?.path();
        let stray = || SealFolderError::Load(LoadError::Stray(path.clone()));
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(stray)?;
        let extra = match Entry::parse(name).ok_or_else(stray)? {
            Entry::Extra(extra) => extra,
            Entry::Segment(_) | Entry::Store | Entry::Named(_) => continue,
        };
        let metadata = fs::metadata(&path).map_err(|error| failed(&path, error))?;
        let made = metadata.modified().map_err(|error| failed(&path, error))?;
        let made = made
            .duration_since(UNIX_EPOCH)
            .map_err(|error| failed(&path, io::Error::other(error)))?;
        files.push(ListedFile {
            name: name.to_owned(),
            extra,
            t: u64::try_from(made.as_micros()).map_err(|_past| SealFolderError::Range {
                what: "a file's time",
            })?,
            bytes: metadata.len(),
        });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// Writes `files` into the table.
pub(crate) fn write(tx: &Transaction<'_>, files: &[ListedFile]) -> Result<(), SealFolderError> {
    for file in files {
        tx.execute(
            "INSERT INTO file (name, kind, process, t, bytes) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                file.name,
                file.extra.kind(),
                file.extra.process().map(|log| log.to_string()),
                int(file.t, "a file's time")?,
                int(file.bytes, "a file's size")?
            ],
        )?;
    }
    Ok(())
}

/// Whether a listed file lies beside the database.
#[derive(Debug)]
pub enum Beside {
    /// It does, of the size listed.
    AsListed,
    /// It does, of this size instead.
    Resized(u64),
    /// It does not.
    Missing,
    /// It could not be looked at.
    Unread(io::Error),
}

impl Beside {
    /// What is wrong with it; none when it is as listed.
    fn wrong(&self) -> Option<String> {
        match self {
            Self::AsListed => None,
            Self::Resized(now) => Some(format!("CHANGED: it has {now} bytes now")),
            Self::Missing => Some("MISSING: it is not beside the database".to_owned()),
            Self::Unread(error) => Some(format!("it could not be looked at: {error}")),
        }
    }
}

/// What a file the database holds is, where it still lies beside it.
const LEFT_OVER: &str = "LEFT OVER: the database holds what is in it, and it can be deleted";

/// What the token of a sealed folder with no account says.
const UNFINISHED: &str =
    "NOT FINISHED: whoever sealed the folder still runs, or ended before it wrote its account";

/// What is wrong with a recording's file that its database does not list.
const NOT_LISTED: &str = "NOT LISTED: it lies beside the database, which does not list it";

/// A sealed recording's extra files: those its database lists, and what
/// else lies beside it.
#[derive(Debug)]
pub struct Files {
    /// Each listed file, by name, and whether it is there.
    pub listed: Vec<(ListedFile, Beside)>,
    /// The names of the files beside it that a recording's folder may hold
    /// and that the database neither lists nor holds, but for the account.
    pub unlisted: Vec<String>,
    /// The names of the files the database holds that still lie beside it,
    /// since whoever sealed the folder could not delete them, or ended
    /// first.
    pub left_over: Vec<String>,
    /// The name of the token of whoever finishes the folder, where its
    /// account is not written.
    pub unfinished: Option<String>,
    /// The names of what else lies there, which is no part of a recording.
    pub others: Vec<String>,
    /// The time of the recording's first line.
    start: Option<u64>,
}

impl Files {
    /// Where the folder is not as the database lists it, a line for each
    /// file. The files left over are not among them: the account names
    /// them, with why.
    #[must_use]
    pub fn wrong(&self) -> Vec<String> {
        let listed = self.listed.iter().filter_map(|(file, beside)| {
            let wrong = beside.wrong()?;
            Some(format!("{}: {wrong}", file.name))
        });
        let unlisted = self.unlisted.iter();
        let unfinished = self.unfinished.iter();
        listed
            .chain(unlisted.map(|name| format!("{name}: {NOT_LISTED}")))
            .chain(unfinished.map(|name| format!("{name}: {UNFINISHED}")))
            .collect()
    }
}

/// The extra files of the sealed recording at `path`.
///
/// # Errors
///
/// The database cannot be read, a row names no extra file or not as it is,
/// or the database's folder cannot be listed.
pub fn files(path: &Path) -> Result<Files, LoadDbError> {
    let db = open(path)?;
    let start: Option<i64> = db.query_row("SELECT MIN(t) FROM line", [], |row| row.get(0))?;
    let rows: Vec<(String, String, Option<String>, i64, i64)> = db
        .prepare("SELECT name, kind, process, t, bytes FROM file ORDER BY name")?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    let folder = match path.parent() {
        Some(parent) if parent != Path::new("") => parent,
        Some(_) | None => Path::new("."),
    };
    let mut listed = Vec::with_capacity(rows.len());
    for (name, kind, process, t, bytes) in rows {
        let refuse = |why: &str| LoadDbError::Row {
            table: "file",
            row: name.clone(),
            why: why.to_owned(),
        };
        let extra = Extra::parse(&name).ok_or_else(|| refuse("the name is no extra file's"))?;
        if extra.kind() != kind || extra.process().map(|log| log.to_string()) != process {
            return Err(refuse("its kind or its process is not what its name says"));
        }
        let t = u64::try_from(t).map_err(|_negative| refuse("its time is negative"))?;
        let bytes = u64::try_from(bytes).map_err(|_negative| refuse("its size is negative"))?;
        let beside = match fs::metadata(folder.join(&name)) {
            Ok(now) if now.len() == bytes => Beside::AsListed,
            Ok(now) => Beside::Resized(now.len()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Beside::Missing,
            Err(error) => Beside::Unread(error),
        };
        let file = ListedFile {
            name,
            extra,
            t,
            bytes,
        };
        listed.push((file, beside));
    }
    let mut files = Files {
        listed,
        unlisted: Vec::new(),
        left_over: Vec::new(),
        unfinished: None,
        others: Vec::new(),
        start: start.and_then(|t| u64::try_from(t).ok()),
    };
    files
        .look_beside(folder, path)
        .map_err(|error| LoadDbError::Folder {
            path: folder.to_owned(),
            error,
        })?;
    Ok(files)
}

impl Files {
    /// Adds what lies in `folder` beside the database at `path` and is not
    /// listed, each as what it is.
    fn look_beside(&mut self, folder: &Path, path: &Path) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let name = PathBuf::from(entry?.file_name());
            let itself = Some(name.as_os_str()) == path.file_name();
            let name = name.display().to_string();
            if itself || self.listed.iter().any(|(file, _)| file.name == name) {
                continue;
            }
            match Entry::parse(&name) {
                None => self.others.push(name),
                Some(entry) if entry.is_sealed() => self.left_over.push(name),
                Some(Entry::Named(Named::Account | Named::Database)) => {}
                Some(Entry::Named(Named::Token)) => self.unfinished = Some(name),
                Some(
                    Entry::Extra(_)
                    | Entry::Segment(_)
                    | Entry::Store
                    | Entry::Named(Named::Markers | Named::DatabasePart | Named::Video),
                ) => self.unlisted.push(name),
            }
        }
        self.unlisted.sort();
        self.left_over.sort();
        self.others.sort();
        Ok(())
    }
}

/// Writes the extra files of the sealed recording at `path` into `out` in
/// words, a line for each, each saying when it is not as the database
/// lists it.
///
/// # Errors
///
/// As [`files`], or `out` cannot be written.
pub fn print_files(path: &Path, out: &mut dyn Write) -> Result<(), LoadDbError> {
    let text = files(path)?.to_string();
    out.write_all(text.as_bytes()).map_err(LoadDbError::Out)
}

impl std::fmt::Display for Files {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.listed.len() {
            0 => writeln!(f, "This recording has no extra files.")?,
            1 => writeln!(f, "This recording has 1 extra file, to share with it:")?,
            count => writeln!(
                f,
                "This recording has {count} extra files, to share with it:"
            )?,
        }
        for (file, beside) in &self.listed {
            write!(f, "{}: {}", file.name, file.extra.kind())?;
            if let Some(process) = file.extra.process() {
                write!(f, " of {process}")?;
            }
            if let Some(reason) = file.extra.dump().map(CrashDump::reason) {
                write!(f, ", reason {}", reason.word())?;
            }
            write!(f, ", {} bytes, ", file.bytes)?;
            match self.start.and_then(|start| file.t.checked_sub(start)) {
                Some(after) => write!(f, "made {} ms after the recording's start", after / 1_000)?,
                None => f.write_str("made before the recording's start")?,
            }
            match beside.wrong() {
                None => writeln!(f)?,
                Some(wrong) => writeln!(f, "; {wrong}")?,
            }
        }
        for name in &self.unlisted {
            writeln!(f, "{name}: {NOT_LISTED}")?;
        }
        for name in &self.left_over {
            writeln!(f, "{name}: {LEFT_OVER}")?;
        }
        if let Some(name) = &self.unfinished {
            writeln!(f, "{name}: {UNFINISHED}")?;
        }
        if !self.others.is_empty() {
            writeln!(
                f,
                "Also beside the database, and no part of a recording: {}",
                self.others.join(", ")
            )?;
        }
        Ok(())
    }
}
