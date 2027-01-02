//! The settings file, `settings.toml` beside the executable: the whole of it as
//! [`Settings`], each section, its defaults, its keys' names, and what a read of it
//! comes to.
//!
//! Tier: vocabulary. It has no thread and does no file work, so that Core,
//! whose profile stack's base is the whole file, can hold it: Core's shell
//! reads the file once as it starts and gives what the read gave to [`Loaded::of`], as
//! the replay does with the recorded read, and its `saver` writes it.
//! Start reading at [`Settings`].
//!
//! - The file's format is a public contract: a key's name, its values and its
//!   default change only by Dickson's decision, and a test holds the
//!   defaults' text to `defaults.toml`.
//! - What a read of the file gives is [`Loaded`]: its settings, no file, or an error,
//!   never defaults that look valid.
//! - A number beyond its setting's range costs only that setting, which
//!   reads as the nearer end of the range; a save keeps the number written
//!   ([`Bounded`]).
//! - A setting is declared once, as a row of its section, whose macros
//!   (`declare.rs`) make of it the field, the default, its key among
//!   [`nvda::settings`] and the check of its range. A section is itself a row of
//!   the file's, [`Settings`]. The rows of `[reader]` are [`reader_settings`], since Core makes
//!   its keys of them too.
//! - [`Settings`] is two structs: [`GlobalSettings`], which no configuration profile
//!   may change, and [`PerProfileSettings`], which one may. A section is wholly in one
//!   of them, said once, by the name its row begins with; a caller names the struct it
//!   reads. The file is flat and shows none of this.
//! - A setting is read and changed by its name through [`Settings::shown`] and
//!   [`Settings::with`] alone, for the settings dialog, whose messages with Core
//!   are [`dialog`]'s.
//! - All that Core tells the GUI's thread, the menu as well as the settings dialog, is
//!   [`gui`]'s: Core and the GUI both reach this crate, and no lower one could hold the
//!   settings dialog's messages, which are made of its types. The recorded calls do
//!   not reach it, since nearly every crate is above them.
//! - A setting that nothing reads is marked so in its row, with `until` and the work that
//!   will read it ([`pages::unread`]). One of `[reader]` gets no key in Core while it is
//!   marked, so that reading it through the profiles does not compile. Nothing stops code
//!   from reading a marked field of the file's own types.
//! - Each key is on one page of the windows ([`pages::windows`]), marked, or in
//!   [`pages::NO_CONTROL`] with the reason, which a test holds.
//! - A key a file lacks reads as its default; a key no field names is ignored.
//! - The Verbatim keys are the user's own or the keyboard layout's default
//!   ([`KeysChoice`]), never none: a file that turns all three off has the
//!   default, and [`FileRead`] says so for a warning.
//! - The set of keys the hook acts on, `ModifierKeys`, is `verbatim-model`'s, and
//!   the log level's type is `verbatim-log`'s, since other processes use them.

#![forbid(unsafe_code)]

mod declare;
pub mod dialog;
pub mod gui;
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
use verbatim_model::{Bounded, KeyboardLayout, OutputChoice, OutputDevice};
// The types of `reader_settings!`' rows, which Core names by this crate.
pub use verbatim_model::{SayAllUnit, TerminalLines, TypingEcho};

use crate::declare::{Held, file, key, no_number, reader, section};
use crate::keys::WrittenKeys;
pub use crate::keys::{KeysChoice, VerbatimKeys};
pub use crate::named::Judge;
use crate::nvda::{Against, MANY, Nvda, Ours, TYPING_ECHO, Values, same};
pub use crate::read::{Begins, FileRead, LoadError, Loaded, SETTINGS_FILE, place};

// What will read the settings that nothing does, each the mark of its rows.
const TYPING: &str = "typed characters and words (docs/roadmap/keys.md)";
const DISPLAY: &str = "keeping the display on during say-all (docs/roadmap/audio-themes.md)";
const SAY_ALL: &str = "say-all (docs/roadmap/review.md)";
const TERMINALS: &str = "the terminals (docs/roadmap/terminals.md)";

section! {
    /// The `[general]` section of `settings.toml`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct GeneralConfig {
        /// NVDA's "Play sounds when starting or exiting NVDA"
        /// (`nvda/source/config/configSpec.py`, `playStartAndExitSounds`): whether
        /// Verbatim plays a sound as it starts and as it exits.
        play_start_and_exit_sounds: bool = true,
            same("general.playStartAndExitSounds");
        /// Keep the display on while say-all reads (NVDA's "Prevent display from
        /// turning off during say all").
        keep_display_on: bool = true,
            same("general.preventDisplayTurningOff"),
            until DISPLAY;
    }
}

