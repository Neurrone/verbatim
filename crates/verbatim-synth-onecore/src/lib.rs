//! `OneCore` synth driver (decisions D12, D17 and D18).
//!
//! Streams PCM from `WinRT`'s `Windows.Media.SpeechSynthesis` via windows-rs,
//! behind the shared [`SynthDriver`] contract. This is the first voice
//! Verbatim speaks with (milestone M1); eSpeak NG joins in M3 as the
//! latency-budget reference synth.
//!
//! Threading: the driver is built and driven entirely on the synthesizer host's
//! one thread, so it blocks freely on the `WinRT` async operations rather
//! than spawning threads of its own. Settings map onto `SpeechSynthesizerOptions`
//! using NVDA's `OneCore` curve (see `nvda/source/synthDrivers/oneCore.py`):
//! rate, pitch, and volume are the NVDA-standard 0..=100 sliders.
//!
//! Speech sequences become SSML, with each index mark a `<mark>` element.
//! `OneCore` reports where in its audio each mark fell, so the driver pushes
//! the audio up to a mark, reports the mark, and carries on: marks are
//! exact.
//!
//! Tier: Windows-specific. The driver runs inside the synthesizer host process (decision D18), on the host's one thread; `verbatim-synth-host` builds it when started with `--synth onecore`. Start reading at `OneCoreSynth` and `wait_for_synthesis`.
//!
//! - `speak` waits on events, never a timer: the synthesis's completion, the waker it registers with the sink (`SynthSink::on_cancel`), and, when it has one, an interrupt event on which it asks the sink's `is_cancelled` and waits again if the answer is no.
//! - On a cancel it cancels the operation, because `OneCore` produces no audio until it has synthesized the whole utterance, so there is no earlier push at which a cancel would be seen.
//! - The sequence is sent as SSML written by `verbatim_speech::ssml`, so a window title cannot make the utterance fail to parse. Marks come from `SpeechSynthesisStream.Markers()`.
//! - A voice that cannot be read or that is no longer installed is logged and not offered, as in NVDA, and the others work (`voices`). Setting one is refused like any unknown voice, so speech keeps the driver's own default.
//! - Rate, pitch and volume are NVDA-convention numerics mapped onto the `WinRT` options; `rate-boost` mirrors NVDA's `_set_rateBoost` (`nvda/source/synthDrivers/oneCore.py`).

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

use std::ops::ControlFlow;

use std::sync::{Arc, mpsc};

use verbatim_audio::PcmFormat;
use verbatim_log::{self as log, Category};
use verbatim_speech::{
    IndexMark, SettingDescriptor, SettingId, SettingValue, SpeechSequence, SynthDriver, SynthError,
    SynthId, SynthSink,
};

use verbatim_process::event::{Event, wait_any};
use verbatim_speech::ssml::{Characters, Controls, escape};
use voices::VoiceEntry;
use windows::Media::SpeechSynthesis::{SpeechAppendedSilence, SpeechSynthesizer};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::HSTRING;
use windows::core::Interface;
use windows_future::IAsyncOperation;

mod voices;

/// The stable id of the `OneCore` driver.
pub const ONECORE_ID: &str = verbatim_speech::hosting::synth_ids::ONECORE;

// NVDA OneCore mapping constants (oneCore.py). Without rate boost, 50 maps to
// 1.0x exactly; the rate-boost toggle lifts the maximum to 6.0x, matching
// NVDA's DEFAULT_MAX_RATE and BOOSTED_MAX_RATE.
const MIN_RATE: f64 = 0.5;
const DEFAULT_MAX_RATE: f64 = 1.5;
const BOOSTED_MAX_RATE: f64 = 6.0;
const MIN_PITCH: f64 = 0.0;
const MAX_PITCH: f64 = 2.0;

/// Samples pushed to the sink per chunk (~50 ms at 22050 Hz), so cancellation
/// is observed promptly between chunks.
const CHUNK_SAMPLES: usize = 1_102;

/// `TimeSpan` ticks per second (100-nanosecond units).
const TICKS_PER_SECOND: u64 = 10_000_000;

