//! The white noise that may take the place of silence while the output device is
//! kept awake, as loud as NVDA's for the same number (`SilencePlayer`,
//! `nvda/nvdaHelper/local/wasapi.cpp` 716 to 836): normally distributed samples of
//! 16 bits, whose standard deviation is 256 at the loudest, about 42 dB below the
//! loudest there is, in one stretch of 400 ms that is played over and over.

use std::num::NonZeroU8;

use crate::MIX;
use crate::numbers::float_to_i16;

/// How loud the noise is, from 1 to 100 percent of NVDA's loudest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoiseVolume(NonZeroU8);

impl NoiseVolume {
    /// `percent`, 100 where it is more; `None` for 0, which is no noise.
    #[must_use]
    pub fn new(percent: u8) -> Option<Self> {
        NonZeroU8::new(percent.min(100)).map(Self)
    }
}

/// How long the stretch is, in milliseconds: NVDA's `BUFFER_MS`.
const STRETCH_MS: u32 = 400;

/// The standard deviation of the samples at 100 percent.
const LOUDEST: f64 = 256.0;

/// A stretch of noise at `volume`, the same each time. Each sample is cut to a whole
/// number as NVDA's are, which takes much of what there is at the lowest volumes.
pub(crate) fn white_noise(volume: NoiseVolume) -> Vec<i16> {
    let deviation = f64::from(volume.0.get()) / 100.0 * LOUDEST;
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
    use std::time::Duration;

    use verbatim_model::OutputDevice;

    use super::*;
    use crate::AudioSettings;

    /// What is played has the level of NVDA's at each volume, and no beat in it: a
    /// sample says nothing of the next.
    #[test]
    fn the_noise_is_as_loud_as_nvdas() {
        for (percent, deviation) in [(100, 256.0), (50, 128.0), (10, 25.6)] {
            let noise = white_noise(NoiseVolume::new(percent).unwrap());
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
            let settings = AudioSettings {
                output: OutputDevice::Default,
                awake,
                noise: NoiseVolume::new(percent),
            };
            settings.white_noise().is_some()
        };
        assert!(noise(1, Duration::from_secs(1)));
        assert!(!noise(0, Duration::from_secs(1)));
        assert!(!noise(1, Duration::ZERO));
        assert_eq!(NoiseVolume::new(101), NoiseVolume::new(100));
    }
}
