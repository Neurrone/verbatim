//! `settings.toml` on the disk: what a read of it gives, its atomic write, and
//! the start's file work, which only the saver of Core's process does.
//!
//! Portions derive from NVDA (Copyright (C) NV Access Limited and
//! contributors, GPL 2 or later): the flushed temporary file renamed over the
//! target from `nvda/source/fileUtils.py` 20 to 43 (`FaultTolerantFile`), and
//! the bad file kept as a backup from `nvda/source/config/__init__.py` 545 to
//! 562, which Verbatim also does before any later save, while the bad file stands.

use std::fs;
use std::io::{self, Write as _};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};
use verbatim_log::Category;
use verbatim_recording::recorder::Recorder;
use verbatim_settings::dialog::{Notice, SaveFailure, SaveOutcome};
use verbatim_settings::{FileRead, Settings};
use verbatim_windows_calls::api::passed::SettingsApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

use crate::ConfigStore;

impl ConfigStore {
    /// The settings file in `root` as Core reads it once, before it has a recorder: its
    /// `process` line holds what this gives.
    #[must_use]
    pub fn first_read(root: &Path) -> verbatim_recording::start::FileRead<Vec<u8>> {
        verbatim_recording::start::FileRead::of(fs::read(root.join(Self::SETTINGS_FILE)))
    }
}

#[cfg(any(test, feature = "fixtures"))]
mod scripted;
#[cfg(any(test, feature = "fixtures"))]
pub use scripted::ScriptedDisk;

/// What Core's one read of `settings.toml` gave.
#[derive(Debug)]
pub enum Loaded {
    /// The file's settings, and what of it they do not hold.
    File(FileRead),
    /// There is no file.
    Missing,
    /// It is there and cannot be used.
    Unreadable(LoadError),
}

impl Loaded {
    /// What `read`, the settings file's bytes as a read of it in `root` gave
    /// them, or the read's error, comes to: the one place a file not found
    /// becomes [`Loaded::Missing`]. Bytes that are not UTF-8 are an unreadable
    /// file.
    #[must_use]
    pub fn of(root: &Path, read: io::Result<Vec<u8>>) -> Self {
        let path = root.join(ConfigStore::SETTINGS_FILE);
        let text = read.and_then(|bytes| {
            String::from_utf8(bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        });
        match text {
            Ok(text) => match toml::from_str(&text) {
                Ok(read) => Self::File(read),
                Err(error) => Self::Unreadable(LoadError::Parse(path, error)),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::Missing,
            Err(error) => Self::Unreadable(LoadError::Io(path, error)),
        }
    }

    /// What Core starts from of it: the file's settings, or the defaults, which the
    /// user is told of where they take the place of a file that is there.
    #[must_use]
    pub fn begins(&self) -> Begins {
        let (settings, notice) = match self {
            Self::File(read) => (read.settings.clone(), None),
            Self::Missing => (Settings::default(), None),
            Self::Unreadable(_) => (Settings::default(), Some(Notice::SettingsFileFailed)),
        };
        Begins { settings, notice }
    }
}

/// What Core starts from of its settings file: only [`Loaded::begins`] makes one, so
/// the settings and the notice are always of one read.
#[derive(Clone, Debug)]
pub struct Begins {
    settings: Settings,
    notice: Option<Notice>,
}

impl Begins {
    /// The settings to start with.
    #[must_use]
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The settings, and what the user is told of in a box once speech can say it.
    #[must_use]
    pub fn into_parts(self) -> (Settings, Option<Notice>) {
        (self.settings, self.notice)
    }
}

/// Why `settings.toml` could not be used, naming it. An `Io` is never of a file
/// not found, which is [`Loaded::Missing`].
#[derive(Debug)]
pub enum LoadError {
    /// Reading it failed.
    Io(PathBuf, io::Error),
    /// It is not valid TOML for its schema.
    Parse(PathBuf, toml::de::Error),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "config I/O error at {}: {error}", path.display()),
            Self::Parse(path, error) => {
                let (path, place) = (path.display(), place(error));
                write!(f, "config parse error in {path}: {place}")
            }
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, error) => Some(error),
            Self::Parse(_, error) => Some(error),
        }
    }
}