/// The `OneCore` synthesizer driver.
pub struct OneCoreSynth {
    synth: SpeechSynthesizer,
    voices: Vec<VoiceEntry>,
    current_voice_id: String,
    rate: i32,
    rate_boost: bool,
    pitch: i32,
    volume: i32,
    /// The voice last given to the synthesizer, so it is set only when the
    /// selection changes.
    applied_voice: Option<String>,
    /// An event set when the utterance being spoken may have been
    /// cancelled, on which the driver asks its sink: a synthesizer host's
    /// command event ([`OneCoreSynth::interrupted_by`]).
    interrupt: Option<Arc<Event>>,
}

/// Initializes COM for this thread as MTA, tolerating a prior init in another
/// mode (`RPC_E_CHANGED_MODE`).
fn ensure_com() -> Result<(), SynthError> {
    // SAFETY: no reserved parameter; we never uninitialize.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() && hr != RPC_E_CHANGED_MODE {
        return Err(SynthError::Unavailable(format!(
            "CoInitializeEx failed: {:#010x}",
            hr.0
        )));
    }
    Ok(())
}

fn unavailable(context: &str, error: &windows::core::Error) -> SynthError {
    SynthError::Unavailable(format!("{context}: {error}"))
}

fn synthesis(context: &str, error: &windows::core::Error) -> SynthError {
    SynthError::Synthesis(format!("{context}: {error}"))
}

/// Maps a 0..=100 percent onto a linear parameter range, matching NVDA's
/// `_percentToParam`.
fn percent_to_param(percent: i32, min: f64, max: f64) -> f64 {
    f64::from(percent) / 100.0 * (max - min) + min
}

/// The maximum `SpeakingRate` for the current rate-boost state (NVDA's
/// `DEFAULT_MAX_RATE`/`BOOSTED_MAX_RATE`).
fn max_rate(rate_boost: bool) -> f64 {
    if rate_boost {
        BOOSTED_MAX_RATE
    } else {
        DEFAULT_MAX_RATE
    }
}

