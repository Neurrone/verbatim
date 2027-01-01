//! What a read of the settings file gives.

use serde::Deserialize;

use crate::{Settings, Written};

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
