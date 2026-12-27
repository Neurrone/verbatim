//! The settings file's own types: the whole of `settings.toml` as
//! [`Settings`], each section, its defaults and its keys' names.
//!
//! Tier: vocabulary. It has no thread and does no file work, so that Core,
//! whose profile stack's base is the whole file, can hold it: reading,
//! writing and TOML are `verbatim-config`'s, which re-exports these types.
//! Start reading at [`Settings`].
//!
//! - The file's format is a public contract: a key's name, its values and its
//!   default change only by Dickson's decision, and `verbatim-config`'s test of
//!   the defaults' text pins them.
//! - A number beyond its setting's range costs only that setting, which
//!   reads as the nearer end of the range; a save keeps the number written
//!   ([`Bounded`]).
//! - [`nvda::SETTINGS`] says how every key stands to NVDA's settings; a key
//!   left out of it fails the check that Core's tests make of it.
//! - A setting is read and changed by its name through [`Settings::shown`] and
//!   [`Settings::with`] alone, for the settings dialog, whose messages with Core
//!   are [`dialog`]'s.
//! - Each key is on one page of the windows ([`pages::windows`]) or in
//!   [`pages::NO_CONTROL`] with the reason, which a test holds.
//! - A key a file lacks reads as its default; a key no field names is ignored.
//! - The Verbatim keys are the user's own or the keyboard layout's default
//!   ([`KeysChoice`]), never none: a file that turns all three off has the
//!   default, and [`FileRead`] says so for a warning.
//! - The reader settings' type and the set of keys the hook acts on,
//!   `ModifierKeys`, are `verbatim-model`'s, and the log level's is
//!   `verbatim-log`'s, since other processes use them.

#![forbid(unsafe_code)]

pub mod dialog;
mod keys;
mod named;
pub mod nvda;
pub mod pages;
mod read;

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
pub use verbatim_log::LevelSetting;
use verbatim_model::synth::{SettingValue, WholeSpeech};
use verbatim_model::{Bounded, KeyboardLayout, OutputDevice, ReaderSettings};

pub use crate::keys::{KeysChoice, VerbatimKeys};
pub use crate::named::Judge;
pub use crate::read::FileRead;

/// The `[general]` section of `settings.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// NVDA's "Play sounds when starting or exiting NVDA"
    /// (`nvda/source/config/configSpec.py`, `playStartAndExitSounds`): whether
    /// Verbatim plays a sound as it starts and as it exits.
    pub play_start_and_exit_sounds: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            play_start_and_exit_sounds: true,
        }
    }
}

/// Keyboard configuration within `settings.toml`. Exposed only in the file;
/// the settings dialog's controls for it come with the keys phase
/// (`docs/roadmap/keys.md`).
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
    /// NVDA's "Multiple key press timeout"
    /// (`nvda/source/config/configSpec.py`, `multiPressTimeout`), in
    /// milliseconds: how soon a press counts with the one before it, for a
    /// command that differs by how often it is pressed and for the double tap
    /// that passes a Verbatim key on.
    pub multi_press_timeout_ms: MultiPressMs,
}

/// How soon a press counts with the one before it, in milliseconds.
pub type MultiPressMs = Bounded<100, 20_000>;

impl KeyboardConfig {
    /// How soon a press counts with the one before it.
    #[must_use]
    pub fn multi_press_timeout(&self) -> Duration {
        Duration::from_millis(self.multi_press_timeout_ms.get().unsigned_abs().into())
    }
}

