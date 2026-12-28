//! What goes with the theme: the gain its sounds play at.

use super::Theme;
use super::presentation::{IndicationSetting, MAX_GAIN};
use verbatim_settings::SoundVolume;

/// The gain a sound of `setting` plays at in `theme`, 1.0 for as recorded: the
/// theme's gain, the indication's, and `loudness`, the volume the user's settings
/// have sounds at, together. Every sound's gain is made here.
#[must_use]
pub fn sound_gain(theme: &Theme, setting: &IndicationSetting, loudness: SoundVolume) -> f32 {
    // One too large for a `u16` is above the most allowed.
    let used = |gain: u64| u16::try_from(gain).map_or(MAX_GAIN, |gain| gain.min(MAX_GAIN));
    let percent = |gain: u64| f32::from(used(gain)) / 100.0;
    percent(theme.gain) * percent(setting.gain) * f32::from(loudness.get()) / 100.0
}
