//! What goes with the theme: the details it reports, and the gain its sounds
//! play at.

use serde::{Deserialize, Serialize};

use super::Theme;
use super::presentation::{IndicationSetting, MAX_GAIN};
use verbatim_model::FormatSet;
use verbatim_model::property::NodeDetailSet;
use verbatim_settings::{SoundSettings, SoundVolume};

/// The details the active theme reports ([`Theme::reported`]): Core's
/// settings for what its reads fetch beyond what each always takes. The
/// shell gives it to the reducer at startup and whenever the theme in use
/// changes, and Core chooses from it, per request, the property set of a
/// node read and the formatting of a text read; no reader holds a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReportedDetails {
    /// The node details reported.
    pub node: NodeDetailSet,
    /// The formatting reported.
    pub text: FormatSet,
}

impl ReportedDetails {
    /// Everything.
    pub const ALL: Self = Self {
        node: NodeDetailSet::ALL,
        text: FormatSet::ALL,
    };
}

impl Default for ReportedDetails {
    /// Everything, until the shell gives Core the theme's.
    fn default() -> Self {
        Self::ALL
    }
}

/// The gain a sound of `setting` plays at in `theme`, 1.0 for as recorded: the
/// theme's gain, the indication's, and the volume that `sounds` gives while the
/// synthesizer's is `voice`, together. Every sound's gain is made here.
#[must_use]
pub fn sound_gain(
    theme: &Theme,
    setting: &IndicationSetting,
    sounds: SoundSettings,
    voice: Option<SoundVolume>,
) -> f32 {
    // One too large for a `u16` is above the most allowed.
    let used = |gain: u64| u16::try_from(gain).map_or(MAX_GAIN, |gain| gain.min(MAX_GAIN));
    let percent = |gain: u64| f32::from(used(gain)) / 100.0;
    percent(theme.gain) * percent(setting.gain) * f32::from(sounds.heard_at(voice).get()) / 100.0
}

#[cfg(test)]
mod tests {
    use verbatim_settings::AudioConfig;

    #[test]
    fn a_sound_volume_past_100_is_read_as_100() {
        for written in [250, 300, i64::MAX] {
            let audio: AudioConfig =
                serde_json::from_str(&format!(r#"{{"sound_volume": {written}}}"#)).unwrap();
            assert_eq!(audio.sound_volume.get(), 100);
        }
    }
}
