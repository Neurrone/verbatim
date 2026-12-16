//! What a user sets beside the theme: the details reported, sounds in say-all,
//! and the sounds' volume.

use serde::{Deserialize, Serialize};

use super::Theme;
use super::presentation::{IndicationSetting, MAX_GAIN};
use verbatim_model::TextDetails;
use verbatim_model::property::NodeDetailSet;

/// The details the active theme reports ([`Theme::reported`]): Core's
/// settings for what its reads fetch beyond what each always takes. The
/// shell gives it to the reducer at startup and whenever the theme in use
/// changes, and Core chooses from it, per request, the property set of a
/// node read and the details of a text read; no reader holds a copy
/// (legacy:books/dev/src/reference/crates/verbatim-core.md, "Formatting").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReportedDetails {
    /// The node details reported.
    pub node: NodeDetailSet,
    /// The text details reported.
    pub text: TextDetails,
}

impl ReportedDetails {
    /// Everything.
    pub const ALL: Self = Self {
        node: NodeDetailSet::ALL,
        text: TextDetails::ALL,
    };
}

impl Default for ReportedDetails {
    /// Everything, until the shell gives Core the theme's.
    fn default() -> Self {
        Self::ALL
    }
}

/// Settings that go with the theme but are not part of it: ordinary
/// settings that a configuration profile may change, like the theme's
/// choice itself (`books/dev/src/reference/crates/verbatim-config.md`, "Themes").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeOptions {
    /// The volume of sounds relative to speech.
    pub sound_volume: SoundVolume,
    /// Whether sounds play during say-all.
    pub sounds_during_say_all: bool,
    /// Whether indications reported by sound alone are spoken as well, to
    /// learn a theme's sounds.
    pub speak_sounded_indications: bool,
}

impl Default for ThemeOptions {
    fn default() -> Self {
        Self {
            sound_volume: SoundVolume(100),
            sounds_during_say_all: true,
            speak_sounded_indications: false,
        }
    }
}

/// The volume of sounds relative to speech, from 0 to 100 however it was
/// written: one past 100 is 100 as it is made or read from a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct SoundVolume(u8);

impl SoundVolume {
    /// `percent`, 100 when past it.
    #[must_use]
    pub fn new(percent: u8) -> Self {
        Self(percent.min(100))
    }

    /// The volume in percent.
    #[must_use]
    pub fn get(self) -> u8 {
        self.0
    }
}

impl<'de> Deserialize<'de> for SoundVolume {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        u8::deserialize(deserializer).map(Self::new)
    }
}

/// The gain a sound of `setting` plays at in `theme`: the theme's gain,
/// the indication's and the sound volume together, 1.0 for as recorded.
#[must_use]
pub fn sound_gain(theme: &Theme, setting: &IndicationSetting, options: ThemeOptions) -> f32 {
    let percent = |gain: u16| f32::from(gain.min(MAX_GAIN)) / 100.0;
    percent(theme.gain) * percent(setting.gain) * f32::from(options.sound_volume.get()) / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_volume_past_100_is_read_as_100() {
        let options: ThemeOptions = serde_json::from_str(r#"{"sound_volume": 250}"#).unwrap();
        assert_eq!(options.sound_volume.get(), 100);
    }
}
