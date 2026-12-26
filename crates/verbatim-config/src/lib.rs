//! Configuration.
//!
//! Verbatim is portable: everything lives next to `verbatim.exe`.
//! `settings.toml` is the configuration: the Verbatim modifier keys, the
//! locale, logging, and the speech, reader and theme sections.
//! Configuration profiles are milestone M8.3's. The crate root also holds
//! the theme types, and [`themes`] the theme files.
//!
//! Writes are atomic: a temporary file, then a rename over the target.
//!
//! Tier: vocabulary. It has no thread: `ConfigStore::load` is the startup load and the file's format only, and the app's saver thread writes the file whole, each section handed to it by the one thread that owns it. Start reading at `Settings`, then `theme.rs` and `themes.rs`.
//!
//! - A file that fails to load is an error from `load`, never defaults that look valid; the app keeps it as `settings.toml.corrupted.bak` and starts on the defaults, as NVDA does.
//! - `ensure_files_exist` creates what is missing and never touches an existing file; a field added to the schema later reads as its default until the file is saved.
//! - An installed theme's id has one source, its directory's name; a package's id is its manifest's, which `export_theme` writes from the directory's name.
//! - A theme stores only where it differs from the built-in default, which cannot be changed; what loading a theme finds wrong is listed as `ThemeProblem`s, never refused, and an indication whose sound is unavailable is spoken instead.
//! - `import_theme` takes only the manifest and WAV files with plain names, within fixed limits, unpacks into a staging directory beside the themes and renames it into place, so a failure installs nothing.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
pub use verbatim_log::{Level, LevelSetting};
pub use verbatim_model::{KeyboardLayout, ReaderSettings, SayAllUnit, TypingEcho, VerbatimKeys};
use verbatim_windows_calls::api::FilesApi;

mod files;
mod package;
mod theme;
pub mod themes;

pub use theme::{
    DEFAULT_GAIN, Indication, IndicationCategory, IndicationSetting, MAX_GAIN, Presentation,
    ReportedDetails, SoundSource, SoundVolume, Theme, ThemeOptions, ThemeProblem, Tone, VoiceStyle,
    is_plain_file_name, sound_gain,
};

/// Keyboard configuration within `settings.toml`. Exposed only in the file;
/// a GUI choice arrives with M8.1's gesture-remapping work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardConfig {
    /// The active gesture-binding layout.
    pub layout: KeyboardLayout,
    /// NVDA's "Speech interrupt for typed characters", on by default: a
    /// typed character cuts speech off and Shift pauses it. Off, typing
    /// leaves speech alone and Shift no longer pauses it
    /// (`nvda/source/keyboardHandler.py` 719 to 738,
    /// `_get_speechEffectWhenExecuted`).
    pub speech_interrupt_for_characters: bool,
    /// NVDA's "Speech interrupt for Enter key", on by default: Enter cuts
    /// speech off. Off, Enter leaves speech alone.
    pub speech_interrupt_for_enter: bool,
}

impl Default for KeyboardConfig {
    fn default() -> Self {
        Self {
            layout: KeyboardLayout::Desktop,
            speech_interrupt_for_characters: true,
            speech_interrupt_for_enter: true,
        }
    }
}

/// UIA configuration within `settings.toml`, for developers: the defaults
/// are what Verbatim should do, and a setting here is for diagnosing a
/// provider or measuring. Read at startup
/// and handed to each outpost as it is spawned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiaConfig {
    /// Whether outposts read a UIA focus's ancestors with a remote
    /// operation, one round trip run inside the application's provider,
    /// where the provider supports one (`verbatim-uia-rops`). On by
    /// default; off forces the classic walk, one round trip per ancestor,
    /// for diagnosing a provider and for before-and-after measurements.
    pub remote_operations: bool,
}

impl Default for UiaConfig {
    fn default() -> Self {
        Self {
            remote_operations: true,
        }
    }
}

/// The speech rate the E2E suite runs at, on every synthesizer's shared
/// `0..=100` numeric scale: the fastest, so a run takes as little time as
/// possible, and NVDA's in its reference runs (`verbatim-e2e`'s
/// `nvda/nvda.ini`), since whether a held key cuts off what is being said
/// depends on the rate. Applied by [`Settings::for_e2e`] to every run.
pub const E2E_RATE: i64 = 100;