impl Default for KeyboardConfig {
    fn default() -> Self {
        Self {
            layout: KeyboardLayout::Desktop,
            speech_interrupt_for_characters: true,
            speech_interrupt_for_enter: true,
            multi_press_timeout_ms: MultiPressMs::new(500),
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConfigValue {
    /// A toggle value.
    Flag(bool),
    /// A slider value.
    Integer(i64),
    /// A choice's selected option id.
    Text(String),
}

impl ConfigValue {
    /// It as a synthesizer's setting takes it: none for a number beyond what
    /// one can take.
    #[must_use]
    pub fn taken(&self) -> Option<SettingValue> {
        match self {
            Self::Integer(number) => i32::try_from(*number).ok().map(SettingValue::Number),
            Self::Text(option) => Some(SettingValue::Choice(option.clone())),
            Self::Flag(flag) => Some(SettingValue::Toggle(*flag)),
        }
    }
}

impl From<SettingValue> for ConfigValue {
    fn from(value: SettingValue) -> Self {
        match value {
            SettingValue::Number(number) => Self::Integer(number.into()),
            SettingValue::Choice(option) => Self::Text(option),
            SettingValue::Toggle(flag) => Self::Flag(flag),
        }
    }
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
    /// NVDA's "Trim leading silence in speech audio", on by default: the
    /// silence a synthesizer starts each part of its speech with is not
    /// played. A change holds from the next part asked for on, where NVDA's holds
    /// from the next player it makes (`nvda/source/nvwave.py` 259 to 264).
    pub trim_leading_silence: bool,
    /// Per-synthesizer setting values, keyed by synthesizer id and then by
    /// setting id, so switching synths never loses the other synth's values.
    pub synth_settings: BTreeMap<String, BTreeMap<String, ConfigValue>>,
    /// How each synthesizer says characters, keyed by synthesizer id
    /// ([`Self::spelling_of`]). They are apart from `synth_settings`, each of
    /// which is given to the synthesizer.
    pub spelling: BTreeMap<String, SpellingConfig>,
}

impl SpeechConfig {
    /// How the synthesizer `synth` says characters.
    #[must_use]
    pub fn spelling_of(&self, synth: &str) -> SpellingConfig {
        self.spelling.get(synth).copied().unwrap_or_default()
    }

    /// What it says of all speech, whatever the synthesizer.
    #[must_use]
    pub const fn whole(&self) -> WholeSpeech {
        WholeSpeech {
            trim_leading_silence: self.trim_leading_silence,
        }
    }
}

/// How a synthesizer says characters, the `[speech.spelling.<synthesizer>]`
/// sections: NVDA's settings of the same names, each with its default
/// (`nvda/source/config/configSpec.py` 56 to 59). The theme's `capital`
/// indication says whether a capital is told of in speech, by a sound, or not
/// at all, which covers NVDA's `beepForCapitals`; these say how speech tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpellingConfig {
    /// How far the pitch setting is raised, or lowered, for a capital.
    pub capital_pitch_change: PitchChange,
    /// Whether "cap" is said before a capital, unless the theme has its own
    /// words for one, which are said instead.
    pub say_cap_for_capitals: bool,
    /// Whether a synthesizer that can say a character as a character is told
    /// that it is one.
    pub use_spelling_functionality: bool,
}

impl Default for SpellingConfig {
    fn default() -> Self {
        Self {
            capital_pitch_change: PitchChange::new(30),
            say_cap_for_capitals: false,
            use_spelling_functionality: true,
        }
    }
}

/// A change of a synthesizer's pitch setting.
pub type PitchChange = Bounded<-100, 100>;

impl Default for SpeechConfig {
    fn default() -> Self {
        Self {
            synthesizer: None,
            drop_stale_focus_speech: true,
            trim_leading_silence: true,
            synth_settings: BTreeMap::new(),
            spelling: BTreeMap::new(),
        }
    }
}

/// The `[audio]` section of `settings.toml`: the sounds Verbatim plays, and the
/// audio device. The volume of speech is each synthesizer's own setting, and
/// there is no volume over both (Dickson, 2026-12-27).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WrittenAudio", into = "WrittenAudio")]
pub struct AudioConfig {
    /// The volume of sounds, in percent of how loud each is recorded.
    pub sound_volume: SoundVolume,
    /// NVDA's "Volume of NVDA sounds follows voice volume"
    /// (`nvda/source/config/configSpec.py`, `soundVolumeFollowsVoice`): sounds
    /// are as loud as the running synthesizer's volume says, in place of
    /// `sound_volume`. [`SoundSettings::heard_at`] has the rule.
    pub sound_volume_follows_voice: bool,
    /// What the audio device and the audio thread are made from.
    pub player: PlayerConfig,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sound_volume: SoundVolume::new(100),
            sound_volume_follows_voice: false,
            player: PlayerConfig::default(),
        }
    }
}

/// The `[audio]` section as the file has it: its keys, in their order, each read
/// where it stands, so that a value of the wrong type is told of at its own line,
/// which serde's `flatten` would lose.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct WrittenAudio {
    output_device: OutputDevice,
    sound_volume: SoundVolume,
    sound_volume_follows_voice: bool,
    awake_seconds: AwakeSeconds,
    white_noise_volume: WhiteNoiseVolume,
}

impl Default for WrittenAudio {
    fn default() -> Self {
        AudioConfig::default().into()
    }
}

impl From<AudioConfig> for WrittenAudio {
    fn from(audio: AudioConfig) -> Self {
        let AudioConfig {
            sound_volume,
            sound_volume_follows_voice,
            player:
                PlayerConfig {
                    output_device,
                    awake_seconds,
                    white_noise_volume,
                },
        } = audio;
        Self {
            output_device,
            sound_volume,
            sound_volume_follows_voice,
            awake_seconds,
            white_noise_volume,
        }
    }
}

