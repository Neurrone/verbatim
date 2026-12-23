//! Sounds: short recorded sounds decoded
//! once from WAV files, and tones generated in code. A sound is mixed by the
//! mixer like speech (decision D16), either at its place in an utterance
//! ([`Source::sound`](crate::Source::sound)) or at once
//! ([`Source::play`](crate::Source::play)), and is converted to the
//! device's format the first time it is played in that format.

use std::f64::consts::TAU;
use std::fmt;
use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_recording::recorder::hash_of;
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::FilesApi;
use verbatim_windows_calls::blob::Hash;

use crate::convert::Converter;
use crate::numbers::{self, count_u64};
use crate::{AudioError, DeviceFormat, PcmFormat};

/// The longest sound accepted: a minute. Theme sounds are short cues; this
/// keeps a mistaken file from filling memory.
const MAX_SECONDS: u32 = 60;

/// The sample rate tones are generated at.
const TONE_RATE: u32 = 48_000;

/// A tone's peak amplitude, about 10 dB below full scale.
const TONE_AMPLITUDE: f64 = 0.3;

/// The longest fade in and out of a tone, so it does not click.
const TONE_FADE_MS: u32 = 5;

/// The range of tone frequencies accepted, in hertz.
const TONE_FREQUENCIES: std::ops::RangeInclusive<u32> = 20..=20_000;

/// The longest tone accepted, in milliseconds.
const MAX_TONE_MS: u32 = 5_000;

/// Which sound a [`Sound`] is, the same in every run of Verbatim: what a
/// recording holds of a sound that was played, and what the replay's is
/// compared by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundId {
    /// The file with these bytes.
    File(Hash),
    /// These samples, given as such.
    Samples(Hash),
    /// A generated tone.
    Tone {
        /// Its frequency, in hertz.
        frequency_hz: u32,
        /// How long it lasts, in milliseconds.
        duration_ms: u32,
    },
}

/// A sound, decoded to 16-bit PCM. Shared as `Arc<Sound>`: the speech
/// pipeline and the theme hold the same decoded sound.
pub struct Sound {
    id: SoundId,
    format: PcmFormat,
    samples: Arc<[i16]>,
    /// The sound converted to the last device format it was played in.
    converted: Mutex<Option<Converted>>,
}

/// A sound as it was recorded, to be converted later, off the thread that
/// played it.
pub(crate) struct Recorded {
    format: PcmFormat,
    samples: Arc<[i16]>,
}

impl Recorded {
    /// The sound in `device`'s format, converted now.
    pub(crate) fn frames_for(&self, device: DeviceFormat) -> Result<Arc<[f32]>, AudioError> {
        let mut converter = Converter::new(self.format, device)?;
        let mut frames = Vec::new();
        converter.push(&self.samples, &mut frames);
        converter.finish(&mut frames);
        Ok(frames.into())
    }
}

struct Converted {
    sample_rate: u32,
    channels: u16,
    frames: Arc<[f32]>,
}

impl Sound {
    /// A sound from interleaved PCM samples.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] for a sound longer than a minute.
    pub fn from_pcm(format: PcmFormat, samples: Vec<i16>) -> Result<Self, AudioError> {
        let bytes: Vec<u8> = samples.iter().flat_map(|each| each.to_le_bytes()).collect();
        Self::of(SoundId::Samples(hash_of(&bytes)), format, samples)
    }

    /// The sound `id`, of these samples, at most a minute long.
    fn of(id: SoundId, format: PcmFormat, samples: Vec<i16>) -> Result<Self, AudioError> {
        let limit = u64::from(format.sample_rate.get())
            .saturating_mul(u64::from(format.channels.get()))
            .saturating_mul(u64::from(MAX_SECONDS));
        if count_u64(samples.len()) > limit {
            return Err(AudioError::Stream(format!(
                "a sound may be at most {MAX_SECONDS} seconds long"
            )));
        }
        Ok(Self {
            id,
            format,
            samples: samples.into(),
            converted: Mutex::new(None),
        })
    }

    /// The sound `id` with nothing to play: what a replay, which plays
    /// nothing, holds in place of a sound that a saved state names.
    #[must_use]
    pub fn silent(id: SoundId) -> Self {
        Self {
            id,
            format: PcmFormat {
                sample_rate: NonZeroU32::MIN,
                channels: NonZeroU16::MIN,
            },
            samples: Arc::default(),
            converted: Mutex::new(None),
        }
    }

    /// Which sound it is.
    #[must_use]
    pub const fn id(&self) -> SoundId {
        self.id
    }