impl Settings {
    /// The fixed configuration the E2E suite launches Verbatim with
    /// (`verbatim-e2e`'s `Scenario::launch`): [`Settings::default`] with the
    /// speech synthesizer overridden to `synth_id` and that synthesizer's
    /// `rate` set to [`E2E_RATE`]. A run's configuration is always these
    /// fixed values, never whatever a previous run or a developer's own
    /// `settings.toml` happened to leave behind, so no run loads an existing
    /// file and changes it: each builds this and writes it fresh.
    /// `windows_crash_dumps` keeps its default, off, so that a fast fail in a
    /// run ends as a user's does; a scenario may turn it on (Claude,
    /// 2026-12-21).
    #[must_use]
    pub fn for_e2e(synth_id: &str) -> Self {
        let mut settings = Self::default();
        settings.speech.synthesizer = Some(synth_id.to_owned());
        settings.speech.synth_settings.insert(
            synth_id.to_owned(),
            BTreeMap::from([("rate".to_owned(), ConfigValue::Integer(E2E_RATE))]),
        );
        settings
    }
}

/// One persisted setting value; the TOML-facing analog of the speech
/// crate's setting values (an integer for sliders, a string for choices, a
/// boolean for toggles).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConfigValue {
    /// A toggle value.
    Flag(bool),
    /// A slider value.
    Integer(i64),
    /// A choice's selected option id.
    Text(String),
}

/// Speech configuration within the base or a profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechConfig {
    /// Active synthesizer id, such as `onecore`.
    pub synthesizer: Option<String>,
    /// NVDA's "Attempt to cancel speech for expired focus events", on by
    /// default: a focus's announcement is dropped once the focus has left it.
    /// Off, only what stops all speech cuts it, a key or a change of window
    /// (`nvda/source/speech/manager.py` 34 to 36,
    /// `_shouldCancelExpiredFocusEvents`).
    pub drop_stale_focus_speech: bool,
    /// Per-synthesizer setting values, keyed by synthesizer id and then by
    /// setting id, so switching synths never loses the other synth's values.
    pub synth_settings: BTreeMap<String, BTreeMap<String, ConfigValue>>,
}

impl Default for SpeechConfig {
    fn default() -> Self {
        Self {
            synthesizer: None,
            drop_stale_focus_speech: true,
            synth_settings: BTreeMap::new(),
        }
    }
}

/// The theme in use and the settings that go with it, the `[theme]`
/// section of `settings.toml`:
/// the id of a theme in the `themes` folder, or
/// `default` for the built-in default theme, plus the sound volume and the
/// say-all and learning checkboxes, which are ordinary settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    /// The theme's id.
    pub id: String,
    /// Sound volume, say-all sounds, and speaking sounded indications.
    #[serde(flatten)]
    pub options: ThemeOptions,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            id: Theme::DEFAULT_ID.to_owned(),
            options: ThemeOptions::default(),
        }
    }
}

/// The contents of `settings.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Requested UI and speech language, a BCP 47 tag such as `de`; `None`
    /// is embedded English.
    pub locale: Option<String>,
    /// How much is logged, a [`Level`](verbatim_log::Level)'s name.
    pub log_level: LevelSetting,
    /// Whether Windows keeps its own crash dumps of Core and its readers
    /// (`LocalDumps`, where the machine is set to keep any), off by default:
    /// with it, Windows Error Reporting holds each that fails fast for
    /// seconds before Verbatim can replace it. Read by Core alone, as
    /// Verbatim starts, and handed to each reader on its command line.
    pub windows_crash_dumps: bool,
    /// The Verbatim modifier keys.
    pub verbatim_keys: VerbatimKeys,
    /// The active keyboard layout.
    pub keyboard: KeyboardConfig,
    /// Developer settings for the UIA client.
    pub uia: UiaConfig,
    /// The speech configuration.
    pub speech: SpeechConfig,
    /// The reader settings the reducer reads, the `[reader]` section:
    /// typing echo, whether the review cursor follows the caret, say-all's
    /// reading unit, keeping the display on during say-all, and the
    /// Terminal settings (speaking passwords, reporting new output, and the
    /// flood policy's two limits), each with NVDA's default where NVDA has
    /// the setting ([`ReaderSettings`]).
    pub reader: ReaderSettings,
    /// The theme and the settings that go with it.
    pub theme: ThemeConfig,
}