impl From<WrittenAudio> for AudioConfig {
    fn from(written: WrittenAudio) -> Self {
        let WrittenAudio {
            output_device,
            sound_volume,
            sound_volume_follows_voice,
            awake_seconds,
            white_noise_volume,
        } = written;
        Self {
            sound_volume,
            sound_volume_follows_voice,
            player: PlayerConfig {
                output_device,
                awake_seconds,
                white_noise_volume,
            },
        }
    }
}

/// What the audio device and the audio thread are made from, part of the
/// `[audio]` section. It is given to them once, as Verbatim starts; the mixer can
/// change the device and the awake time after that, each by itself. It goes to them whole, so a setting added here needs no
/// line on the way: it is named in the section as the file has it
/// (`WrittenAudio`, whose conversions do not compile without it), in
/// [`nvda::SETTINGS`], in [`Settings::out_of_range`] where it is a number, and
/// where it is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerConfig {
    /// The device that speech and sounds are played on, NVDA's "Audio output
    /// device" (`nvda/source/config/configSpec.py`, `outputDevice`).
    pub output_device: OutputDevice,
    /// NVDA's "Time to keep audio device awake after speech"
    /// (`nvda/source/config/configSpec.py`, `audioAwakeTime`): how long after
    /// the last sound the audio device is kept awake, in seconds, so that one
    /// that sleeps does not lose the start of what is said next. 0 never keeps
    /// it awake.
    pub awake_seconds: AwakeSeconds,
    /// NVDA's `whiteNoiseVolume` (`nvda/source/config/configSpec.py`), which its
    /// settings dialog does not show: how loud white noise is, from speech or a
    /// sound to the end of the time the audio device is kept awake, for a device
    /// that sleeps through silence. 0 is silence.
    pub white_noise_volume: WhiteNoiseVolume,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            output_device: OutputDevice::Default,
            awake_seconds: AwakeSeconds::new(30),
            white_noise_volume: WhiteNoiseVolume::new(0),
        }
    }
}

impl AudioConfig {
    /// The two of them that say how loud a sound is.
    #[must_use]
    pub const fn sounds(&self) -> SoundSettings {
        SoundSettings {
            volume: self.sound_volume,
            follows_voice: self.sound_volume_follows_voice,
        }
    }
}

/// What the `[audio]` section says of how loud Verbatim's sounds are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundSettings {
    /// [`AudioConfig::sound_volume`].
    pub volume: SoundVolume,
    /// [`AudioConfig::sound_volume_follows_voice`].
    pub follows_voice: bool,
}

impl SoundSettings {
    /// The volume a sound is heard at while the synthesizer's volume is
    /// `voice`: that one where sounds follow it, and their own where they do
    /// not, or where there is none to follow, no synthesizer running yet or
    /// the running one having no such setting. It is NVDA's
    /// `_setVolumeFromConfig` (`nvda/source/nvwave.py` 456 to 466).
    #[must_use]
    pub fn heard_at(self, voice: Option<SoundVolume>) -> SoundVolume {
        voice.filter(|_| self.follows_voice).unwrap_or(self.volume)
    }
}

impl Default for SoundSettings {
    fn default() -> Self {
        AudioConfig::default().sounds()
    }
}

/// A volume in percent: of sounds, or of the voice they follow.
pub type SoundVolume = Bounded<0, 100>;

/// How long the audio device is kept awake after the last sound, in seconds.
pub type AwakeSeconds = Bounded<0, 3600>;

/// How loud the white noise that keeps the audio device awake is, in percent.
pub type WhiteNoiseVolume = Bounded<0, 100>;

/// The theme in use and the settings that go with it, the `[theme]`
/// section of `settings.toml`:
/// the id of a theme in the `themes` folder, or
/// `default` for the built-in default theme, plus the say-all and learning
/// checkboxes, which are ordinary settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WrittenTheme", into = "WrittenTheme")]
pub struct ThemeConfig {
    /// The theme's id.
    pub id: String,
    /// Say-all sounds, and speaking sounded indications.
    pub options: ThemeOptions,
}

impl ThemeConfig {
    /// The built-in default theme's id.
    pub const DEFAULT_ID: &'static str = "default";
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            id: Self::DEFAULT_ID.to_owned(),
            options: ThemeOptions::default(),
        }
    }
}

/// The `[theme]` section as the file has it, each key read where it stands, as
/// [`WrittenAudio`]'s are.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct WrittenTheme {
    id: String,
    sounds_during_say_all: bool,
    speak_sounded_indications: bool,
}

