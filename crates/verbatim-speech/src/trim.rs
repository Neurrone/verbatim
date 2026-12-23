//! Leading silence trimming for every synthesizer.
//!
//! Synthesizers commonly begin an utterance with silence, which delays the
//! first word. The trimmer drops quiet frames before an utterance's first
//! audible frame and passes everything after it, so pauses between words
//! and the synthesizer's own trailing audio play as it made them, as NVDA
//! trims only leading silence (`nvda/nvdaHelper/local/wasapi.cpp` 343 to
//! 365, `WasapiPlayer::feed`). Index marks are
//! passed on as they arrive: one reached in the leading silence is placed
//! before the first audio.

use verbatim_audio::PcmFormat;

/// A sample this close to zero is silence: about -54 dBFS, well below the
/// quietest speech sound a synthesizer produces.
const QUIET: u16 = 64;

/// Trims one utterance's leading silence.
#[derive(Default)]
pub(crate) struct Trimmer {
    /// An audible frame has been passed on.
    started: bool,
}

impl Trimmer {
    /// The part of `samples` to play: nothing before the utterance's first
    /// audible frame, and everything from it on.
    pub(crate) fn push<'a>(&mut self, format: PcmFormat, samples: &'a [i16]) -> &'a [i16] {
        if self.started {
            return samples;
        }
        let channels = usize::from(format.channels.get());
        let quiet = quiet_frames(format, samples).saturating_mul(channels);
        let audible = samples.get(quiet..).unwrap_or_default();
        self.started = audible.len() >= channels;
        if self.started { audible } else { &[] }
    }
}

/// How many frames `samples` begins with that are silence: what a [`Trimmer`]
/// drops of an utterance's first piece, and a recording keeps of each piece.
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

    const MONO: PcmFormat = PcmFormat::mono(std::num::NonZeroU32::new(22_050).unwrap());

    #[test]
    fn only_leading_silence_goes() {
        let mut trimmer = Trimmer::default();
        let mut out = trimmer.push(MONO, &[0, 3]).to_vec();
        out.extend(trimmer.push(MONO, &[0, 500, 600, 0, 0, 700, 0, 0]));
        out.extend(trimmer.push(MONO, &[0, 0]));
        assert_eq!(out, [500, 600, 0, 0, 700, 0, 0, 0, 0]);
        assert_eq!(quiet_frames(MONO, &[0, 3, 500, 0]), 2);
    }

    #[test]
    fn an_utterance_of_silence_produces_no_audio() {
        let mut trimmer = Trimmer::default();
        assert_eq!(trimmer.push(MONO, &[0; 100]), &[] as &[i16]);
    }
}