/// Error from loading or saving configuration.
#[derive(Debug)]
pub enum ConfigError {
    /// Reading or writing a file failed.
    Io(PathBuf, io::Error),
    /// A file exists but is not valid TOML for its schema.
    Parse(PathBuf, toml::de::Error),
    /// Serializing settings to TOML failed.
    Serialize(toml::ser::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "config I/O error at {}: {error}", path.display()),
            Self::Parse(path, error) => {
                write!(
                    f,
                    "config parse error in {}: {}",
                    path.display(),
                    place(error)
                )
            }
            Self::Serialize(error) => write!(f, "config serialize error: {error}"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, error) => Some(error),
            Self::Parse(_, error) => Some(error),
            Self::Serialize(error) => Some(error),
        }
    }
}

/// Where in its file `error` is: the first line `toml` writes of it, without
/// the rest, which quotes the file. A log's line holds it at the default
/// level.
fn place(error: &toml::de::Error) -> String {
    let said = error.to_string();
    let first = said.lines().next().unwrap_or_default();
    if first.starts_with("TOML parse error at line ") {
        first.to_owned()
    } else {
        "TOML parse error".to_owned()
    }
}

/// Loads, holds, and saves `settings.toml`.
#[derive(Clone, Debug)]
pub struct ConfigStore {
    root: PathBuf,
    settings: Settings,
}

impl ConfigStore {
    /// File name of the settings file next to the executable.
    pub const SETTINGS_FILE: &'static str = "settings.toml";
    /// Folder name of the user's themes folder next to the executable: one
    /// directory per theme, named by its id ([`themes`]).
    pub const THEMES_DIR: &'static str = "themes";
    /// Folder name of the shared sounds next to the executable, which the
    /// built-in default theme plays and any theme may name.
    pub const SOUNDS_DIR: &'static str = "sounds";

    /// Loads configuration rooted at `root` (the folder containing
    /// `verbatim.exe`). A missing settings file loads as defaults; it is
    /// created by [`ensure_files_exist`](Self::ensure_files_exist), not by
    /// load.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Io`] for an unreadable file and
    /// [`ConfigError::Parse`] for a file that exists but does not parse; a
    /// corrupt config is surfaced, never silently replaced.
    pub fn load<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        root: &Path,
    ) -> Result<Self, ConfigError> {
        let path = root.join(Self::SETTINGS_FILE);
        let settings = match files::text(files, &path) {
            Ok(text) => settings_of(&path, text.as_deref())?,
            Err(error) => return Err(ConfigError::Io(path, error)),
        };
        Ok(Self {
            root: root.to_path_buf(),
            settings,
        })
    }

    /// Configuration rooted at `root`, as [`load`](Self::load) gives it,
    /// from `read`, the settings file's bytes as a read of it gave them,
    /// or the read's error, so that a caller can keep what was read.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load), with bytes that are not UTF-8 an
    /// unreadable file, as a read of its text finds it.
    pub fn from_read(root: &Path, read: io::Result<Vec<u8>>) -> Result<Self, ConfigError> {
        let path = root.join(Self::SETTINGS_FILE);
        let text = read.and_then(|bytes| {
            String::from_utf8(bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        });
        let settings = match text {
            Ok(text) => settings_of(&path, Some(&text))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(error) => return Err(ConfigError::Io(path, error)),
        };
        Ok(Self {
            root: root.to_path_buf(),
            settings,
        })
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Mutable access to the settings; call [`save_settings`](Self::save_settings)
    /// to persist.
    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    /// The user's themes folder.
    #[must_use]
    pub fn themes_dir(&self) -> PathBuf {
        self.root.join(Self::THEMES_DIR)
    }

    /// The shared sounds folder.
    #[must_use]
    pub fn sounds_dir(&self) -> PathBuf {
        self.root.join(Self::SOUNDS_DIR)
    }

    /// Writes any missing pieces of the on-disk layout with current values —
    /// `settings.toml` and an empty `themes` folder — so users
    /// can find and edit them without first changing a setting through the
    /// GUI.
    /// Existing files, including corrupt ones, are never touched.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Io`] when writing fails.
    pub fn ensure_files_exist<F: FilesApi<Blob: AsRef<[u8]>>>(
        &self,
        files: &mut F,
    ) -> Result<(), ConfigError> {
        // One that cannot be read is there.
        let settings = self.root.join(Self::SETTINGS_FILE);
        if matches!(files::read(files, &settings), Ok(None)) {
            self.save_settings()?;
        }

        let themes_dir = self.themes_dir();
        fs::create_dir_all(&themes_dir).map_err(|error| ConfigError::Io(themes_dir, error))?;
        Ok(())
    }

    /// Persists `settings.toml` atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Io`] when writing fails.
    pub fn save_settings(&self) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(&self.settings).map_err(ConfigError::Serialize)?;
        write_atomic(&self.root.join(Self::SETTINGS_FILE), text.as_bytes())
            .map_err(|(path, error)| ConfigError::Io(path, error))
    }

    /// Builds a store from `settings` directly, without reading whatever
    /// file (if any) already sits at `root` — the counterpart to
    /// [`load`](Self::load) for callers that need a fixed, deterministic
    /// configuration rather than picking up and mutating existing state
    /// (see [`Settings::for_e2e`]). Call [`save_settings`](Self::save_settings)
    /// afterward to persist it.
    #[must_use]
    pub fn from_settings(root: &Path, settings: Settings) -> Self {
        Self {
            root: root.to_path_buf(),
            settings,
        }
    }
}

