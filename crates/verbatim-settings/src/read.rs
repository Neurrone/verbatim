//! What a read of the settings file gives.

use serde::Deserialize;
use verbatim_log::LevelSetting;
use verbatim_model::ReaderSettings;

use crate::keys::WrittenKeys;
use crate::{
    AudioConfig, GeneralConfig, KeyboardConfig, Settings, SpeechConfig, ThemeConfig, UiaConfig,
};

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

/// [`Settings`] as the file writes them, each field as it is there, apart from
/// the Verbatim keys, which are read by the file's keyboard layout.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Written {
    locale: Option<String>,
    log_level: LevelSetting,
    windows_crash_dumps: bool,
    general: GeneralConfig,
    verbatim_keys: WrittenKeys,
    keyboard: KeyboardConfig,
    uia: UiaConfig,
    speech: SpeechConfig,
    audio: AudioConfig,
    reader: ReaderSettings,
    theme: ThemeConfig,
}

impl From<Written> for FileRead {
    fn from(file: Written) -> Self {
        let (verbatim_keys, no_verbatim_key) = file.verbatim_keys.read(file.keyboard.layout);
        Self {
            settings: Settings {
                locale: file.locale,
                log_level: file.log_level,
                windows_crash_dumps: file.windows_crash_dumps,
                general: file.general,
                verbatim_keys,
                keyboard: file.keyboard,
                uia: file.uia,
                speech: file.speech,
                audio: file.audio,
                reader: file.reader,
                theme: file.theme,
            },
            no_verbatim_key,
        }
    }
}

impl From<Written> for Settings {
    fn from(file: Written) -> Self {
        FileRead::from(file).settings
    }
}
