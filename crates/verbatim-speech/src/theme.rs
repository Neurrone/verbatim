//! The presentation stage (decision D12): where a [`Renderer`](crate::Renderer)
//! flattens a structured [`Utterance`](verbatim_model::Utterance) into a flat
//! [`SpeechSequence`](crate::driver::SpeechSequence), as the active theme says.
//!
//! The reducer composes announcements from semantic spans, never display
//! text, so localization and presentation both happen here. Each span that
//! is an indication of the catalogue (a role, a state, a description, a
//! spelling error) is reported as the theme says: in words, by a sound
//! placed in the speech stream at the span's place, both, or not at all. A
//! span that is content (a label, a value, text) is always spoken.
//! With the built-in default theme and no sounds it speaks as NVDA does.

mod presenter;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_audio::{AudioError, Sound, SoundId};
use verbatim_config::themes::LoadedTheme;
use verbatim_config::{
    Indication, IndicationSetting, Presentation, SoundSettings, SoundSource, SoundVolume, Theme,
    ThemeOptions, ThemeProblem, sound_gain,
};
use verbatim_i18n::FluentLanguageLoader;
use verbatim_log::{self as log, Category};
use verbatim_model::Earcon;
use verbatim_windows_calls::api::FilesApi;

use presenter::words_with;

/// How far the pitch setting is raised for a capital letter spelled out:
/// NVDA's default capital pitch change (`nvda/source/config/configSpec.py`
/// 56, `capPitchChange`), which is not yet configurable here.
pub const CAPITAL_PITCH_OFFSET: i32 = 30;

/// A theme ready to present with: every indication's setting resolved
/// against the default theme, its sounds decoded, the settings that go
/// with it, and those of how loud its sounds are.
#[derive(Clone, Debug)]
pub struct ActiveTheme {
    theme: Theme,
    settings: HashMap<Indication, IndicationSetting>,
    sounds: HashMap<SoundSource, Arc<Sound>>,
    options: ThemeOptions,
    volume: SoundSettings,
    problems: Vec<ThemeProblem>,
}

impl ActiveTheme {
    /// Makes `theme` ready: resolves each of the catalogue's indications,
    /// takes every sound file it names from `sound_file` (a file name to the
    /// file's decoded sound or the error reading or decoding it, `None` when
    /// there is no such file), and generates its tones. A sound that is missing or cannot be decoded is reported in
    /// [`problems`](Self::problems) and logged, and the indications using
    /// it are spoken instead.
    pub fn new(
        theme: Theme,
        mut sound_file: impl FnMut(&str) -> Option<Result<Sound, AudioError>>,
        options: ThemeOptions,
        volume: SoundSettings,
    ) -> Self {
        let settings: HashMap<Indication, IndicationSetting> = Indication::catalogue()
            .into_iter()
            .chain(theme.indications.keys().copied())
            .map(|indication| (indication, theme.setting(indication)))
            .collect();
        let mut sounds = HashMap::new();
        let mut problems = Vec::new();
        let mut used: Vec<(&Indication, &SoundSource)> = settings
            .iter()
            .filter_map(|(indication, setting)| Some((indication, setting.sound.as_ref()?)))
            .collect();
        used.sort();
        for (indication, source) in used {
            if sounds.contains_key(source) {
                continue;
            }
            let decoded = match source {
                SoundSource::Tone(tone) => Sound::tone(tone.frequency_hz, tone.duration_ms)
                    .map_err(|error| (format!("{}Hz", tone.frequency_hz), error.to_string())),
                SoundSource::File(file) => {
                    let Some(decoded) = sound_file(file) else {
                        problems.push(ThemeProblem::MissingSound {
                            indication: *indication,
                            file: file.clone(),
                        });
                        continue;
                    };
                    decoded.map_err(|error| (file.clone(), error.to_string()))
                }
            };
            match decoded {
                Ok(sound) => {
                    sounds.insert(source.clone(), Arc::new(sound));
                }
                Err((file, reason)) => problems.push(ThemeProblem::UnreadableSound {
                    indication: *indication,
                    file,
                    reason,
                }),
            }
        }
        for problem in &problems {
            log::warning!(Category::Speech, theme = %theme.id, %problem, "theme sound unavailable");
        }
        Self {
            theme,
            settings,
            sounds,
            options,
            volume,
            problems,
        }
    }

