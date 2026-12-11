//! What Core's shell starts from, shared by the live shell and the replay
//! of its recordings, so that the two cannot differ: the settings parsed
//! from the settings file's read, which Core's `Start` holds, and the
//! keyboard hook's start from the settings.

use std::io;
use std::path::Path;

use verbatim_config::{ConfigError, ConfigStore, Settings};
use verbatim_core_rewrite::features::gui::SHOW_GUI;
use verbatim_input::{DecisionConfig, Tables};
use verbatim_model::{GestureId, GestureParseError};

/// The manual-reset event the end-to-end harness made before the launch,
/// which Core sets once it is ready: read by Core's start, and named in
/// Core's recorded `ready` call, which the replay makes where the shell
/// does.
pub const READY_EVENT: &str = "VERBATIM_READY_EVENT";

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