    /// Decodes a WAV file's contents: PCM at 8, 16, 24, or 32 bits, or
    /// 32-bit float, at any rate and channel count, kept as 16-bit.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] when the data is not a WAV file this
    /// can decode, or the sound is unusable as [`from_pcm`](Self::from_pcm)
    /// says.
    pub fn from_wav(bytes: &[u8]) -> Result<Self, AudioError> {
        let (format, samples) = decoded(bytes)?;
        Self::from_pcm(format, samples)
    }

    /// Decodes the WAV file at `path`, read through `files`, as
    /// [`from_wav`](Self::from_wav); none when there is no such file.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] when the path is not text on this
    /// host, the file cannot be read, or the bytes cannot be decoded, and
    /// [`AudioError::Missed`] when a replay's recording lacks the read.
    pub fn from_wav_file<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        path: &Path,
    ) -> Result<Option<Self>, AudioError> {
        let unread =
            |why: &dyn fmt::Display| AudioError::Stream(format!("{}: {why}", path.display()));
        let units = Utf16::of_path(path).ok_or_else(|| unread(&"the path is not text"))?;
        let read = files
            .read(&units)
            .map_err(|miss| AudioError::Missed(path.to_path_buf(), miss.into()))?;
        if read.is_missing() {
            return Ok(None);
        }
        let bytes = read.read().map_err(|error| unread(&error))?;
        let id = SoundId::File(hash_of(&bytes));
        let (format, samples) = decoded(&bytes)?;
        Self::of(id, format, samples).map(Some)
    }

    /// A sine tone at `frequency_hz` lasting `duration_ms`, fading in and
    /// out over at most 5 ms so it does not click.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] for a frequency outside 20 Hz to
    /// 20 kHz or a duration of zero or above five seconds.
    pub fn tone(frequency_hz: u32, duration_ms: u32) -> Result<Self, AudioError> {
        if !TONE_FREQUENCIES.contains(&frequency_hz)
            || duration_ms == 0
            || duration_ms > MAX_TONE_MS
        {
            return Err(AudioError::Stream(format!(
                "unusable tone: {frequency_hz} Hz for {duration_ms} ms"
            )));
        }
        let frames = (TONE_RATE / 1_000).saturating_mul(duration_ms);
        let fade = (TONE_RATE / 1_000 * TONE_FADE_MS).min(frames / 2).max(1);
        let step = TAU * f64::from(frequency_hz) / f64::from(TONE_RATE);
        let samples = (0..frames)
            .map(|frame| {
                let edge = frame.min(frames.saturating_sub(1).saturating_sub(frame));
                let envelope = f64::from(edge.min(fade)) / f64::from(fade);
                let value = (step * f64::from(frame)).sin() * TONE_AMPLITUDE * envelope;
                numbers::float_to_i16((value * f64::from(i16::MAX)).round())
            })
            .collect();
        let id = SoundId::Tone {
            frequency_hz,
            duration_ms,
        };
        Self::of(id, PcmFormat::parse(TONE_RATE, 1)?, samples)
    }

    /// The sound's own format.
    #[must_use]
    pub fn format(&self) -> PcmFormat {
        self.format
    }

    /// The sound's samples, interleaved, in its own format.
    #[must_use]
    pub fn samples(&self) -> &[i16] {
        &self.samples
    }

    /// How long the sound plays.
    #[must_use]
    pub fn duration(&self) -> Duration {
        let channels = NonZeroU64::from(self.format.channels);
        let rate = NonZeroU64::from(self.format.sample_rate);
        let frames = count_u64(self.samples.len()) / channels;
        Duration::from_micros(frames.saturating_mul(1_000_000) / rate)
    }

    /// The sound as it was recorded.
    pub(crate) fn recorded(&self) -> Recorded {
        Recorded {
            format: self.format,
            samples: Arc::clone(&self.samples),
        }
    }

    /// The sound in `device`'s format, converted the first time it is asked
    /// for in that format.
    pub(crate) fn frames_for(&self, device: DeviceFormat) -> Result<Arc<[f32]>, AudioError> {
        let mut cache = self
            .converted
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(converted) = cache.as_ref()
            && converted.sample_rate == device.sample_rate.get()
            && converted.channels == device.channels.get()
        {
            return Ok(Arc::clone(&converted.frames));
        }
        let frames = self.recorded().frames_for(device)?;
        *cache = Some(Converted {
            sample_rate: device.sample_rate.get(),
            channels: device.channels.get(),
            frames: Arc::clone(&frames),
        });
        Ok(frames)
    }
}

impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sound")
            .field("format", &self.format)
            .field("duration", &self.duration())
            .finish_non_exhaustive()
    }
}

/// A WAV file's samples as 16-bit, in the file's rate and channels
/// ([`Sound::from_wav`]).
fn decoded(bytes: &[u8]) -> Result<(PcmFormat, Vec<i16>), AudioError> {
    let invalid = |error: hound::Error| AudioError::Stream(format!("not a usable WAV: {error}"));
    let mut wav = hound::WavReader::new(bytes).map_err(invalid)?;
    let spec = wav.spec();
    let format = PcmFormat::parse(spec.sample_rate, spec.channels)?;
    let limit = u64::from(spec.sample_rate)
        .saturating_mul(u64::from(spec.channels))
        .saturating_mul(u64::from(MAX_SECONDS));
    if u64::from(wav.len()) > limit {
        return Err(AudioError::Stream(format!(
            "a sound may be at most {MAX_SECONDS} seconds long"
        )));
    }
    let samples: Vec<i16> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => wav
            .samples::<f32>()
            .map(|sample| sample.map(float_to_i16))
            .collect::<Result<_, _>>()
            .map_err(invalid)?,
        (hound::SampleFormat::Int, bits @ 1..=32) => {
            let shift = i32::from(bits).saturating_sub(16);
            wav.samples::<i32>()
                .map(|sample| sample.map(|sample| int_to_i16(sample, shift)))
                .collect::<Result<_, _>>()
                .map_err(invalid)?
        }
        (format, bits) => {
            return Err(AudioError::Stream(format!(
                "unsupported WAV sample format: {format:?} at {bits} bits"
            )));
        }
    };
    Ok((format, samples))
}