/// Where in its file `error` is: the first line `toml` writes of it, without
/// the rest, which quotes the file. A log's line holds it at the default
/// level.
pub(crate) fn place(error: &toml::de::Error) -> String {
    let said = error.to_string();
    let first = said.lines().next().unwrap_or_default();
    if first.starts_with("TOML parse error at line ") {
        first.to_owned()
    } else {
        "TOML parse error".to_owned()
    }
}

/// Why the settings were not written.
#[derive(Debug)]
pub enum SaveError {
    /// Writing this file failed.
    Io(PathBuf, io::Error),
    /// They are not TOML, a defect.
    Serialize(toml::ser::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "config I/O error at {}: {error}", path.display()),
            Self::Serialize(error) => write!(f, "config serialize error: {error}"),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, error) => Some(error),
            Self::Serialize(error) => Some(error),
        }
    }
}

/// The disk as the settings' writer uses it: the machine's own ([`settings_disk`]), or a test's
/// `ScriptedDisk`.
pub trait Disk: Send + 'static {
    /// A file being written, closed when dropped.
    type File;

    /// Makes the file at `path`, empty, in place of any there.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn create(&mut self, path: &Path) -> io::Result<Self::File>;

    /// Writes `contents` to `file`.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn write(&mut self, file: &mut Self::File, contents: &[u8]) -> io::Result<()>;

    /// Has the disk hold what was written to `file`.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn flush(&mut self, file: &mut Self::File) -> io::Result<()>;

    /// Renames `from` as `to`, in place of any file there.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()>;

    /// Makes the folder at `path`, and nothing where there is one.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn create_dir_all(&mut self, path: &Path) -> io::Result<()>;
}

#[cfg(not(any(test, feature = "fixtures")))]
use raw::RealDisk;

/// The machine's own disk, for a test or a tool that writes files with no recorder.
#[cfg(any(test, feature = "fixtures"))]
pub use raw::RealDisk;

mod raw {
    /// The machine's own disk.
    #[derive(Clone, Copy, Debug)]
    pub struct RealDisk;
}

impl Disk for RealDisk {
    type File = fs::File;

    fn create(&mut self, path: &Path) -> io::Result<fs::File> {
        fs::File::create(path)
    }

    fn write(&mut self, file: &mut fs::File, contents: &[u8]) -> io::Result<()> {
        file.write_all(contents)
    }

    fn flush(&mut self, file: &mut fs::File) -> io::Result<()> {
        file.sync_all()
    }

    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        // On Windows it replaces a file already there.
        fs::rename(from, to)
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }
}

/// The machine's own disk, each call on it written by `recorder`.
#[must_use]
pub fn settings_disk(recorder: &'static Recorder) -> impl Disk {
    RecordedDisk(recorder)
}

/// The machine's own disk, as [`settings_disk`] gives it.
struct RecordedDisk(&'static Recorder);

impl RecordedDisk {
    /// The recorded calls, on what is borrowed for `'a`.
    const fn calls<'a>(&self) -> Recorded<Raw<'a>> {
        Recorded::new(Raw(PhantomData), self.0)
    }
}

impl Disk for RecordedDisk {
    type File = Open;

    fn create(&mut self, path: &Path) -> io::Result<Open> {
        self.calls().create(Place(path))
    }

    fn write(&mut self, file: &mut Open, contents: &[u8]) -> io::Result<()> {
        self.calls().write(Contents(file, contents))
    }

    fn flush(&mut self, file: &mut Open) -> io::Result<()> {
        self.calls().flush(Flushed(file))
    }

    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.calls().rename(Place(from), Place(to))
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        self.calls().make_folder(Place(path))
    }
}

/// The live calls, on what is borrowed for `'a`.
struct Raw<'a>(PhantomData<&'a ()>);

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

/// A path, as a call takes it.
struct Place<'a>(&'a Path);

impl Told for Place<'_> {
    fn told(&self) -> serde_json::Value {
        self.0.to_string_lossy().into_owned().told()
    }
}

/// A file being written.
struct Open(fs::File);

/// A thread writes one at a time, which its creation's line names.
impl Told for Open {
    fn told(&self) -> serde_json::Value {
        ().told()
    }
}

/// What is written, and to what.
struct Contents<'a>(&'a mut Open, &'a [u8]);

/// How many bytes, since the settings are in the line of what the write came to.
impl Told for Contents<'_> {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "bytes": self.1.len() })
    }
}

/// A file to flush.
struct Flushed<'a>(&'a mut Open);