section! {
    /// Keyboard configuration within `settings.toml`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct KeyboardConfig {
        /// The active gesture-binding layout.
        layout: KeyboardLayout = KeyboardLayout::Desktop,
            same("keyboard.keyboardLayout");
        /// NVDA's "Speech interrupt for typed characters", on by default: a
        /// typed character cuts speech off and Shift pauses it. Off, typing
        /// leaves speech alone and Shift no longer pauses it
        /// (`nvda/source/keyboardHandler.py` 719 to 738,
        /// `_get_speechEffectWhenExecuted`).
        speech_interrupt_for_characters: bool = true,
            same("keyboard.speechInterruptForCharacters");
        /// NVDA's "Speech interrupt for Enter key", on by default: Enter cuts
        /// speech off. Off, Enter leaves speech alone.
        speech_interrupt_for_enter: bool = true,
            same("keyboard.speechInterruptForEnter");
        /// NVDA's "Multiple key press timeout"
        /// (`nvda/source/config/configSpec.py`, `multiPressTimeout`), in
        /// milliseconds: how soon a press counts with the one before it, for a
        /// command that differs by how often it is pressed and for the double tap
        /// that passes a Verbatim key on.
        multi_press_timeout_ms: MultiPressMs = MultiPressMs::new(500),
            same("keyboard.multiPressTimeout");
    }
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

