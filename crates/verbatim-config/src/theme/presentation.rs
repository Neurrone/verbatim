//! How a theme presents an indication: its sound, its words, its voice.

use serde::{Deserialize, Serialize};

/// How an indication is reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Presentation {
    /// Not at all, and where the reducer can tell, not even fetched.
    Off,
    /// In words.
    #[default]
    Speech,
    /// By its sound alone. With no sound to play (none set, or its file
    /// missing or unreadable), it is spoken instead, so information is
    /// never dropped by accident.
    Sound,
    /// By its sound, then in words.
    SpeechAndSound,
}

impl Presentation {
    /// Every choice, in the order the theme panel lists them.
    pub const ALL: [Self; 4] = [Self::Off, Self::Speech, Self::Sound, Self::SpeechAndSound];

    /// Whether this reports in words.
    #[must_use]
    pub const fn speaks(self) -> bool {
        matches!(self, Self::Speech | Self::SpeechAndSound)
    }

    /// Whether this plays a sound.
    #[must_use]
    pub const fn sounds(self) -> bool {
        matches!(self, Self::Sound | Self::SpeechAndSound)
    }
}

/// Where an indication's sound comes from: a WAV file of the theme, or a
/// tone generated in code. In a theme file, `sound = "textError.wav"` or
/// `sound = { frequency = 880, duration = 40 }`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SoundSource {
    /// A WAV file, named relative to the theme's directory, or to the
    /// shared `sounds` directory when the theme does not have it.
    File(String),
    /// A sine tone.
    Tone(Tone),
}

/// A sine tone, generated in code with a short fade in and out so it does
/// not click.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Tone {
    /// Frequency in hertz.
    #[serde(rename = "frequency")]
    pub frequency_hz: u32,
    /// Length in milliseconds.
    #[serde(rename = "duration")]
    pub duration_ms: u32,
}

/// The gain every sound has unless a theme says otherwise: 100 percent.
pub const DEFAULT_GAIN: u64 = 100;

/// The highest gain a theme may give, in percent.
pub const MAX_GAIN: u16 = 400;

/// How one indication is reported in a theme.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndicationSetting {
    /// Off, speech, sound, or speech and sound.
    pub report: Presentation,
    /// The sound, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<SoundSource>,
    /// The sound's gain in percent, 100 for as recorded, as it was written:
    /// one above [`MAX_GAIN`] is a problem, and used as that.
    #[serde(default = "default_gain", skip_serializing_if = "is_default_gain")]
    pub gain: u64,
    /// Words spoken in place of the indication's own: they replace a role's
    /// or state's name, and come before what carries content of its own
    /// (a description, a position, a font). `None` for the usual words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The name of one of the theme's voice styles to speak the words in,
    /// or `None` for the voice as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
}

impl Default for IndicationSetting {
    fn default() -> Self {
        Self {
            report: Presentation::Speech,
            sound: None,
            gain: DEFAULT_GAIN,
            words: None,
            voice: None,
        }
    }
}

pub(super) const fn default_gain() -> u64 {
    DEFAULT_GAIN
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_default_gain(gain: &u64) -> bool {
    *gain == DEFAULT_GAIN
}

/// A voice style a theme defines, applied to the words of indications that
/// name it: changes relative to the configured voice, from -100 to 100.
/// Only the pitch is applied so far; rate and volume are kept for the audio
/// themes phase, since the speech sequence cannot carry them yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceStyle {
    /// Pitch change.
    pub pitch: i32,
    /// Rate change.
    pub rate: i32,
    /// Volume change.
    pub volume: i32,
}