    /// `loaded` made ready with its sound files, each looked for in its folder
    /// and then in `sounds_dir` by reading it through `files`: the one way the
    /// live run and the replay of its recording make the theme of speech.
    pub fn load<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        loaded: &LoadedTheme,
        sounds_dir: &Path,
        options: ThemeOptions,
        volume: SoundSettings,
    ) -> Self {
        let sound_file =
            |file: &str| loaded.read_sound(files, sounds_dir, file, Sound::from_wav_file);
        Self::new(loaded.theme.clone(), sound_file, options, volume)
    }

    /// The theme itself.
    #[must_use]
    pub const fn theme(&self) -> &Theme {
        &self.theme
    }

    /// The settings that go with it.
    #[must_use]
    pub fn options(&self) -> ThemeOptions {
        self.options
    }

    /// The same theme with other settings and its sounds as loud as `volume`
    /// says, keeping its decoded sounds.
    #[must_use]
    pub fn with_options(&self, options: ThemeOptions, volume: SoundSettings) -> Self {
        Self {
            options,
            volume,
            ..self.clone()
        }
    }

    /// The sounds that could not be loaded.
    #[must_use]
    pub fn problems(&self) -> &[ThemeProblem] {
        &self.problems
    }

    /// How `indication` is reported now: its sound, when it plays one and
    /// the sound is available, and whether it is spoken. An indication set
    /// to sound alone whose sound is unavailable is spoken instead, and so
    /// is one whose sound plays when the settings ask for sounded
    /// indications to be spoken too. With `sounds` false (say-all reading
    /// while "play sounds during say all" is off), no sound plays, so an
    /// indication set to sound alone is spoken instead. `voice` is the
    /// synthesizer's volume.
    fn decide(
        &self,
        indication: Indication,
        sounds: bool,
        voice: Option<SoundVolume>,
    ) -> Decision<'_> {
        let setting = self.setting(indication);
        let sound = (sounds && setting.report.sounds())
            .then_some(setting.sound.as_ref())
            .flatten()
            .and_then(|source| self.sounds.get_key_value(source));
        let gain = sound_gain(&self.theme, &setting, self.volume, voice);
        Decision {
            setting,
            sound,
            gain,
            speak_sounded: self.options.speak_sounded_indications,
        }
    }

    /// The resolved setting of `indication`: one the theme resolved when it
    /// was loaded, or for an indication outside the catalogue, the same
    /// default [`Theme::setting`] gives.
    fn setting(&self, indication: Indication) -> Cow<'_, IndicationSetting> {
        self.settings
            .get(&indication)
            .map_or_else(|| Cow::Owned(indication.default_setting()), Cow::Borrowed)
    }

    /// The pitch change of the voice style `setting` names, 0 for none.
    fn voice_pitch(&self, setting: &IndicationSetting) -> i32 {
        setting
            .voice
            .as_ref()
            .and_then(|name| self.theme.voice_styles.get(name))
            .map_or(0, |style| style.pitch.clamp(-100, 100))
    }

    /// The sound and words of an event the theme reports at once
    /// (`Renderer::event`): the sound, with its gain, to play
    /// now, and the words to speak, each `None` when the theme says not
    /// to. A progress tone rises in pitch with the percentage. `voice` is the
    /// synthesizer's volume.
    pub(crate) fn earcon(
        &self,
        earcon: Earcon,
        voice: Option<SoundVolume>,
        loader: &FluentLanguageLoader,
    ) -> (Option<(Arc<Sound>, f32)>, Option<String>) {
        let indication = Indication::of_earcon(earcon);
        let decision = self.decide(indication, true, voice);
        let sound = decision
            .sound
            .and_then(|(source, sound)| match (earcon, source) {
                (Earcon::Progress(percent), SoundSource::Tone(tone)) => {
                    let frequency = progress_frequency(tone.frequency_hz, percent);
                    match Sound::tone(frequency, tone.duration_ms) {
                        Ok(tone) => Some(Arc::new(tone)),
                        Err(error) => {
                            log::warning!(Category::Speech, %error, frequency, percent,
                                "the theme's progress tone cannot sound here, so it is spoken");
                            None
                        }
                    }
                }
                (Earcon::Progress(_), SoundSource::File(_))
                | (
                    Earcon::AppNotResponding
                    | Earcon::Start
                    | Earcon::Exit
                    | Earcon::Error
                    | Earcon::BrowseMode
                    | Earcon::FocusMode
                    | Earcon::SuggestionsOpened
                    | Earcon::SuggestionsClosed,
                    SoundSource::Tone(_) | SoundSource::File(_),
                ) => Some(Arc::clone(sound)),
            });
        let words = decision.speaks(sound.is_some()).then(|| {
            words_with(
                decision.setting.words.as_deref(),
                Some(verbatim_i18n::earcon_text(loader, earcon)),
                matches!(earcon, Earcon::Progress(_)),
            )
        });
        (sound.map(|sound| (sound, decision.gain)), words.flatten())
    }
}