section! {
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
        remote_operations: bool = true, Against::Own;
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
        settings.per_profile.speech.synthesizer = Some(synth_id.to_owned());
        settings.per_profile.speech.synth_settings.insert(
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

section! {
    /// Speech configuration within the base or a profile.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct SpeechConfig {
        /// Active synthesizer id, such as `onecore`. Core tries eSpeak NG first
        /// until one is chosen.
        synthesizer: Option<String> = None,
            Against::Nvda(
                Nvda::matched("speech.synth", Values::Words(&[("null", "espeak")])).differs(
                    "docs/parity/speech-audio.md#the-synthesizer-before-one-is-chosen",
                    &[Ours::Default("null")],
                ),
            );
        /// NVDA's "Attempt to cancel speech for expired focus events", on by
        /// default: a focus's announcement is dropped once the focus has left it.
        /// Off, only what stops all speech cuts it, a key or a change of window
        /// (`nvda/source/speech/manager.py` 34 to 36,
        /// `_shouldCancelExpiredFocusEvents`). NVDA's 0 is its default, which
        /// cancels.
        drop_stale_focus_speech: bool = true,
            Against::Nvda(Nvda::matched(
                "featureFlag.cancelExpiredFocusSpeech",
                Values::Words(&[("true", "0"), ("true", "1"), ("false", "2")]),
            ));
        /// NVDA's "Trim leading silence in speech audio", on by default: the
        /// silence a synthesizer starts each part of its speech with is not
        /// played. A change holds from the next part asked for on, where NVDA's holds
        /// from the next player it makes (`nvda/source/nvwave.py` 259 to 264).
        trim_leading_silence: bool = true,
            same("speech.trimLeadingSilence");
        /// Per-synthesizer setting values, keyed by synthesizer id and then by
        /// setting id, so switching synths never loses the other synth's values.
        /// What they are is the synthesizer's to say, not this file's, so the
        /// check against NVDA's does not reach them.
        synth_settings: BTreeMap<String, BTreeMap<String, ConfigValue>> = BTreeMap::new(),
            Against::Own;
        /// How each synthesizer says characters, keyed by synthesizer id
        /// ([`Self::spelling_of`]). They are apart from `synth_settings`, each of
        /// which is given to the synthesizer.
        spelling: BTreeMap<String, SpellingConfig> = BTreeMap::new(),
            |at: &str| SpellingConfig::keys(&key(at, MANY));
    }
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

section! {
    /// How a synthesizer says characters, the `[speech.spelling.<synthesizer>]`
    /// sections: NVDA's settings of the same names, each with its default
    /// (`nvda/source/config/configSpec.py` 56 to 59). The theme's `capital`
    /// indication says whether a capital is told of in speech, by a sound, or not
    /// at all, which covers NVDA's `beepForCapitals`; these say how speech tells it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct SpellingConfig {
        /// How far the pitch setting is raised, or lowered, for a capital.
        capital_pitch_change: PitchChange = PitchChange::new(30),
            same("speech.__many__.capPitchChange");
        /// Whether "cap" is said before a capital, unless the theme has its own
        /// words for one, which are said instead.
        say_cap_for_capitals: bool = false,
            same("speech.__many__.sayCapForCapitals");
        /// Whether a synthesizer that can say a character as a character is told
        /// that it is one.
        use_spelling_functionality: bool = true,
            same("speech.__many__.useSpellingFunctionality");
    }
}

/// A change of a synthesizer's pitch setting.
pub type PitchChange = Bounded<-100, 100>;

section! {
    /// The `[audio]` section of `settings.toml`: the sounds Verbatim plays, and the
    /// audio device. The volume of speech is each synthesizer's own setting, and
    /// there is no volume over both.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct AudioConfig {
        /// The device that speech and sounds are played on, NVDA's "Audio output
        /// device" (`nvda/source/config/configSpec.py`, `outputDevice`).
        output_device: OutputDevice = OutputDevice::Default,
            same("audio.outputDevice");
        /// The volume of sounds, in percent of how loud each is recorded.
        sound_volume: SoundVolume = SoundVolume::new(100),
            same("audio.soundVolume");
        /// NVDA's "Volume of NVDA sounds follows voice volume"
        /// (`nvda/source/config/configSpec.py`, `soundVolumeFollowsVoice`): sounds
        /// are as loud as the running synthesizer's volume says, in place of
        /// `sound_volume`. [`SoundSettings::heard_at`] has the rule.
        sound_volume_follows_voice: bool = false,
            same("audio.soundVolumeFollowsVoice");
        /// NVDA's "Time to keep audio device awake after speech"
        /// (`nvda/source/config/configSpec.py`, `audioAwakeTime`): how long after
        /// the last sound the audio device is kept awake, in seconds, so that one
        /// that sleeps does not lose the start of what is said next. 0 never keeps
        /// it awake.
        awake_seconds: AwakeSeconds = AwakeSeconds::new(30),
            same("audio.audioAwakeTime");
        /// Whether all that Verbatim plays is played without the effects that Windows
        /// or the driver adds, wherever the device played on can do so.
        skip_audio_effects: bool = false, Against::Own;
        /// NVDA's `whiteNoiseVolume` (`nvda/source/config/configSpec.py`), which its
        /// settings dialog does not show: how loud white noise is, from speech or a
        /// sound to the end of the time the audio device is kept awake, for a device
        /// that sleeps through silence. 0 is silence.
        white_noise_volume: WhiteNoiseVolume = WhiteNoiseVolume::new(0),
            same("audio.whiteNoiseVolume");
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

    /// The output device, and whether its effects are left out.
    #[must_use]
    pub fn output(&self) -> OutputChoice {
        OutputChoice {
            device: self.output_device.clone(),
            skip_effects: self.skip_audio_effects,
        }
    }

    /// Has both of them as `output` says.
    pub fn set_output(&mut self, output: OutputChoice) {
        let OutputChoice {
            device,
            skip_effects,
        } = output;
        self.output_device = device;
        self.skip_audio_effects = skip_effects;
    }

    /// Those of them that the audio device and the audio thread are made from.
    #[must_use]
    pub fn player(&self) -> PlayerConfig {
        PlayerConfig {
            output: self.output(),
            awake_seconds: self.awake_seconds,
            white_noise_volume: self.white_noise_volume,
        }
    }
}

/// What the audio device and the audio thread are made from, part of the
/// `[audio]` section. It is given to them once, as Verbatim starts; the mixer can
/// change the output and the awake time after that, each by itself. It goes to
/// them whole, so a setting added here needs no line on the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerConfig {
    /// [`AudioConfig::output`].
    pub output: OutputChoice,
    /// [`AudioConfig::awake_seconds`].
    pub awake_seconds: AwakeSeconds,
    /// [`AudioConfig::white_noise_volume`].
    pub white_noise_volume: WhiteNoiseVolume,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        AudioConfig::default().player()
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

section! {
    /// The theme in use and the settings that go with it, the `[theme]`
    /// section of `settings.toml`:
    /// the id of a theme in the `themes` folder, or
    /// `default` for the built-in default theme, plus the say-all and learning
    /// checkboxes, which are ordinary settings.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ThemeConfig {
        /// The theme's id.
        id: String = ThemeConfig::DEFAULT_ID.to_owned(), Against::Own;
        /// Whether sounds play during say-all.
        sounds_during_say_all: bool = true, Against::Own;
        /// Whether indications reported by sound alone are spoken as well, to
        /// learn a theme's sounds.
        speak_sounded_indications: bool = false, Against::Own;
    }
}

impl ThemeConfig {
    /// The built-in default theme's id.
    pub const DEFAULT_ID: &'static str = "default";

