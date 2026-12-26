//! `settings.toml` on the disk: what a read of it gives, its atomic write, and
//! the start's file work, which only the saver of Core's process does.
//!
//! Portions derive from NVDA (Copyright (C) NV Access Limited and
//! contributors, GPL 2 or later): the flushed temporary file renamed over the
//! target from `nvda/source/fileUtils.py` 20 to 43 (`FaultTolerantFile`), and
//! the bad file kept as a backup from `nvda/source/config/__init__.py` 545 to
//! 562.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use verbatim_log::Category;
use verbatim_settings::Settings;

use crate::ConfigStore;

#[cfg(any(test, feature = "fixtures"))]
pub mod scripted;

/// What Core's one read of `settings.toml` gave.
#[derive(Debug)]
pub enum Loaded {
    /// The file's settings.
    File(Settings),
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
                Ok(settings) => Self::File(settings),
                Err(error) => Self::Unreadable(LoadError::Parse(path, error)),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::Missing,
            Err(error) => Self::Unreadable(LoadError::Io(path, error)),
        }
    }

    /// The settings to start with: the file's, or the defaults.
    #[must_use]
    pub fn settings(&self) -> Settings {
        match self {
            Self::File(settings) => settings.clone(),
            Self::Missing | Self::Unreadable(_) => Settings::default(),
        }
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

/// The disk as the settings' writer uses it: [`RealDisk`], or a test's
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

    /// Removes the file at `path`.
    ///
    /// # Errors
    ///
    /// The disk's, a file not found among them.
    fn remove(&mut self, path: &Path) -> io::Result<()>;

    /// Makes the folder at `path`, and nothing where there is one.
    ///
    /// # Errors
    ///
    /// The disk's.
    fn create_dir_all(&mut self, path: &Path) -> io::Result<()>;
}

/// The machine's own disk.
#[derive(Clone, Copy, Debug)]
pub struct RealDisk;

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

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }
}

/// Writes `settings` whole as the `settings.toml` in `root`, atomically.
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

/// The start's file work in `root`, where Core's read of the settings file
/// gave `loaded`: a missing file is written with the defaults, so that a user
/// can find and edit it; one that could not be used is kept as the backup, in
/// place of an older one, and the defaults written only if it was; and the
/// themes folder is made. What fails is logged, and stops nothing after it but
/// the defaults' write.
pub fn first_act<D: Disk>(disk: &mut D, root: &Path, loaded: &Loaded) {
    let defaults = match loaded {
        Loaded::File(_) => false,
        Loaded::Missing => true,
        Loaded::Unreadable(_) => back_up(disk, root),
    };
    if defaults && let Err(error) = save(disk, root, &Settings::default()) {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the default settings could not be written"
        );
    }
    if let Err(error) = disk.create_dir_all(&root.join(ConfigStore::THEMES_DIR)) {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the themes folder could not be made"
        );
    }
}

/// Keeps the settings file of `root` as its backup, in place of an older one,
/// and says whether it did.
fn back_up<D: Disk>(disk: &mut D, root: &Path) -> bool {
    let backup = root.join(ConfigStore::BACKUP_FILE);
    let removed = match disk.remove(&backup) {
        // No older one.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    };
    let kept = removed.and_then(|()| disk.rename(&root.join(ConfigStore::SETTINGS_FILE), &backup));
    match kept {
        Ok(()) => {
            verbatim_log::warning!(
                Category::Processes,
                backup = %backup.display(),
                "the settings file that could not be read is kept as its backup"
            );
            true
        }
        Err(error) => {
            verbatim_log::warning!(
                Category::Processes,
                backup = %backup.display(),
                %error, "the settings file that could not be read could not be kept as its backup, and stays until the first save"
            );
            false
        }
    }
}

#[cfg(test)]
mod tests;