impl Told for Flushed<'_> {
    fn told(&self) -> serde_json::Value {
        self.0.told()
    }
}

impl<'a> SettingsApi for Raw<'a> {
    type Place = Place<'a>;
    type File = Open;
    type Contents = Contents<'a>;
    type Flushed = Flushed<'a>;

    fn create(&mut self, Place(path): Place<'a>) -> io::Result<Open> {
        RealDisk.create(path).map(Open)
    }

    fn write(&mut self, Contents(Open(file), bytes): Contents<'a>) -> io::Result<()> {
        RealDisk.write(file, bytes)
    }

    fn flush(&mut self, Flushed(Open(file)): Flushed<'a>) -> io::Result<()> {
        RealDisk.flush(file)
    }

    fn rename(&mut self, Place(from): Place<'a>, Place(to): Place<'a>) -> io::Result<()> {
        RealDisk.rename(from, to)
    }

    fn make_folder(&mut self, Place(path): Place<'a>) -> io::Result<()> {
        RealDisk.create_dir_all(path)
    }
}

/// Writes `settings` whole as the `settings.toml` in `root`, atomically,
/// whatever stands there: Core's saver writes by [`Standing::write`] instead.
///
/// # Errors
///
/// [`SaveError`]; the file there is then left whole.
pub fn save<D: Disk>(disk: &mut D, root: &Path, settings: &Settings) -> Result<(), SaveError> {
    let text = toml::to_string_pretty(settings).map_err(SaveError::Serialize)?;
    write_atomic(
        disk,
        &root.join(ConfigStore::SETTINGS_FILE),
        text.as_bytes(),
    )
    .map_err(|(path, error)| SaveError::Io(path, error))
}

/// Writes `contents` to `path` through a temporary file, flushed, closed and
/// renamed over it, so that a power loss leaves the old file or the new one.
/// A failure gives the file that failed with the error.
pub(crate) fn write_atomic<D: Disk>(
    disk: &mut D,
    path: &Path,
    contents: &[u8],
) -> Result<(), (PathBuf, io::Error)> {
    let mut temp = path.to_path_buf();
    temp.set_extension("toml.tmp");
    let written = disk.create(&temp).and_then(|mut file| {
        disk.write(&mut file, contents)?;
        disk.flush(&mut file)
    });
    written.map_err(|error| (temp.clone(), error))?;
    disk.rename(&temp, path)
        .map_err(|error| (path.to_path_buf(), error))
}

/// What stands as the settings file of a folder, as its one writer knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "it says what the next write must keep"]
pub enum Standing {
    /// Perhaps a file Verbatim never read: one it could not, which may be a good
    /// one another program held, or, where there was none, one that came since. A
    /// write moves what is there to the backup first.
    Unread,
    /// A file that Verbatim read or wrote, or none since it moved one to the
    /// backup: a write replaces what is there.
    Replaceable,
}

/// What a write of the settings file came to.
#[derive(Debug, Serialize)]
pub enum Written {
    /// The settings are written.
    Whole {
        /// The name of the backup, where a file never read was moved to it
        /// first.
        backup: Option<&'static str>,
    },
    /// They are not: the write failed.
    Failed {
        /// The name of the backup, where a file never read was moved to it
        /// first.
        backup: Option<&'static str>,
        /// Why.
        #[serde(serialize_with = "as_said")]
        error: SaveError,
    },
    /// Nothing is written: a file never read stands, and could not be moved to
    /// the backup, for this error.
    Unkept(#[serde(serialize_with = "as_said")] io::Error),
}

/// A write of the settings file, and what it came to.
#[derive(Debug, Serialize)]
pub struct Write {
    /// The whole file's settings.
    pub settings: Settings,
    /// What writing them came to.
    pub came_to: Written,
}

impl Write {
    /// What it came to for whoever waits for it: whether the file holds the settings
    /// now, and if not, why.
    #[must_use]
    pub fn outcome(&self) -> SaveOutcome {
        match &self.came_to {
            Written::Whole { .. } => SaveOutcome::Written,
            Written::Failed { error, .. } => SaveOutcome::Failed(match error {
                SaveError::Io(_, error) => failure(error),
                SaveError::Serialize(_) => SaveFailure::Other,
            }),
            Written::Unkept(error) => SaveOutcome::Failed(failure(error)),
        }
    }
}

/// Which of NVDA's two causes `error` is. Its first is Python's `PermissionError`,
/// which Python makes of these Windows errors: a denied access (5), a disk that is
/// write-protected or not ready (19 and 21) and a file another program holds (32 and
/// 33) among them. Rust's [`io::ErrorKind`] names fewer of them so.
fn failure(error: &io::Error) -> SaveFailure {
    match error.raw_os_error() {
        Some(5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167) => SaveFailure::Denied,
        Some(_) | None => SaveFailure::Other,
    }
}

/// An error as it says itself.
fn as_said<E: std::fmt::Display, S: Serializer>(error: &E, to: S) -> Result<S::Ok, S::Error> {
    to.collect_str(error)
}

/// A result whose error is as it says itself.
fn result_as_said<S: Serializer>(result: &io::Result<()>, to: S) -> Result<S::Ok, S::Error> {
    result.as_ref().map_err(ToString::to_string).serialize(to)
}

impl Standing {
    /// Writes `settings` whole as the settings file in `root`, once a file there
    /// that Verbatim never read is moved to the backup, in place of an older one.
    /// Where that fails, nothing is written, and the next write tries it again.
    /// What fails is logged. A file that comes in the moment between that move and
    /// the write is replaced, as is a change made by hand while Verbatim runs.
    pub fn write<D: Disk>(&mut self, disk: &mut D, root: &Path, settings: Settings) -> Write {
        let came_to = self.wrote(disk, root, &settings);
        Write { settings, came_to }
    }