    /// The settings that go with the theme.
    #[must_use]
    pub const fn options(&self) -> ThemeOptions {
        ThemeOptions {
            sounds_during_say_all: self.sounds_during_say_all,
            speak_sounded_indications: self.speak_sounded_indications,
        }
    }
}

/// Settings that go with the theme but are not part of it: ordinary
/// settings that a configuration profile may change, like the theme's
/// choice itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeOptions {
    /// [`ThemeConfig::sounds_during_say_all`].
    pub sounds_during_say_all: bool,
    /// [`ThemeConfig::speak_sounded_indications`].
    pub speak_sounded_indications: bool,
}

impl Default for ThemeOptions {
    fn default() -> Self {
        ThemeConfig::default().options()
    }
}

/// The settings of `[reader]`, in the file's order, given to the macro named: to
/// [`ReaderSettings`]' own, and to Core's, which makes the keys of its profile stack
/// of them, but of a row marked as one that nothing reads. A row begins with that key,
/// and is then as any section's; Core reads
/// neither its default nor how it stands to NVDA's, and its type is written with
/// `$crate`, since Core names it too. What is written in braces after the macro's
/// name goes before the rows.
#[macro_export]
macro_rules! reader_settings {
    ($with:ident $({ $($before:tt)* })?) => {
        $with! { $($($before)*)? reader {
            /// Speak typed characters, by default only in edit controls.
            SpeakTypedCharacters, speak_typed_characters: $crate::TypingEcho
                = TypingEcho::EditControls,
                Against::Nvda(Nvda::matched("keyboard.speakTypedCharacters", TYPING_ECHO)),
                until TYPING;
            /// Speak typed words, by default never.
            SpeakTypedWords, speak_typed_words: $crate::TypingEcho = TypingEcho::Off,
                Against::Nvda(Nvda::matched("keyboard.speakTypedWords", TYPING_ECHO)),
                until TYPING;
            /// The review cursor follows the caret ("caret moves review cursor").
            FollowCaret, follow_caret: bool = true,
                same("reviewCursor.followCaret");
            /// Object navigation passes over the objects that are there for layout alone
            /// (NVDA's "Simple review mode"), off where NVDA's is on.
            SimpleReviewMode, simple_review_mode: bool = false,
                Against::Nvda(Nvda::same("reviewCursor.simpleReviewMode").differs(
                    "docs/parity/review.md#navigation-tree-shape",
                    &[Ours::Default("false")],
                ));
            /// The navigator object follows the focus (NVDA's "Follow system focus").
            FollowFocus, follow_focus: bool = true,
                same("reviewCursor.followFocus");
            /// Describe a character after a pause as the caret moves by one: "b", then
            /// "Bravo" (NVDA's "Delayed descriptions for characters on cursor
            /// movement").
            DelayedCharacterDescriptions, delayed_character_descriptions: bool = false,
                same("speech.delayedCharacterDescriptions");
            /// The unit say-all reads by, the sentence where possible, as NVDA's
            /// `DEFAULT` is.
            SayAllBy, say_all_unit: $crate::SayAllUnit = SayAllUnit::Sentence,
                Against::Nvda(Nvda::matched(
                    "speech.sayAllReadingUnit",
                    Values::Words(&[
                        ("sentence", "DEFAULT"),
                        ("sentence", "SENTENCE"),
                        ("paragraph", "PARAGRAPH"),
                        ("line", "LINE"),
                    ]),
                )),
                until SAY_ALL;
            /// Speak characters typed into a terminal at once, before the terminal
            /// shows them (NVDA's "Speak passwords in all enhanced terminals"): when
            /// off, they wait until the terminal's text changes, so a password prompt
            /// that echoes nothing speaks nothing.
            SpeakTerminalPasswords, speak_terminal_passwords: bool = false,
                same("terminals.speakPasswords"),
                until TERMINALS;
            /// Speak new output in terminals ("Report new output", toggled with
            /// Verbatim+5; `docs/parity/system.md`, "The terminal settings"). NVDA's
            /// nearest setting is "Report dynamic content changes"; this one covers
            /// terminals until live regions arrive.
            ReportTerminalOutput, report_terminal_output: bool = true,
                same("presentation.reportDynamicContentChanges"),
                until TERMINALS;
            /// "Lines spoken in full": up to this many lines of terminal output
            /// waiting to be spoken are all spoken.
            TerminalFullLines, terminal_full_lines: $crate::TerminalLines
                = DEFAULT_TERMINAL_LINES,
                Against::Own,
                until TERMINALS;
            /// "Last lines to speak": when more terminal output is waiting than
            /// `terminal_full_lines`, the older lines are replaced by "skipped N
            /// lines" and this many of the newest are kept.
            TerminalLastLines, terminal_last_lines: $crate::TerminalLines
                = DEFAULT_TERMINAL_LINES,
                Against::Own,
                until TERMINALS;
            /// Indicate a progress bar in a background window as well as one in the
            /// foreground (`nvda/source/config/configSpec.py` 147, and
            /// `nvda/source/NVDAObjects/behaviors.py` 60 to 61,
            /// `ProgressBar.event_valueChange`). Core alone reads it: no reader is
            /// told it.
            ReportBackgroundProgressBars, report_background_progress_bars: bool = false,
                same("presentation.progressBarUpdates.reportBackgroundProgressBars");
        } }
    };
}