/// A float sample as 16-bit.
fn float_to_i16(sample: f32) -> i16 {
    numbers::float_to_i16(f64::from(
        (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round(),
    ))
}

/// An integer sample of `16 + shift` bits as 16-bit.
fn int_to_i16(sample: i32, shift: i32) -> i16 {
    let scaled = if shift >= 0 {
        sample >> shift
    } else {
        sample << shift.unsigned_abs()
    };
    // Saturating at the ends of the i16 range.
    i16::try_from(scaled).unwrap_or(if scaled < 0 { i16::MIN } else { i16::MAX })
}

#[cfg(test)]
mod tests {
    use verbatim_recording::start::FileRead;
    use verbatim_windows_calls::api::FolderRead;

    use super::*;

    /// A WAV file in memory, written with hound.
    fn wav(
        spec: hound::WavSpec,
        write: impl FnOnce(&mut hound::WavWriter<&mut std::io::Cursor<Vec<u8>>>),
    ) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).expect("writer");
            write(&mut writer);
            writer.finalize().expect("finalize");
        }
        cursor.into_inner()
    }

    #[test]
    fn sixteen_bit_stereo_is_decoded_as_it_is() {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 22_050,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let data = wav(spec, |writer| {
            for sample in [1_i16, -2, 300, -400] {
                writer.write_sample(sample).expect("sample");
            }
        });
        let sound = Sound::from_wav(data.as_slice()).expect("decodes");
        assert_eq!(
            sound.format(),
            PcmFormat::parse(22_050, 2).expect("a usable format")
        );
        assert_eq!(&*sound.samples, &[1, -2, 300, -400]);
    }

    #[test]
    fn eight_and_twenty_four_bit_and_float_become_sixteen_bit() {
        let int = |bits| hound::WavSpec {
            channels: 1,
            sample_rate: 8_000,
            bits_per_sample: bits,
            sample_format: hound::SampleFormat::Int,
        };
        let eight = wav(int(8), |writer| writer.write_sample(64_i8).expect("sample"));
        assert_eq!(
            &*Sound::from_wav(eight.as_slice()).expect("8").samples,
            &[64 << 8]
        );
        let twenty_four = wav(int(24), |writer| {
            writer.write_sample(0x12_3456_i32).expect("sample");
        });
        assert_eq!(
            &*Sound::from_wav(twenty_four.as_slice()).expect("24").samples,
            &[0x1234]
        );
        let float = wav(
            hound::WavSpec {
                channels: 1,
                sample_rate: 8_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
            |writer| writer.write_sample(-1.0_f32).expect("sample"),
        );
        assert_eq!(
            &*Sound::from_wav(float.as_slice()).expect("float").samples,
            &[-i16::MAX]
        );
    }

    /// Files that hold one file's read, and miss every other read as a
    /// replay whose recording lacks it does.
    struct OneFile(Utf16, FileRead<Vec<u8>>);

    impl verbatim_windows_calls::api::Objects for OneFile {
        type Element = std::convert::Infallible;
        type Range = std::convert::Infallible;
        type Object = std::convert::Infallible;
        type Ia2 = std::convert::Infallible;
        type Process = std::convert::Infallible;
        type Request = std::convert::Infallible;
        type Walker = std::convert::Infallible;
        type Condition = std::convert::Infallible;
        type Pattern = std::convert::Infallible;
        type Ending = std::convert::Infallible;
        type Blob = Vec<u8>;
        type Miss = verbatim_windows_calls::api::Missed;
    }

    impl FilesApi for OneFile {
        fn read(&mut self, path: &Utf16) -> Result<FileRead<Vec<u8>>, Self::Miss> {
            (*path == self.0)
                .then(|| self.1.clone())
                .ok_or_else(|| missed(path))
        }

        fn list(&mut self, folder: &Utf16) -> Result<FolderRead, Self::Miss> {
            Err(missed(folder))
        }
    }

    /// A miss, as a replay of no recording gives it: only a replay makes one.
    fn missed(path: &Utf16) -> verbatim_windows_calls::api::Missed {
        let mut replayed =
            verbatim_windows_calls::api::Replayed::new(verbatim_windows_calls::api::Unrecorded);
        replayed
            .list(path)
            .expect_err("a replay of no recording answers no read")
    }

    #[test]
    fn a_wav_file_is_decoded_from_its_read_and_its_error_names_it() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let data = wav(spec, |writer| writer.write_sample(7_i16).expect("sample"));
        let path = Path::new("sounds/beep.wav");
        let units = Utf16::of_path(path).expect("text");
        let mut files = OneFile(units.clone(), FileRead::Blob(data));
        let sound = Sound::from_wav_file(&mut files, path).expect("decodes");
        let sound = sound.expect("there is one");
        assert_eq!(&*sound.samples, &[7]);

        for code in [2, 3] {
            let mut absent = OneFile(units.clone(), FileRead::Code(code));
            let missing = Sound::from_wav_file(&mut absent, path).expect("no error");
            assert!(missing.is_none(), "no file is no sound: {code}");
        }

        let mut absent = OneFile(units, FileRead::Code(5));
        let error = Sound::from_wav_file(&mut absent, path).expect_err("refused");
        assert_eq!(
            error.to_string(),
            format!(
                "audio stream error: sounds/beep.wav: {}",
                std::io::Error::from_raw_os_error(5)
            )
        );
        let error =
            Sound::from_wav_file(&mut absent, Path::new("other.wav")).expect_err("not recorded");
        assert_eq!(
            error.to_string(),
            "the recording does not answer the read of other.wav"
        );
    }

    #[test]
    fn what_is_not_a_wav_is_refused() {
        let error = Sound::from_wav(b"RIFF nonsense").expect_err("not a WAV");
        assert_eq!(
            error.to_string(),
            "audio stream error: not a usable WAV: Ill-formed WAVE file: no WAVE tag found"
        );
    }

    #[test]
    fn a_tone_fades_in_and_out() {
        let tone = Sound::tone(1_000, 40).expect("tone");
        assert_eq!(tone.duration(), Duration::from_millis(40));
        assert_eq!(tone.samples.first(), Some(&0));
        assert_eq!(tone.samples.last(), Some(&0));
        let peak = tone
            .samples
            .iter()
            .map(|sample| sample.unsigned_abs())
            .max();
        assert!(peak > Some(9_000) && peak < Some(10_000), "{peak:?}");
        assert!(Sound::tone(10, 40).is_err());
        assert!(Sound::tone(1_000, 0).is_err());
    }

    #[test]
    fn a_sound_is_converted_to_the_device_format_once() {
        let sound = Sound::from_pcm(
            PcmFormat::parse(1_000, 1).expect("a usable format"),
            vec![16_384; 4],
        )
        .expect("sound");
        let device = DeviceFormat {
            sample_rate: std::num::NonZeroU32::new(1_000).unwrap(),
            channels: std::num::NonZeroU16::new(2).unwrap(),
            buffer_frames: std::num::NonZeroU32::new(10).unwrap(),
        };
        let first = sound.frames_for(device).expect("converts");
        assert_eq!(&*first, &[0.5; 8]);
        let second = sound.frames_for(device).expect("converts");
        assert!(Arc::ptr_eq(&first, &second));
    }
}