    /// What [`Self::write`] comes to.
    fn wrote<D: Disk>(&mut self, disk: &mut D, root: &Path, settings: &Settings) -> Written {
        let backup = match self {
            Self::Replaceable => None,
            Self::Unread => match back_up(disk, root) {
                Ok(true) => {
                    *self = Self::Replaceable;
                    Some(ConfigStore::BACKUP_FILE)
                }
                // One may still come before this writes.
                Ok(false) => None,
                Err(error) => return Written::Unkept(error),
            },
        };
        match save(disk, root, settings) {
            Ok(()) => {
                *self = Self::Replaceable;
                Written::Whole { backup }
            }
            Err(error) => {
                verbatim_log::warning!(
                    Category::Processes,
                    %error, "the settings could not be saved"
                );
                Written::Failed { backup, error }
            }
        }
    }
}

/// What the start's file work came to.
#[derive(Debug, Serialize)]
pub struct FirstAct {
    /// The defaults' write, none where the file loaded and nothing was to do.
    pub defaults: Option<Write>,
    /// The themes folder, there already or made.
    #[serde(serialize_with = "result_as_said")]
    pub themes: io::Result<()>,
}

/// The start's file work in `root`, where Core's read of the settings file
/// gave `loaded`: a missing file is written with the defaults, so that a user
/// can find and edit it, and so is one that could not be used, any file there
/// kept first ([`Standing::write`]); and the themes folder is made. What fails
/// is logged. It gives what stands after it, for the writes to come.
pub fn first_act<D: Disk>(disk: &mut D, root: &Path, loaded: &Loaded) -> (Standing, FirstAct) {
    let (mut standing, writes) = match loaded {
        Loaded::File(_) => (Standing::Replaceable, false),
        Loaded::Missing | Loaded::Unreadable(_) => (Standing::Unread, true),
    };
    let defaults = writes.then(|| standing.write(disk, root, Settings::default()));
    let themes = disk.create_dir_all(&root.join(ConfigStore::THEMES_DIR));
    if let Err(error) = &themes {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the themes folder could not be made"
        );
    }
    (standing, FirstAct { defaults, themes })
}

/// Moves the settings file of `root` to its backup, in place of an older one,
/// and says whether there was one to move.
fn back_up<D: Disk>(disk: &mut D, root: &Path) -> io::Result<bool> {
    let backup = root.join(ConfigStore::BACKUP_FILE);
    match disk.rename(&root.join(ConfigStore::SETTINGS_FILE), &backup) {
        Ok(()) => {
            verbatim_log::warning!(
                Category::Processes,
                backup = %backup.display(),
                "the settings file, which was not read, is kept as its backup"
            );
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => {
            verbatim_log::warning!(
                Category::Processes,
                backup = %backup.display(),
                %error, "the settings file, which was not read, could not be kept as its backup, so the settings are not saved over it"
            );
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests;
