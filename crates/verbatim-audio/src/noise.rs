//! The white noise that may take the place of silence while the output device is
//! kept awake, as loud as NVDA's for the same number (`SilencePlayer`,
//! `nvda/nvdaHelper/local/wasapi.cpp` 716 to 836): normally distributed samples of
//! 16 bits, whose standard deviation is 256 at the loudest, about 42 dB below the
//! loudest there is, in one stretch of 400 ms that is played over and over.

use verbatim_settings::{PlayerConfig, WhiteNoiseVolume};

use crate::MIX;
use crate::numbers::float_to_i16;

/// How long the stretch is, in milliseconds: NVDA's `BUFFER_MS`.
const STRETCH_MS: u32 = 400;

/// The standard deviation of the samples at 100 percent.
const LOUDEST: f64 = 256.0;

/// The white noise that `player` has played, over and over, while the device is
/// kept awake: mono, in 16 bits at [`MIX`]'s rate. `None` for none, as where the
/// device never is.
#[must_use]
pub fn white_noise(player: &PlayerConfig) -> Option<Vec<i16>> {
    let volume = player.white_noise_volume;
    (volume.get() > 0 && player.awake_seconds.get() > 0).then(|| stretch(volume))
}

/// A stretch of noise at `volume`, in percent of NVDA's loudest, the same each
/// time. Each sample is cut to a whole number as NVDA's are, which takes much of
/// what there is at the lowest volumes.
fn stretch(volume: WhiteNoiseVolume) -> Vec<i16> {
    let deviation = f64::from(volume.get()) / 100.0 * LOUDEST;
    let samples = MIX.sample_rate.get().saturating_mul(STRETCH_MS) / 1_000;
    let mut state = 0;
    (0..samples)
        .map(|_| {
            // Box and Muller's transform of two even numbers, the first never 0.
            let radius = (-2.0 * (1.0 - even(&mut state)).ln()).sqrt();
            let angle = std::f64::consts::TAU * even(&mut state);
            float_to_i16(deviation * radius * angle.cos())
        })
        .collect()
}

/// The next of a run of numbers spread evenly from 0 up to 1 (`SplitMix64`, Steele,
/// Lea and Flood, 2014).
fn even(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^= mixed >> 31;
    let high = u32::try_from(mixed >> 32).unwrap_or(u32::MAX);
    f64::from(high) / (f64::from(u32::MAX) + 1.0)
}

#[cfg(test)]
mod tests {
    use verbatim_settings::{AwakeSeconds, Settings};

    use super::*;

    /// What is played has the level of NVDA's at each volume, and no beat in it: a
    /// sample says nothing of the next.
    #[test]
    fn the_noise_is_as_loud_as_nvdas() {
        for (percent, deviation) in [(100, 256.0), (50, 128.0), (10, 25.6)] {
            let noise = stretch(WhiteNoiseVolume::new(percent));
            assert_eq!(noise.len(), 19_200);
            let noise: Vec<f64> = noise.into_iter().map(f64::from).collect();
            let mean = |of: &mut dyn Iterator<Item = f64>| of.sum::<f64>() / 19_200.0;
            assert!(mean(&mut noise.iter().copied()).abs() < deviation / 30.0);
            let square = mean(&mut noise.iter().map(|sample| sample * sample));
            let off = square.sqrt() / deviation;
            // Cutting to whole numbers takes a little at the lower ones.
            assert!((0.96..1.02).contains(&off), "{percent}: {off}");
            let next = mean(&mut noise.windows(2).map(|pair| pair[0] * pair[1]));
            assert!((next / square).abs() < 0.03, "{percent}");
        }
    }

    /// None is played at 0 percent, nor where the device is never kept awake.
    #[test]
    fn there_is_no_noise_where_none_is_set() {
        let noise = |percent, awake| {
            white_noise(&PlayerConfig {
                awake_seconds: AwakeSeconds::new(awake),
                white_noise_volume: WhiteNoiseVolume::new(percent),
                ..PlayerConfig::default()
            })
        };
        assert!(noise(1, 1).is_some());
        assert!(noise(0, 1).is_none());
        assert!(noise(1, 0).is_none());
        assert_eq!(noise(101, 1), noise(100, 1));
    }

    /// What is played is as loud as the settings file says, and there is none by
    /// default.
    #[test]
    fn the_white_noise_is_as_loud_as_the_settings_say() {
        let mut settings = Settings::default();
        assert_eq!(white_noise(&settings.audio.player), None);
        settings.audio.player.white_noise_volume = WhiteNoiseVolume::new(35);
        let noise = white_noise(&settings.audio.player);
        assert!(noise.is_some());
        assert_eq!(noise, Some(stretch(WhiteNoiseVolume::new(35))));
    }
}
