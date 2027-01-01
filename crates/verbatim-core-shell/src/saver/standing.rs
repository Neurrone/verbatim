//! The settings file's writes: what stands as the file ([`Standing`]), each save, and
//! the start's file work ([`first_act`]).
//!
//! The start's keeps a file that could not be used as `settings.toml.corrupted.bak` and
//! writes the defaults only once it is kept, as NVDA does; it writes them for a missing
//! file, and never touches one that loaded.
//!
//! Portions derive from NVDA (Copyright (C) NV Access Limited and
//! contributors, GPL 2 or later): the bad file kept as a backup from
//! `nvda/source/config/__init__.py` 545 to 562, which Verbatim also does before any
//! later save, while the bad file stands.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};
use verbatim_log::Category;
use verbatim_recording::replacing::{Disk, replace};
use verbatim_settings::dialog::{SaveFailure, SaveOutcome};
use verbatim_settings::{Loaded, SETTINGS_FILE, Settings};
use verbatim_themes::THEMES_DIR;

/// File name of the copy kept of a settings file that could not be loaded.
pub(super) const BACKUP_FILE: &str = "settings.toml.corrupted.bak";

/// Why the settings were not written.
#[derive(Debug)]
pub(super) enum SaveError {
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

/// Writes `settings` whole as the `settings.toml` in `root`, atomically,
/// whatever stands there.
///
/// # Errors
///
/// [`SaveError`]; the file there is then left whole.
pub(super) fn save<D: Disk>(
    disk: &mut D,
    root: &Path,
    settings: &Settings,
) -> Result<(), SaveError> {
    let text = settings.to_toml().map_err(SaveError::Serialize)?;
    replace(disk, &root.join(SETTINGS_FILE), text.as_bytes())
        .map_err(|(path, error)| SaveError::Io(path, error))
}

/// What stands as the settings file of a folder, as its one writer knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "it says what the next write must keep"]
pub(super) enum Standing {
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
pub(super) enum Written {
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
pub(super) struct Write {
    /// The whole file's settings.
    settings: Settings,
    /// What writing them came to.
    came_to: Written,
}

impl Write {
    /// What it came to for whoever waits for it: whether the file holds the settings
    /// now, and if not, why.
    #[must_use]
    pub(super) fn outcome(&self) -> SaveOutcome {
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
    pub(super) fn write<D: Disk>(
        &mut self,
        disk: &mut D,
        root: &Path,
        settings: Settings,
    ) -> Write {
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
                    Some(BACKUP_FILE)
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
pub(super) struct FirstAct {
    /// The defaults' write, none where the file loaded and nothing was to do.
    defaults: Option<Write>,
    /// The themes folder, there already or made.
    #[serde(serialize_with = "result_as_said")]
    themes: io::Result<()>,
}

/// The start's file work in `root`, where Core's read of the settings file
/// gave `loaded`: a missing file is written with the defaults, so that a user
/// can find and edit it, and so is one that could not be used, any file there
/// kept first ([`Standing::write`]); and the themes folder is made. What fails
/// is logged. It gives what stands after it, for the writes to come.
pub(super) fn first_act<D: Disk>(
    disk: &mut D,
    root: &Path,
    loaded: &Loaded,
) -> (Standing, FirstAct) {
    let (mut standing, writes) = match loaded {
        Loaded::File(_) => (Standing::Replaceable, false),
        Loaded::Missing | Loaded::Unreadable(_) => (Standing::Unread, true),
    };
    let defaults = writes.then(|| standing.write(disk, root, Settings::default()));
    let themes = disk.create_dir_all(&root.join(THEMES_DIR));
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
    let backup = root.join(BACKUP_FILE);
    match disk.rename(&root.join(SETTINGS_FILE), &backup) {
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