/// The settings of the file at `path` that holds `text`, or the defaults when
/// there is no such file.
fn settings_of(path: &Path, text: Option<&str>) -> Result<Settings, ConfigError> {
    text.map_or_else(
        || Ok(Settings::default()),
        |text| toml::from_str(text).map_err(|error| ConfigError::Parse(path.to_path_buf(), error)),
    )
}

/// Writes `contents` to `path` through a temporary file renamed over it.
/// A failure gives the file that failed with the error.
fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), (PathBuf, io::Error)> {
    let mut temp = path.to_path_buf();
    temp.set_extension("toml.tmp");
    fs::write(&temp, contents).map_err(|error| (temp.clone(), error))?;
    // On Windows, std::fs::rename replaces an existing destination.
    fs::rename(&temp, path).map_err(|error| (path.to_path_buf(), error))
}

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;
    use verbatim_recording::files::Disk;

    fn temp_root(name: &str) -> TempFolder {
        TempFolder::new(&format!("config-{name}"))
    }

    #[test]
    fn missing_files_load_as_defaults() {
        let root = temp_root("defaults");
        let store = ConfigStore::load(&mut Disk, &root).expect("loads");
        assert_eq!(store.settings(), &Settings::default());
    }

    /// Every section survives a save and a reload, and the file names a
    /// value as its documented word.
    #[test]
    fn save_and_reload_round_trips() {
        let root = temp_root("roundtrip");
        let mut store = ConfigStore::load(&mut Disk, &root).expect("loads");
        let settings = store.settings_mut();
        settings.locale = Some("de".into());
        settings.windows_crash_dumps = true;
        settings.verbatim_keys.numpad_insert = false;
        settings.keyboard.layout = KeyboardLayout::Laptop;
        settings.keyboard.speech_interrupt_for_enter = false;
        settings.speech.synthesizer = Some("onecore".into());
        settings.speech.drop_stale_focus_speech = false;
        settings.speech.synth_settings.insert(
            "onecore".into(),
            BTreeMap::from([
                ("rate".into(), ConfigValue::Integer(60)),
                ("voice".into(), ConfigValue::Text("Microsoft David".into())),
                ("rate-boost".into(), ConfigValue::Flag(true)),
            ]),
        );
        settings.reader.speak_typed_words = TypingEcho::EditControls;
        settings.reader.say_all_unit = SayAllUnit::Line;
        settings.reader.follow_caret = false;
        settings.theme.id = "calm".to_owned();
        settings.theme.options.sounds_during_say_all = false;
        store.save_settings().expect("saves settings");

        let text =
            fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE)).expect("reads the file");
        let file: toml::Table = text.parse().expect("the file is TOML");
        assert_eq!(
            file["reader"]["speak_typed_words"],
            toml::Value::String("edit_controls".to_owned()),
            "{text}"
        );
        assert_eq!(
            ConfigStore::load(&mut Disk, &root)
                .expect("reloads")
                .settings(),
            store.settings()
        );
    }

    /// A level is stored by its name, one that names none survives a save
    /// for Core to warn of, and a file holding the old `log_filter` loads
    /// as one without it, the key gone at the next save.
    #[test]
    fn the_log_level_is_read_by_name_and_an_old_filter_is_ignored() {
        let root = temp_root("log-level");
        let file = root.join(ConfigStore::SETTINGS_FILE);
        for (text, setting, kept) in [
            (
                "log_level = \"input_output\"\n",
                LevelSetting::Known(Level::InputOutput),
                "input_output",
            ),
            (
                "log_level = \"loud\"\n",
                LevelSetting::Unknown("loud".to_owned()),
                "loud",
            ),
            (
                "log_filter = \"verbatim=trace\"\n",
                LevelSetting::Known(Level::Info),
                "info",
            ),
        ] {
            fs::write(&file, text).expect("writes");
            let store = ConfigStore::load(&mut Disk, &root).expect("loads");
            assert_eq!(store.settings().log_level, setting, "{text}");
            store.save_settings().expect("saves settings");
            let saved = fs::read_to_string(&file).expect("reads the file");
            let saved: toml::Table = saved.parse().expect("the file is TOML");
            assert_eq!(saved["log_level"], toml::Value::String(kept.to_owned()));
            assert!(!saved.contains_key("log_filter"), "{saved}");
        }
    }

    #[test]
    fn ensure_files_exist_creates_missing_pieces_and_leaves_existing_ones() {
        let root = temp_root("ensure");
        let store = ConfigStore::load(&mut Disk, &root).expect("loads");
        store.ensure_files_exist(&mut Disk).expect("creates files");
        assert!(root.join(ConfigStore::SETTINGS_FILE).is_file());

        assert!(root.join(ConfigStore::THEMES_DIR).is_dir());

        // A hand-edited file survives the next startup's ensure call.
        fs::write(
            root.join(ConfigStore::SETTINGS_FILE),
            "[verbatim_keys]\ncaps_lock = false\ninsert = false\nnumpad_insert = true\n",
        )
        .expect("hand edit");
        let store = ConfigStore::load(&mut Disk, &root).expect("reloads");
        store.ensure_files_exist(&mut Disk).expect("no-op");
        assert!(!store.settings().verbatim_keys.caps_lock);
        assert!(!store.settings().verbatim_keys.insert);
        assert!(store.settings().verbatim_keys.numpad_insert);
    }

    #[test]
    fn corrupt_config_is_an_error_not_a_default() {
        let root = temp_root("corrupt");
        fs::write(root.join(ConfigStore::SETTINGS_FILE), "not = [valid").expect("write");
        assert_eq!(
            (ConfigStore::load(&mut Disk, &root))
                .err()
                .map(|error| error.to_string()),
            Some(format!(
                "config parse error in {}: TOML parse error at line 1, column 13",
                root.join(ConfigStore::SETTINGS_FILE).display()
            ))
        );
    }

    #[test]
    fn uia_remote_operations_default_on_and_a_file_can_turn_them_off() {
        assert!(Settings::default().uia.remote_operations);
        let settings: Settings =
            toml::from_str("[uia]\nremote_operations = false\n").expect("parses");
        assert!(!settings.uia.remote_operations);
    }

    /// Off unless a file turns it on, and a value that is neither is an
    /// error, not the default.
    #[test]
    fn windows_crash_dumps_are_off_until_a_file_turns_them_on() {
        assert!(!Settings::default().windows_crash_dumps);
        let settings: Settings = toml::from_str("windows_crash_dumps = true\n").expect("parses");
        assert!(settings.windows_crash_dumps);
        assert!(toml::from_str::<Settings>("windows_crash_dumps = \"on\"\n").is_err());
    }

    #[test]
    fn typing_and_reading_settings_default_to_nvdas() {
        let settings = Settings::default();
        assert!(settings.keyboard.speech_interrupt_for_characters);
        assert!(settings.keyboard.speech_interrupt_for_enter);
        // A file written before these settings existed reads them as the
        // defaults.
        let old: Settings =
            toml::from_str("[keyboard]\nlayout = \"laptop\"\n[speech]\nsynthesizer = \"espeak\"\n")
                .expect("parses an older file");
        assert!(old.speech.drop_stale_focus_speech);
        assert!(old.keyboard.speech_interrupt_for_enter);
        assert_eq!(old.reader.speak_typed_characters, TypingEcho::EditControls);
    }

    /// The end-to-end suite's settings are the defaults with the named
    /// synthesizer chosen at the suite's rate, and a store made from them
    /// holds them whatever file is already there, until it saves over it.
    #[test]
    fn the_suites_settings_are_the_defaults_with_its_synthesizer() {
        let settings = Settings::for_e2e("espeak");
        let mut expected = Settings::default();
        expected.speech.synthesizer = Some("espeak".to_owned());
        expected.speech.synth_settings.insert(
            "espeak".to_owned(),
            BTreeMap::from([("rate".to_owned(), ConfigValue::Integer(100))]),
        );
        assert_eq!(settings, expected);
        let root = temp_root("e2e");
        fs::write(root.join(ConfigStore::SETTINGS_FILE), "not = [valid").expect("write");
        let store = ConfigStore::from_settings(&root, settings.clone());
        assert_eq!(store.settings(), &settings);
        store.save_settings().expect("saves");
        assert_eq!(
            ConfigStore::load(&mut Disk, &root)
                .expect("loads")
                .settings(),
            &settings
        );
        assert_eq!(store.sounds_dir(), root.join(ConfigStore::SOUNDS_DIR));
    }

    /// The defaults are written as this text, a public contract: each key by
    /// its name, in this order.
    #[test]
    fn the_defaults_are_written_as_this_text() {
        let root = temp_root("defaults-text");
        ConfigStore::from_settings(&root, Settings::default())
            .save_settings()
            .expect("saves");
        let text = fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE)).expect("reads");
        assert_eq!(text, include_str!("defaults.toml"));
    }

    /// A settings file that is not UTF-8 is an unreadable file, not the
    /// defaults, naming the file; a read that failed is too, and one of a
    /// file not there is the defaults. Each error gives its cause.
    #[test]
    fn a_settings_read_that_failed_is_an_error_naming_the_file() {
        use std::error::Error as _;
        let root = temp_root("unreadable");
        let path = root.join(ConfigStore::SETTINGS_FILE);
        let error = ConfigStore::from_read(&root, Ok(vec![0xFF, 0xFE])).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "config I/O error at {}: invalid utf-8 sequence of 1 bytes from index 0",
                path.display()
            )
        );
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("invalid utf-8 sequence of 1 bytes from index 0")
        );
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let error = ConfigStore::from_read(&root, Err(denied)).unwrap_err();
        assert!(
            matches!(&error, ConfigError::Io(at, cause) if *at == path && cause.kind() == io::ErrorKind::PermissionDenied),
            "{error:?}"
        );
        let missing = ConfigStore::from_read(&root, Err(io::ErrorKind::NotFound.into()));
        assert_eq!(missing.expect("defaults").settings(), &Settings::default());
        let error = ConfigStore::from_read(&root, Ok(b"not = [valid".to_vec())).unwrap_err();
        let parse = "TOML parse error at line 1, column 13\n  |\n1 | not = [valid\n  |             ^\nunclosed array, expected `]`\n";
        assert!(
            matches!(&error, ConfigError::Parse(at, cause) if *at == path && cause.to_string() == parse),
            "{error:?}"
        );
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some(parse)
        );
    }
}