impl Default for WrittenTheme {
    fn default() -> Self {
        ThemeConfig::default().into()
    }
}

impl From<ThemeConfig> for WrittenTheme {
    fn from(theme: ThemeConfig) -> Self {
        let ThemeConfig {
            id,
            options:
                ThemeOptions {
                    sounds_during_say_all,
                    speak_sounded_indications,
                },
        } = theme;
        Self {
            id,
            sounds_during_say_all,
            speak_sounded_indications,
        }
    }
}

impl From<WrittenTheme> for ThemeConfig {
    fn from(written: WrittenTheme) -> Self {
        let WrittenTheme {
            id,
            sounds_during_say_all,
            speak_sounded_indications,
        } = written;
        Self {
            id,
            options: ThemeOptions {
                sounds_during_say_all,
                speak_sounded_indications,
            },
        }
    }
}

/// The contents of `settings.toml`. A read of the file is a [`FileRead`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "read::Written")]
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
    /// What belongs to no other section.
    pub general: GeneralConfig,
    /// The Verbatim modifier keys.
    pub verbatim_keys: VerbatimKeys,
    /// The active keyboard layout.
    pub keyboard: KeyboardConfig,
    /// Developer settings for the UIA client.
    pub uia: UiaConfig,
    /// The speech configuration.
    pub speech: SpeechConfig,
    /// The configuration of sounds and of the audio device.
    pub audio: AudioConfig,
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

/// Settings that go with the theme but are not part of it: ordinary
/// settings that a configuration profile may change, like the theme's
/// choice itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeOptions {
    /// Whether sounds play during say-all.
    pub sounds_during_say_all: bool,
    /// Whether indications reported by sound alone are spoken as well, to
    /// learn a theme's sounds.
    pub speak_sounded_indications: bool,
}

impl Default for ThemeOptions {
    fn default() -> Self {
        Self {
            sounds_during_say_all: true,
            speak_sounded_indications: false,
        }
    }
}

/// How one utterance or sound is to be rendered, by the user's settings, the
/// synthesizer that runs and whether say-all reads, as they are when it is said
/// or played. Core makes each, and it goes with what it is of, so that whoever
/// renders keeps no copy of a setting. It has no default, so that a setting
/// left out does not pass unnoticed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rendering {
    /// How the running synthesizer says characters.
    pub spelling: SpellingConfig,
    /// The settings that go with the theme.
    pub options: ThemeOptions,
    /// How loud its sounds are, as [`SoundSettings::heard_at`] gives it.
    pub loudness: SoundVolume,
    /// Whether say-all is reading this.
    pub say_all: bool,
}

#[cfg(any(test, feature = "fixtures"))]
impl Rendering {
    /// That of a file with nothing changed, its sounds as loud as they are
    /// recorded, and not say-all's.
    #[must_use]
    pub fn fixture() -> Self {
        Self {
            spelling: SpellingConfig::default(),
            options: ThemeOptions::default(),
            loudness: SoundVolume::new(100),
            say_all: false,
        }
    }
}

/// A number the settings file holds beyond its setting's range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutOfRange {
    /// The setting's key, with its section's.
    pub setting: String,
    /// The number written, which a save keeps.
    pub written: i64,
    /// The number used, the nearer end of the range.
    pub used: i16,
}

impl Settings {
    /// Each number beyond its setting's range, for a warning. A synthesizer's
    /// own numbers are judged by [`ConfigValue::taken`] and the synthesizer.
    #[must_use]
    pub fn out_of_range(&self) -> Vec<OutOfRange> {
        fn judged<const LEAST: i16, const MOST: i16>(
            setting: &str,
            number: Bounded<LEAST, MOST>,
        ) -> Option<OutOfRange> {
            number.beyond().map(|written| OutOfRange {
                setting: setting.to_owned(),
                written,
                used: number.get(),
            })
        }
        let (reader, audio) = (&self.reader, &self.audio);
        let spelling = self.speech.spelling.iter().map(|(synth, spelling)| {
            let setting = format!("speech.spelling.{synth}.capital_pitch_change");
            judged(&setting, spelling.capital_pitch_change)
        });
        let sections = [
            judged(
                "keyboard.multi_press_timeout_ms",
                self.keyboard.multi_press_timeout_ms,
            ),
            judged("audio.sound_volume", audio.sound_volume),
            judged("audio.awake_seconds", audio.player.awake_seconds),
            judged("audio.white_noise_volume", audio.player.white_noise_volume),
            judged("reader.terminal_full_lines", reader.terminal_full_lines),
            judged("reader.terminal_last_lines", reader.terminal_last_lines),
        ];
        spelling.chain(sections).flatten().collect()
    }
}