/// How one indication is reported now.
struct Decision<'a> {
    setting: Cow<'a, IndicationSetting>,
    sound: Option<(&'a SoundSource, &'a Arc<Sound>)>,
    gain: f32,
    /// Whether the settings ask for sounded indications to be spoken too.
    speak_sounded: bool,
}

impl Decision<'_> {
    /// Whether the indication is spoken, given whether its sound is played:
    /// judged on the sound actually built, so one that cannot sound is
    /// spoken instead.
    fn speaks(&self, sounded: bool) -> bool {
        match self.setting.report {
            Presentation::Off => false,
            Presentation::Speech | Presentation::SpeechAndSound => true,
            Presentation::Sound => !sounded || self.speak_sounded,
        }
    }
}

/// The theme as a saved state holds it: the theme, none for the built-in one,
/// its settings, those of how loud its sounds are, and which file each sound it
/// has is. A tone is made again.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedTheme<T> {
    theme: Option<T>,
    options: ThemeOptions,
    volume: SoundSettings,
    sounds: BTreeMap<String, SoundId>,
}

impl Serialize for ActiveTheme {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sounds = self
            .sounds
            .iter()
            .filter_map(|(source, sound)| match source {
                SoundSource::File(file) => Some((file.clone(), sound.id())),
                SoundSource::Tone(_) => None,
            });
        SavedTheme {
            theme: (!self.theme.is_builtin()).then_some(&self.theme),
            options: self.options,
            volume: self.volume,
            sounds: sounds.collect(),
        }
        .serialize(serializer)
    }
}

/// A theme read back has silent sounds in the files' place, which only a
/// replay, playing nothing, holds.
impl<'de> Deserialize<'de> for ActiveTheme {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let SavedTheme {
            theme,
            options,
            volume,
            sounds,
        } = SavedTheme::<Theme>::deserialize(deserializer)?;
        Ok(Self::new(
            theme.unwrap_or_else(Theme::builtin_default),
            |file| sounds.get(file).map(|id| Ok(Sound::silent(*id))),
            options,
            volume,
        ))
    }
}

/// How far a progress tone rises from 0 to 100 percent: three octaves.
const PROGRESS_OCTAVES: f64 = 3.0;

/// The frequency of a progress tone at `percent` (0 to 100), given the
/// theme's tone for progress at 0 percent: rising evenly in pitch by three
/// octaves to 100 percent.
#[must_use]
fn progress_frequency(base_hz: u32, percent: u8) -> u32 {
    let percent = f64::from(percent.min(100));
    let frequency = f64::from(base_hz) * (PROGRESS_OCTAVES * percent / 100.0).exp2();
    // Saturating: a theme's tone above 2.5 kHz rises past what a tone may
    // be, which `Sound::tone` refuses and `earcon` speaks instead.
    saturating_u32(frequency.round())
}

/// `value` as a `u32`, saturating: below 0 and NaN become 0, and past
/// `u32::MAX` becomes `u32::MAX`. The crate's one conversion from a float
/// to an integer.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "`as` from a float to an integer saturates, as this helper states"
)]
fn saturating_u32(value: f64) -> u32 {
    value as u32
}

#[cfg(test)]
mod tests;
