//! What Core's shell starts from, shared by the live shell and the replay
//! of its recordings, so that the two cannot differ: the settings file's
//! read, as it is recorded and parsed, and the keyboard hook's start from
//! the settings.

use std::io;
use std::path::Path;

use verbatim_config::{ConfigError, ConfigStore, Settings};
use verbatim_core_rewrite::features::gui::SHOW_GUI;
use verbatim_input::{DecisionConfig, Tables};
use verbatim_model::{GestureId, GestureParseError};
use verbatim_raw::raw::{Bytes, Raw};
use verbatim_raw::utf16::Utf16;

/// The settings file's read, raw, as Core records it: its bytes, or the
/// Win32 error code Windows gave, or the error's text where it has none.
#[must_use]
pub fn read_raw(read: &io::Result<Vec<u8>>) -> Raw {
    match read {
        Ok(bytes) => Raw::Bytes(Bytes(bytes.clone())),
        Err(error) => match error.raw_os_error() {
            Some(code) => Raw::Int(i64::from(code)),
            None => Raw::Str(Utf16::from(error.to_string().as_str())),
        },
    }
}

/// The settings file's read from its raw record, [`read_raw`]'s inverse.
///
/// # Errors
///
/// A raw value [`read_raw`] does not write, named.
pub fn read_of(raw: &Raw) -> Result<io::Result<Vec<u8>>, String> {
    match raw {
        Raw::Bytes(Bytes(bytes)) => Ok(Ok(bytes.clone())),
        Raw::Int(code) => i32::try_from(*code)
            .map(|code| Err(io::Error::from_raw_os_error(code)))
            .map_err(|error| format!("error code {code}: {error}")),
        Raw::Str(text) => Ok(Err(io::Error::other(text.lossy()))),
        Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => Err(format!("not a settings read: {raw:?}")),
    }
}

/// The settings `read` from the folder `root` holds: the defaults with the
/// error for a file that could not be read or parsed.
#[must_use]
pub fn settings_of(root: &Path, read: io::Result<Vec<u8>>) -> (Settings, Option<ConfigError>) {
    match ConfigStore::from_read(root, read) {
        Ok(store) => (store.settings().clone(), None),
        Err(error) => (Settings::default(), Some(error)),
    }
}

/// What the keyboard hook is started with, read from the settings at start.
#[derive(Debug)]
pub struct KeysStart {
    config: DecisionConfig,
    tables: Tables,
}

impl KeysStart {
    /// The hook as `settings` configure it: the Verbatim modifier keys,
    /// NVDA's two speech interrupt settings and the keyboard layout.
    ///
    /// # Errors
    ///
    /// The error of a gesture name that does not parse, a defect.
    pub fn new(settings: &Settings) -> Result<Self, GestureParseError> {
        let keyboard = &settings.keyboard;
        // The menu's gesture, which the hook swallows, is Core's command's.
        let menu = GestureId::parse(SHOW_GUI)?;
        Ok(Self {
            config: DecisionConfig {
                keys: settings.verbatim_keys,
                interrupt_for_characters: keyboard.speech_interrupt_for_characters,
                interrupt_for_enter: keyboard.speech_interrupt_for_enter,
                ..DecisionConfig::default()
            },
            tables: Tables::for_layout(keyboard.layout, menu),
        })
    }

    /// The decision machine's configuration and the gesture tables.
    #[must_use]
    pub fn into_parts(self) -> (DecisionConfig, Tables) {
        (self.config, self.tables)
    }
}