reader_settings!(reader);

/// The default of both terminal limits ("30 and 30", `docs/parity/terminals.md`,
/// "The backlog"): a screenful or more keeps ordinary command output whole
/// and still bounds a flood.
const DEFAULT_TERMINAL_LINES: TerminalLines = TerminalLines::new(30);

file! {
    /// The contents of `settings.toml`. A read of the file is a [`FileRead`].
    /// It is written flat, its sections in the order of the rows here, each of which
    /// begins with the struct its setting or section is in.
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(from = "Written", into = "Written")]
    pub struct Settings, written Written, its VerbatimKeys read last {
        /// The settings that no configuration profile may change. What NVDA has of
        /// them is in its `general` section, one of those it keeps out of profiles
        /// (`BASE_ONLY_SECTIONS`, `nvda/source/config/__init__.py` 482 to 490).
        global: GlobalSettings,
        /// The settings that a configuration profile may change, as the settings
        /// file has them.
        per_profile: PerProfileSettings,
    }

    /// Requested UI and speech language, a BCP 47 tag such as `de`; `None`
    /// is embedded English, and Verbatim's words are that until one is chosen.
    global.locale: Option<String> = None,
        Against::Nvda(
            Nvda::matched("general.language", Values::Words(&[("null", "en")])).differs(
                "docs/parity/system.md#the-language-before-one-is-chosen",
                &[Ours::Default("null")],
            ),
        );
    /// How much is logged, a [`Level`](verbatim_log::Level)'s name: Verbatim's own
    /// levels, which are not matched with NVDA's.
    global.log_level: LevelSetting = LevelSetting::default(), Against::Own;
    /// Whether Windows keeps its own crash dumps of Core and its readers
    /// (`LocalDumps`, where the machine is set to keep any), off by default:
    /// with it, Windows Error Reporting holds each that fails fast for
    /// seconds before Verbatim can replace it. Read by Core alone, as
    /// Verbatim starts, and handed to each reader on its command line.
    global.windows_crash_dumps: bool = false, Against::Own;
    /// What belongs to no other section.
    global.general: GeneralConfig = GeneralConfig::default(), GeneralConfig::keys;
    /// The Verbatim modifier keys.
    per_profile.verbatim_keys: VerbatimKeys as WrittenKeys = VerbatimKeys::default(),
        WrittenKeys::keys;
    /// The active keyboard layout.
    per_profile.keyboard: KeyboardConfig = KeyboardConfig::default(), KeyboardConfig::keys;
    /// Developer settings for the UIA client.
    global.uia: UiaConfig = UiaConfig::default(), UiaConfig::keys;
    /// The speech configuration.
    per_profile.speech: SpeechConfig = SpeechConfig::default(), SpeechConfig::keys;
    /// The configuration of sounds and of the audio device.
    per_profile.audio: AudioConfig = AudioConfig::default(), AudioConfig::keys;
    /// The reader settings, the `[reader]` section, each with NVDA's default where NVDA
    /// has the setting ([`ReaderSettings`]).
    per_profile.reader: ReaderSettings = ReaderSettings::default(), ReaderSettings::keys;
    /// The theme and the settings that go with it.
    per_profile.theme: ThemeConfig = ThemeConfig::default(), ThemeConfig::keys;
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

// Each type of a setting that is no number the file judges. A new one says so here.
no_number!(
    bool,
    Option<bool>,
    String,
    Option<String>,
    LevelSetting,
    KeyboardLayout,
    OutputDevice,
    SayAllUnit,
    TypingEcho,
    // The synthesizer's own, judged by it.
    BTreeMap<String, BTreeMap<String, ConfigValue>>,
);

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
    /// Each number beyond its setting's range, in the file's order, for a warning. A synthesizer's
    /// own numbers are judged by [`ConfigValue::taken`] and the synthesizer.
    #[must_use]
    pub fn out_of_range(&self) -> Vec<OutOfRange> {
        let mut told = Vec::new();
        Written::from(self.clone()).beyond("", &mut told);
        told
    }
}
