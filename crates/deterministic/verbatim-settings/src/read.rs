//! What a read of the settings file gives, and the text a save writes.

use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::dialog::Notice;
use crate::{Settings, Written};

/// File name of the settings file next to the executable.
pub const SETTINGS_FILE: &str = "settings.toml";

/// The settings of a file, and what of it they do not hold, for a warning.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(from = "Written")]
pub struct FileRead {
    /// Its settings.
    pub settings: Settings,
    /// Whether it turns every Verbatim key off, for which the settings have the
    /// keyboard layout's default: no command could be given.
    pub no_verbatim_key: bool,
}

/// Settings with nothing to warn of beside them.
impl From<Settings> for FileRead {
    fn from(settings: Settings) -> Self {
        Self {
            settings,
            no_verbatim_key: false,
        }
    }
}

impl From<Written> for FileRead {
    fn from(file: Written) -> Self {
        let (keys, no_verbatim_key) = file.verbatim_keys.read(file.keyboard.layout);
        Self {
            settings: file.with(keys),
            no_verbatim_key,
        }
    }
}

impl From<Written> for Settings {
    fn from(file: Written) -> Self {
        FileRead::from(file).settings
    }
}

impl Settings {
    /// The whole file's text, as a save writes it.
    ///
    /// # Errors
    ///
    /// They are not TOML, a defect.
    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }
}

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
        let path = root.join(SETTINGS_FILE);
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
#[must_use]
pub fn place(error: &toml::de::Error) -> String {
    let said = error.to_string();
    let first = said.lines().next().unwrap_or_default();
    if first.starts_with("TOML parse error at line ") {
        first.to_owned()
    } else {
        "TOML parse error".to_owned()
    }
}

#[cfg(test)]
mod tests;
