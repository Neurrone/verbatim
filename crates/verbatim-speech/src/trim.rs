//! The silence an utterance's audio begins with.
//!
//! Synthesizers commonly begin an utterance with silence, which delays the
//! first word. The reducer skips the quiet frames before an utterance's first
//! audible one, unless the setting `trim_leading_silence` is off or the
//! utterance begins with a break, whose silence was asked for, and nothing
//! after it, so pauses between words and the synthesizer's own trailing audio
//! play as it made them, as NVDA trims only leading silence
//! (`nvda/nvdaHelper/local/wasapi.cpp` 343 to 365, `WasapiPlayer::feed`).
//!
//! A change of the setting holds from the next part on. NVDA's dialog starts
//! the synthesizer again for it (`nvda/source/gui/settingsDialogs.py` 4920 to
//! 4924 and 4963 to 4966), only because its player reads the setting as it
//! opens (`nvda/source/nvwave.py` 259 to 264).

use verbatim_audio::PcmFormat;

/// A sample this close to zero is silence: 31, the greatest sample over 1,024, as
/// in NVDA (`nvda/nvdaHelper/local/silenceDetect.h`, `defaultThreshold`). It is no
/// higher because a word can begin only a little louder: at twice this level NVDA cut
/// the first "f" and "v" of words that German Eloquence spoke (nvaccess/nvda
/// #18003).
const QUIET: u16 = i16::MAX.unsigned_abs() / 1_024;

/// How many frames `samples` begins with that are silence: what is skipped of
/// an utterance's first audio, and a recording keeps of each chunk.
#[must_use]
pub fn quiet_frames(format: PcmFormat, samples: &[i16]) -> usize {
    samples
        .chunks_exact(usize::from(format.channels.get()))
        .take_while(|frame| frame.iter().all(|sample| sample.unsigned_abs() <= QUIET))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_quiet_only_where_each_of_its_channels_is() {
        let rate = std::num::NonZeroU32::new(22_050).unwrap();
        let mono = PcmFormat::mono(rate);
        assert_eq!(quiet_frames(mono, &[0, 3, 500, 0]), 2);
        assert_eq!(quiet_frames(mono, &[0; 100]), 100);
        assert_eq!(quiet_frames(mono, &[31, -31, 32]), 2);
        assert_eq!(quiet_frames(mono, &[31, -31, -32]), 2);
        let two = std::num::NonZeroU16::new(2).unwrap();
        let stereo = PcmFormat {
            channels: two,
            ..mono
        };
        assert_eq!(quiet_frames(stereo, &[0, 3, 0, 500]), 1);
    }
}