impl OneCoreSynth {
    /// Builds the driver, enumerating the voices that can speak and selecting the
    /// synthesizer's default voice, or another where that one cannot
    /// (`voices`).
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Unavailable`] when COM or the speech synthesizer
    /// cannot be initialized, or when no voice can speak.
    pub fn new() -> Result<Self, SynthError> {
        // Each step is logged once, so a start that never finishes shows
        // in the log which call it stopped in.
        ensure_com()?;
        log::debug!(Category::Synthesizers, "creating the speech synthesizer");
        let synth =
            SpeechSynthesizer::new().map_err(|error| unavailable("create synthesizer", &error))?;
        log::debug!(Category::Synthesizers, "enumerating voices");
        let all = SpeechSynthesizer::AllVoices()
            .map_err(|error| unavailable("enumerate voices", &error))?;
        let count = all
            .Size()
            .map_err(|error| unavailable("voice count", &error))?;
        let voices = voices::kept((0..count).map(|index| VoiceEntry::read(all.GetAt(index))));
        let own_default = synth
            .Voice()
            .and_then(|voice| voice.Id())
            .map(|id| id.to_string())
            .ok();
        let current_voice_id = voices::default_voice(
            &voices
                .iter()
                .map(|voice| (voice.id.as_str(), voice.language.as_str())),
            own_default.as_deref(),
            &voices::windows_language(),
        )
        .ok_or_else(|| SynthError::Unavailable("no OneCore voice can speak".to_owned()))?
        .to_owned();

        Ok(Self {
            synth,
            voices,
            current_voice_id,
            rate: 50,
            rate_boost: false,
            pitch: 50,
            volume: 100,
            applied_voice: None,
            interrupt: None,
        })
        .inspect(Self::minimize_appended_silence)
    }

    /// Has the driver, while it waits for `OneCore` to synthesize, also
    /// wait on `interrupt` and ask its sink whether the utterance was
    /// cancelled each time it is set: what a synthesizer host gives it, its
    /// command event, so a `Cancel` read on the host's one thread stops the
    /// wait.
    #[must_use]
    pub fn interrupted_by(mut self, interrupt: Arc<Event>) -> Self {
        self.interrupt = Some(interrupt);
        self
    }

    /// Asks the synthesizer for the least silence after each utterance, as
    /// NVDA does (`AppendedSilence` minimum); the speech reducer trims what
    /// is left. Best effort: older Windows builds lack the option.
    fn minimize_appended_silence(&self) {
        let result = self
            .synth
            .Options()
            .and_then(|options| options.SetAppendedSilence(SpeechAppendedSilence::Min));
        if let Err(error) = result {
            log::handled!(Category::Synthesizers, %error, "appended silence cannot be set");
        }
    }

    /// Gives the synthesizer the selected voice, when it changed.
    fn apply_voice(&mut self) -> Result<(), SynthError> {
        if self.applied_voice.as_ref() == Some(&self.current_voice_id) {
            return Ok(());
        }
        if let Some(voice) = self
            .voices
            .iter()
            .find(|voice| voice.id == self.current_voice_id)
        {
            self.synth
                .SetVoice(&voice.info)
                .map_err(|error| synthesis("set voice", &error))?;
            self.applied_voice = Some(voice.id.clone());
        }
        Ok(())
    }

    /// Applies rate, pitch, and volume to the synthesizer options. Best-effort:
    /// on installations where prosody options are unavailable, synthesis still
    /// proceeds at the default prosody.
    fn apply_options(&self) {
        let options = match self.synth.Options() {
            Ok(options) => options,
            Err(error) => {
                log::handled!(Category::Synthesizers, %error, "prosody options unavailable");
                return;
            }
        };
        let rate = percent_to_param(self.rate, MIN_RATE, max_rate(self.rate_boost));
        let pitch = percent_to_param(self.pitch, MIN_PITCH, MAX_PITCH);
        let volume = f64::from(self.volume) / 100.0;
        if let Err(error) = options.SetSpeakingRate(rate) {
            log::handled!(Category::Synthesizers, %error, "set speaking rate failed");
        }
        if let Err(error) = options.SetAudioPitch(pitch) {
            log::handled!(Category::Synthesizers, %error, "set audio pitch failed");
        }
        if let Err(error) = options.SetAudioVolume(volume) {
            log::handled!(Category::Synthesizers, %error, "set audio volume failed");
        }
    }
}

impl SynthDriver for OneCoreSynth {
    fn id(&self) -> SynthId {
        SynthId::new(ONECORE_ID)
    }

    fn supported_settings(&self) -> Vec<SettingDescriptor> {
        vec![
            SettingDescriptor::Choice {
                id: SettingId::new("voice"),
                label_key: "setting-voice".to_owned(),
                options: self
                    .voices
                    .iter()
                    .map(|voice| (voice.id.clone(), voice.display_name.clone()))
                    .collect(),
            },
            SettingDescriptor::standard_numeric("rate", "setting-rate"),
            SettingDescriptor::Toggle {
                id: SettingId::new("rate-boost"),
                label_key: "setting-rate-boost".to_owned(),
            },
            SettingDescriptor::standard_numeric("pitch", "setting-pitch"),
            SettingDescriptor::standard_numeric("volume", "setting-volume"),
        ]
    }

    fn setting(&self, id: &SettingId) -> Option<SettingValue> {
        match id.0.as_str() {
            "voice" => Some(SettingValue::Choice(self.current_voice_id.clone())),
            "rate" => Some(SettingValue::Number(self.rate)),
            "rate-boost" => Some(SettingValue::Toggle(self.rate_boost)),
            "pitch" => Some(SettingValue::Number(self.pitch)),
            "volume" => Some(SettingValue::Number(self.volume)),
            _ => None,
        }
    }

    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError> {
        match (id.0.as_str(), value) {
            ("voice", SettingValue::Choice(choice)) => {
                if self.voices.iter().any(|voice| voice.id == choice) {
                    self.current_voice_id = choice;
                    Ok(())
                } else {
                    Err(SynthError::Setting(format!("unknown voice {choice}")))
                }
            }
            ("rate", SettingValue::Number(number)) => set_percent(&mut self.rate, number),
            ("rate-boost", SettingValue::Toggle(enable)) => {
                // NVDA `_set_rateBoost` semantics: keep the cached 0..=100
                // percent and let the raw SpeakingRate be recomputed against
                // the new maximum on the next synthesis, so enabling boost
                // audibly speeds speech up (the boost is a speed multiplier).
                if enable != self.rate_boost {
                    self.rate_boost = enable;
                }
                Ok(())
            }
            ("pitch", SettingValue::Number(number)) => set_percent(&mut self.pitch, number),
            ("volume", SettingValue::Number(number)) => set_percent(&mut self.volume, number),
            (other, _) => Err(SynthError::Setting(format!(
                "unknown or mistyped setting {other}"
            ))),
        }
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        self.apply_voice()?;
        self.apply_options();

        let language = self
            .voices
            .iter()
            .find(|voice| voice.id == self.current_voice_id)
            .map_or("en-US", |voice| voice.language.as_str());
        let ssml = HSTRING::from(ssml(sequence, language, self.pitch));
        let operation = self
            .synth
            .SynthesizeSsmlToStreamAsync(&ssml)
            .map_err(|error| synthesis("start synthesis", &error))?;
        // Wait on this dedicated thread for the operation to complete, and
        // cancel it if the utterance is cancelled first: OneCore produces no
        // audio until it has synthesized the whole utterance, so there is no
        // push at which the driver would otherwise hear of the cancel.
        let completed = Arc::new(event()?);
        let (outcome_tx, outcome) = mpsc::channel();
        let signal = Arc::clone(&completed);
        operation
            .when(move |result| {
                let _ = outcome_tx.send(result);
                signal.set();
            })
            .map_err(|error| synthesis("wait for synthesis", &error))?;
        if wait_for_synthesis(&completed, self.interrupt.as_deref(), sink)? == Waited::Cancelled {
            let _ = operation.Cancel();
            return Ok(());
        }
        let stream = outcome
            .recv()
            .map_err(|error| {
                SynthError::Synthesis(format!("synthesis ended without a result: {error}"))
            })?
            .map_err(|error| synthesis("finish synthesis", &error))?;
        let marks = read_marks(&stream)?;
        let wav = read_stream(&stream)?;
        let (format, samples) = parse_wav(&wav)?;

        let channels = usize::from(format.channels.get());
        let frames = samples.len().div_euclid(channels);
        // The samples not yet pushed, which begin at frame `pushed`.
        let mut rest = samples.as_slice();
        let mut pushed = 0;
        for (ticks, mark) in marks {
            let at = usize::try_from(
                ticks.saturating_mul(u64::from(format.sample_rate.get())) / TICKS_PER_SECOND,
            )
            .unwrap_or(usize::MAX)
            .clamp(pushed, frames);
            // `at` is at most `frames`, so its samples are within `rest`.
            let (now, after) = rest.split_at(
                at.saturating_sub(pushed)
                    .saturating_mul(channels)
                    .min(rest.len()),
            );
            if push_frames(sink, format, now).is_break() {
                return Ok(());
            }
            rest = after;
            pushed = at;
            sink.index_reached(mark);
        }
        let _ = push_frames(sink, format, rest);
        Ok(())
    }
}

/// How a wait for synthesis ended ([`wait_for_synthesis`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The synthesis completed.
    Completed,
    /// The utterance was cancelled first.
    Cancelled,
}

/// Waits until `completed` is set, which the synthesis's completion does,
/// or until the utterance is cancelled, whichever comes first, with no
/// timer and nothing waking to look. A cancel reaches the wait two ways: through the sink's
/// waker ([`SynthSink::on_cancel`]), which sets an event of the wait's own,
/// as a cancel on another thread does; and,
/// when `interrupt` is given, through that event, on which the wait asks
/// the sink ([`SynthSink::is_cancelled`]) and waits again if it says no:
/// a synthesizer host's command event, set when a command arrives, which
/// the sink's question reads, on the host's one thread.
///
/// # Errors
///
/// Returns [`SynthError::Synthesis`] when the wait itself fails.
pub fn wait_for_synthesis(
    completed: &Event,
    interrupt: Option<&Event>,
    sink: &mut dyn SynthSink,
) -> Result<Waited, SynthError> {
    let cancelled = Arc::new(event()?);
    let wake = Arc::clone(&cancelled);
    sink.on_cancel(Box::new(move || wake.set()));
    loop {
        let signalled = match interrupt {
            Some(interrupt) => wait_any(&[&cancelled, completed, interrupt], None),
            None => wait_any(&[&cancelled, completed], None),
        }
        .map_err(|error| SynthError::Synthesis(format!("wait for synthesis: {error}")))?;
        match signalled {
            Some(0) => return Ok(Waited::Cancelled),
            Some(1) => return Ok(Waited::Completed),
            _ => {
                if sink.is_cancelled() {
                    return Ok(Waited::Cancelled);
                }
            }
        }
    }
}

fn event() -> Result<Event, SynthError> {
    Event::new().map_err(|error| SynthError::Synthesis(format!("create an event: {error}")))
}

/// Pushes `samples` to the sink in chunks, so cancellation is seen between
/// them.
fn push_frames(sink: &mut dyn SynthSink, format: PcmFormat, samples: &[i16]) -> ControlFlow<()> {
    for chunk in samples.chunks(CHUNK_SAMPLES * usize::from(format.channels.get())) {
        sink.push_pcm(format, chunk)?;
    }
    ControlFlow::Continue(())
}

/// Builds the SSML for a sequence (`verbatim_speech::ssml`), in a `speak`
/// element of `language`. Control characters XML 1.0 does not allow, which
/// window titles and clipboard text can contain, become spaces, so they
/// cannot make the whole utterance fail to parse. As NVDA's `OneCore`
/// driver writes it, a pitch change is relative ([`relative_pitch`]). A
/// character is text, since `OneCore`'s own way of saying one sounds odd and ignores the
/// pitch (`nvda/source/synthDrivers/oneCore.py` 94 to 97).
fn ssml(sequence: &SpeechSequence, language: &str, pitch: i32) -> String {
    format!(
        "<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" xml:lang=\"{}\">{}</speak>",
        escape(language, Controls::Space),
        verbatim_speech::ssml::ssml(
            &sequence.items,
            Controls::Space,
            Characters::AsText,
            |offset| relative_pitch(pitch, offset)
        )
    )
}

/// The percentage `OneCore` is given to raise the configured `pitch` (0 to 100)
/// by `offset`: `OneCore`'s default of 50 times the raised pitch over the
/// configured one, less 50, with its fraction dropped (`_convertProsody`,
/// `nvda/source/synthDrivers/oneCore.py`; `multiplier`,
/// `nvda/source/speech/commands.py` 283 to 295). As in NVDA the raised pitch is
/// not limited to 0 to 100: `OneCore` itself speaks any percentage beyond -50
/// or 50 as that one. At a pitch of 0, where NVDA's division fails, the change
/// is as at 1.
fn relative_pitch(pitch: i32, offset: i32) -> i32 {
    // The divisor is at least 1, so the division cannot fail.
    let size = offset.saturating_abs().saturating_mul(50);
    size.div_euclid(pitch.max(1))
        .saturating_mul(offset.signum())
}

/// Reads the index marks `OneCore` placed in the audio, as times in
/// `TimeSpan` ticks, in time order. This driver names every mark it places
/// with a number [`IndexMark::from_number`] reads, so another name is a
/// defect, as it is in eSpeak NG's driver.
fn read_marks(
    stream: &windows::Media::SpeechSynthesis::SpeechSynthesisStream,
) -> Result<Vec<(u64, IndexMark)>, SynthError> {
    let markers = stream
        .Markers()
        .map_err(|error| synthesis("read marks", &error))?;
    let mut marks = Vec::new();
    for marker in markers {
        let Ok(name) = marker.Text() else { continue };
        let name = name.to_string();
        let Some(mark) = name.parse().ok().and_then(IndexMark::from_number) else {
            log::defect!(
                Category::Synthesizers,
                %name, "OneCore reported a mark this driver did not place"
            );
            continue;
        };
        let ticks = marker
            .Time()
            .map_err(|error| synthesis("read a mark's time", &error))?
            .Duration;
        marks.push((u64::try_from(ticks).unwrap_or(0), mark));
    }
    marks.sort_by_key(|(ticks, _)| *ticks);
    Ok(marks)
}

/// Validates and stores a 0..=100 percent setting.
fn set_percent(slot: &mut i32, value: i32) -> Result<(), SynthError> {
    if (0..=100).contains(&value) {
        *slot = value;
        Ok(())
    } else {
        Err(SynthError::Setting(format!(
            "value {value} outside 0..=100"
        )))
    }
}

/// Reads the entire synthesized WAV stream into memory.
fn read_stream(
    stream: &windows::Media::SpeechSynthesis::SpeechSynthesisStream,
) -> Result<Vec<u8>, SynthError> {
    let size = stream
        .Size()
        .map_err(|error| synthesis("stream size", &error))?;
    let size = u32::try_from(size)
        .map_err(|error| SynthError::Synthesis(format!("synthesized stream too large: {error}")))?;
    let input = stream
        .GetInputStreamAt(0)
        .map_err(|error| synthesis("stream input", &error))?;
    let reader =
        DataReader::CreateDataReader(&input).map_err(|error| synthesis("create reader", &error))?;
    // The stream is already in memory, so loading it completes at once.
    let load: IAsyncOperation<u32> = reader
        .LoadAsync(size)
        .and_then(|load| load.cast())
        .map_err(|error| synthesis("load stream", &error))?;
    load.join()
        .map_err(|error| synthesis("finish load", &error))?;
    let mut bytes = vec![
        0u8;
        usize::try_from(size).map_err(|error| SynthError::Synthesis(format!(
            "a stream of {size} bytes does not fit in memory: {error}"
        )))?
    ];
    reader
        .ReadBytes(&mut bytes)
        .map_err(|error| synthesis("read bytes", &error))?;
    Ok(bytes)
}

/// Reads a little-endian `u32` at `offset`, or `None` when out of bounds.
fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..)?
        .first_chunk::<4>()
        .map(|read| u32::from_le_bytes(*read))
}

/// Reads a little-endian `u16` at `offset`, or `None` when out of bounds.
fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    bytes
        .get(offset..)?
        .first_chunk::<2>()
        .map(|read| u16::from_le_bytes(*read))
}

/// Parses a 16-bit PCM WAV, returning its format and interleaved samples.
///
/// Walks the RIFF chunks rather than assuming a fixed header layout, since the
/// `fmt ` chunk size and the presence of a `fact` chunk vary.
fn parse_wav(bytes: &[u8]) -> Result<(PcmFormat, Vec<i16>), SynthError> {
    let Some((header, mut rest)) = bytes.split_first_chunk::<12>() else {
        return Err(SynthError::Synthesis("not a RIFF/WAVE stream".to_owned()));
    };
    if !header.starts_with(b"RIFF") || !header.ends_with(b"WAVE") {
        return Err(SynthError::Synthesis("not a RIFF/WAVE stream".to_owned()));
    }

    let mut sample_rate = None;
    let mut channels = None;
    let mut bits = None;
    let mut data: Option<&[u8]> = None;

    // Each chunk: its id, its size, then its body, which runs to the end of
    // the stream when the size says more.
    while let Some(([id_0, id_1, id_2, id_3, size_0, size_1, size_2, size_3], after)) = rest
        .split_first_chunk::<8>()
        .map(|(head, after)| (*head, after))
    {
        let chunk_size = usize::try_from(u32::from_le_bytes([size_0, size_1, size_2, size_3]))
            .map_err(|error| {
                SynthError::Synthesis(format!("a chunk too large to address: {error}"))
            })?;
        match &[id_0, id_1, id_2, id_3] {
            b"fmt " => {
                channels = read_u16(after, 2);
                sample_rate = read_u32(after, 4);
                bits = read_u16(after, 14);
            }
            b"data" => {
                data = Some(after.get(..chunk_size).unwrap_or(after));
            }
            _ => {}
        }
        // Chunks are word-aligned: an odd size carries a pad byte.
        rest = after
            .get(chunk_size.saturating_add(chunk_size & 1)..)
            .unwrap_or_default();
    }

    let sample_rate =
        sample_rate.ok_or_else(|| SynthError::Synthesis("missing fmt chunk".to_owned()))?;
    let channels =
        channels.ok_or_else(|| SynthError::Synthesis("missing channel count".to_owned()))?;
    let bits = bits.ok_or_else(|| SynthError::Synthesis("missing bit depth".to_owned()))?;
    if bits != 16 {
        return Err(SynthError::Synthesis(format!(
            "unexpected bit depth {bits}, only 16-bit PCM is supported"
        )));
    }
    let data = data.ok_or_else(|| SynthError::Synthesis("missing data chunk".to_owned()))?;

    let samples = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    let format = PcmFormat::parse(sample_rate, channels)
        .map_err(|error| SynthError::Synthesis(error.to_string()))?;
    Ok((format, samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvda_rate_curve_maps_fifty_to_unity() {
        assert!((percent_to_param(50, MIN_RATE, DEFAULT_MAX_RATE) - 1.0).abs() < f64::EPSILON);
        assert!((percent_to_param(0, MIN_RATE, DEFAULT_MAX_RATE) - MIN_RATE).abs() < f64::EPSILON);
        assert!(
            (percent_to_param(100, MIN_RATE, DEFAULT_MAX_RATE) - DEFAULT_MAX_RATE).abs()
                < f64::EPSILON
        );
    }

    #[test]
    fn rate_boost_keeps_percent_and_scales_raw_rate() {
        // NVDA `_set_rateBoost` semantics: the 0..=100 percent is stable across
        // the toggle; the raw SpeakingRate jumps because the maximum grows.
        let percent = 50;

        // Unboosted, 50% is 1.0x against the 0.5..1.5 range.
        let raw_unboosted = percent_to_param(percent, MIN_RATE, max_rate(false));
        assert!((raw_unboosted - 1.0).abs() < f64::EPSILON);

        // Enabling boost keeps percent 50 and recomputes the raw against
        // 0.5..6.0: 50/100 * (6.0 - 0.5) + 0.5 = 3.25x.
        let raw_boosted = percent_to_param(percent, MIN_RATE, max_rate(true));
        assert!((raw_boosted - 3.25).abs() < f64::EPSILON);

        // Disabling boost returns the same percent to 1.0x.
        assert!((percent_to_param(percent, MIN_RATE, max_rate(false)) - 1.0).abs() < f64::EPSILON);
    }

    /// 50 times 120 over 90, less 50, is 16.67.
    #[test]
    fn a_pitch_change_is_a_share_of_the_configured_pitch_with_no_limit() {
        for (pitch, offset, percent) in [
            (90, 30, 16),
            (90, -30, -16),
            (100, 100, 50),
            (20, 30, 75),
            (20, -30, -75),
            (1, 100, 5_000),
            (0, 30, 1_500),
            (90, 0, 0),
        ] {
            assert_eq!(relative_pitch(pitch, offset), percent, "{pitch} {offset}");
        }
        for offset in -100..=100 {
            assert_eq!(relative_pitch(50, offset), offset, "at the default pitch");
        }
    }

    #[test]
    fn parse_wav_reads_format_and_samples() {
        // Minimal 22050 Hz mono 16-bit WAV with two samples.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&0u32.to_le_bytes()); // riff size (ignored)
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // channels
        wav.extend_from_slice(&22_050u32.to_le_bytes());
        wav.extend_from_slice(&44_100u32.to_le_bytes()); // byte rate
        wav.extend_from_slice(&2u16.to_le_bytes()); // block align
        wav.extend_from_slice(&16u16.to_le_bytes()); // bits
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4u32.to_le_bytes());
        wav.extend_from_slice(&100i16.to_le_bytes());
        wav.extend_from_slice(&(-100i16).to_le_bytes());

        let (format, samples) = parse_wav(&wav).expect("valid wav");
        assert_eq!(
            format,
            PcmFormat::parse(22_050, 1).expect("a usable format")
        );
        assert_eq!(samples, vec![100, -100]);
    }
}
