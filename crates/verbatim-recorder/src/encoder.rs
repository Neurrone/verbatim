//! Which of ffmpeg's two AAC encoders a join uses, decided once before it.
//!
//! Windows' own, through Media Foundation, encodes 300 seconds of sound in a
//! fraction of the time ffmpeg's takes, and nearer to the source (Claude,
//! 2026-12-24). An N edition of Windows without its Media Feature Pack has none,
//! and ffmpeg lists it there all the same, so it is asked to encode something.

use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;

use verbatim_log::{self as log, Category};

use crate::ffmpeg::Ffmpeg;

/// The encoder a join uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoder {
    /// Windows' own, `aac_mf`. It takes 44.1 and 48 kHz, one channel, two or six
    /// (<https://learn.microsoft.com/en-us/windows/win32/medfound/aac-encoder>),
    /// so it is given [`TAKEN`] and at most two ([`Self::prepares`]).
    Windows,
    /// ffmpeg's own, `aac`, which takes sound as it is.
    Ffmpeg,
}

/// The rate Windows' encoder is given, of the two it takes the one that devices
/// have most.
const TAKEN: u32 = 48_000;

impl Encoder {
    /// The one to use here: Windows', if it encodes a tenth of a second of
    /// silence, and otherwise ffmpeg's. What ffmpeg says is written to `log`,
    /// which the join then writes over.
    ///
    /// # Errors
    ///
    /// Why ffmpeg could not be run at all.
    pub fn here(log: &Path) -> Result<Self, String> {
        Self::by_trial(TAKEN, log)
    }

    /// [`Self::here`], the silence having `rate` samples a second.
    fn by_trial(rate: u32, log: &Path) -> Result<Self, String> {
        let source = format!("anullsrc=r={rate}:cl=stereo");
        let mut args: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"]
            .map(OsString::from)
            .into();
        args.push(source.into());
        args.extend(["-t", "0.1"].map(OsString::from));
        args.extend(Self::Windows.arguments().map(OsString::from));
        args.extend(["-f", "null", "-"].map(OsString::from));
        let status = Ffmpeg::start(args, log, Stdio::null())?.wait()?;
        if status.success() {
            log::info!(
                Category::Recording,
                "the video's sound is encoded by Windows' encoder"
            );
            return Ok(Self::Windows);
        }
        let said = std::fs::read_to_string(log).unwrap_or_else(|error| error.to_string());
        // What follows its first line follows from it.
        let why = said.lines().next().unwrap_or_default();
        log::info!(
            Category::Recording,
            %status, why, "the video's sound is encoded by ffmpeg's encoder, since Windows' did not encode a trial"
        );
        Ok(Self::Ffmpeg)
    }

    /// ffmpeg's arguments for it.
    pub const fn arguments(self) -> [&'static str; 4] {
        let name = match self {
            Self::Windows => "aac_mf",
            Self::Ffmpeg => "aac",
        };
        ["-c:a", name, "-b:a", "128k"]
    }

    /// The filters, each after a comma, that make sound of `channels` channels what
    /// it takes. Of more than two the first two are kept, as they are: Core gives
    /// the others the same sound again (`map_channels` in `verbatim-audio`), and
    /// ffmpeg's own mix of six to two would make it quieter.
    pub const fn prepares(self, channels: u16) -> &'static str {
        match (self, channels) {
            (Self::Ffmpeg, _) => "",
            (Self::Windows, 0..=2) => ",aresample=48000",
            (Self::Windows, _) => ",pan=stereo|c0=c0|c1=c1,aresample=48000",
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;

    /// Windows' encoder is used where it encodes the trial, and ffmpeg's where it
    /// refuses, here for a rate it does not take, as it does without Media
    /// Foundation.
    #[test]
    fn the_encoder_is_the_one_a_trial_shows() {
        let folder = TempFolder::new("recorder-encoder");
        let log = folder.path().join("trial.log");
        assert_eq!(Encoder::here(&log), Ok(Encoder::Windows));
        assert_eq!(Encoder::by_trial(8_000, &log), Ok(Encoder::Ffmpeg));
        let why = std::fs::read_to_string(&log).unwrap();
        assert!(why.contains("aac_mf"), "{why}");
    }
}
