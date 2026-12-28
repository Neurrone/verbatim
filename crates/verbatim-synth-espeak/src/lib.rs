//! The eSpeak NG synth driver (decisions D12, D17 and D18).
//!
//! eSpeak NG is built from the vendored source and linked statically (see
//! `build.rs`); it is GPL version 3 or later, and runs only inside the
//! synthesizer host process, never in `verbatim.exe`. This driver is
//! written from eSpeak NG's public C API (`speak_lib.h`, and `espeak_ng.h`
//! for seeding its noise).
//!
//! eSpeak NG keeps its state in globals, so a process has one: the driver
//! refuses a second instance. It is used in synchronous mode: `espeak_Synth`
//! blocks and hands audio to a callback in chunks as it synthesizes, many
//! times faster than real time, and the callback's return value aborts
//! synthesis, which is how a cancel takes effect within one chunk.
//!
//! Index marks. A sequence with marks is spoken in one synthesis, as SSML
//! with each mark a `<mark>` element named by its number, as NVDA's eSpeak
//! NG driver speaks it, so a sentence with a mark inside it keeps its
//! intonation and has no pause at the mark. eSpeak NG reports each mark as
//! an event carrying the sample it falls at, counted from the start of the
//! synthesis; the callback pushes the audio up to that sample, reports the
//! mark, and pushes the rest, so every mark is exact (decision D17). A
//! sequence with neither marks nor pitch changes is passed as plain UTF-8.
//!
//! Determinism. eSpeak NG adds noise from a pseudo-random generator it seeds
//! from the clock when it starts. The driver seeds it with a fixed value
//! instead, so a new process's speech depends only on what it is asked to
//! say: the same utterances with the same settings give the same samples.
//! (The generator's state, like the rest of eSpeak NG's, runs on from one
//! utterance to the next and survives the driver, so an utterance spoken
//! again later in the same process need not give the same samples.)
//!
//! Tier: Windows-specific, with eSpeak NG built from the vendored source and linked statically; the driver runs only inside the synthesizer host process (decision D18), on the host's one thread. Start reading at the driver's `speak`.
//!
//! - A process has one driver, because eSpeak NG keeps its state in globals; the driver refuses a second instance.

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

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_void};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use verbatim_audio::PcmFormat;
use verbatim_log::{self as log, Category};
use verbatim_speech::ssml::{Characters, Controls, ssml, strip_embedded};
use verbatim_speech::{
    IndexMark, Setting, SettingId, SettingValue, SpeechItem, SpeechSequence, SynthDriver,
    SynthError, SynthId, SynthSink,
};

/// The stable id of the eSpeak NG driver.
pub const ESPEAK_ID: &str = verbatim_speech::hosting::synth_ids::ESPEAK;

/// The data directory's name, looked for next to the executable.
const DATA_DIR: &str = "espeak-ng-data";

/// The size of eSpeak NG's path buffer on Windows, `_MAX_PATH`, in bytes
/// including the terminating NUL.
const MAX_PATH_BYTES: usize = 260;

/// The voice used until another is chosen: English.
const DEFAULT_VOICE: &str = "gmw/en";

/// The variant used until another is chosen, NVDA's default.
const DEFAULT_VARIANT: &str = "max";

/// The value of the variant setting that means no variant.
const NO_VARIANT: &str = "none";

/// Audio chunk length requested from eSpeak NG, in milliseconds: short, so
/// the first chunk arrives quickly and a cancel takes effect soon. This is
/// eSpeak NG's shortest; it raises any shorter request to it.
const CHUNK_MS: c_int = 60;

/// The seed of eSpeak NG's noise generator when the driver starts.
const NOISE_SEED: c_long = 1;

// From speak_lib.h.
const AUDIO_OUTPUT_SYNCHRONOUS: c_int = 2;
const ESPEAK_INITIALIZE_DONT_EXIT: c_int = 0x8000;
const ESPEAK_CHARS_UTF8: c_uint = 1;
/// `espeakSSML`: the text is SSML.
const ESPEAK_SSML: c_uint = 0x10;
/// `espeakENDPAUSE`: the last clause keeps its pause.
const ESPEAK_ENDPAUSE: c_uint = 0x1000;
const POS_CHARACTER: c_int = 1;
const EE_OK: c_int = 0;
const ESPEAK_EVENT_LIST_TERMINATED: c_int = 0;
const ESPEAK_EVENT_MARK: c_int = 3;
const ESPEAK_RATE: c_int = 1;
const ESPEAK_VOLUME: c_int = 2;
const ESPEAK_PITCH: c_int = 3;
const ESPEAK_RANGE: c_int = 4;
const ESPEAK_RATE_MINIMUM: i32 = 80;
const ESPEAK_RATE_MAXIMUM: i32 = 450;

/// `espeak_EVENT`; its type, sample, user data, and a mark's name are read
/// here.
#[repr(C)]
struct EspeakEvent {
    kind: c_int,
    unique_identifier: c_uint,
    text_position: c_int,
    length: c_int,
    audio_position: c_int,
    /// The sample the event falls at, counted from the start of the
    /// synthesis.
    sample: c_int,
    user_data: *mut c_void,
    id: EventId,
}

/// The `id` union of `espeak_EVENT`.
#[repr(C)]
union EventId {
    number: c_int,
    /// A mark's name, for a mark event.
    name: *const c_char,
    string: [c_char; 8],
}

/// `espeak_VOICE`.
#[repr(C)]
struct EspeakVoice {
    name: *const c_char,
    languages: *const c_char,
    identifier: *const c_char,
    gender: u8,
    age: u8,
    variant: u8,
    xx1: u8,
    score: c_int,
    spare: *mut c_void,
}

type SynthCallback = unsafe extern "C" fn(*mut i16, c_int, *mut EspeakEvent) -> c_int;

unsafe extern "C" {
    fn espeak_Initialize(
        output: c_int,
        buflength: c_int,
        path: *const c_char,
        options: c_int,
    ) -> c_int;
    fn espeak_SetSynthCallback(callback: SynthCallback);
    fn espeak_SetVoiceByName(name: *const c_char) -> c_int;
    fn espeak_SetParameter(parameter: c_int, value: c_int, relative: c_int) -> c_int;
    fn espeak_ListVoices(spec: *const EspeakVoice) -> *const *const EspeakVoice;
    fn espeak_Terminate() -> c_int;
    fn espeak_ng_SetRandSeed(seed: c_long) -> c_int;
    fn espeak_Synth(
        text: *const c_void,
        size: usize,
        position: c_uint,
        position_type: c_int,
        end_position: c_uint,
        flags: c_uint,
        unique_identifier: *mut c_uint,
        user_data: *mut c_void,
    ) -> c_int;
    /// Whether eSpeak NG takes a code point for a lower-case letter.
    fn ucd_islower(codepoint: u32) -> c_int;
    /// Whether eSpeak NG takes a code point for whitespace.
    fn ucd_isspace(codepoint: u32) -> c_int;
}

/// Whether this process already has an eSpeak NG driver.
static IN_USE: AtomicBool = AtomicBool::new(false);

/// One selectable voice or variant.
struct Choice {
    id: String,
    display_name: String,
}

/// The eSpeak NG synthesizer driver.
pub struct EspeakSynth {
    format: PcmFormat,
    voices: Vec<Choice>,
    variants: Vec<Choice>,
    voice: String,
    variant: String,
    rate: i32,
    pitch: i32,
    inflection: i32,
    volume: i32,
}

/// What the synthesis callback works on, for the length of one
/// `espeak_Synth` call.
struct Synthesis<'a> {
    sink: &'a mut dyn SynthSink,
    format: PcmFormat,
    stopped: bool,
    /// The samples eSpeak NG has handed over so far in this synthesis.
    delivered: usize,
    /// The marks reported so far, in order.
    reported: Vec<IndexMark>,
}

impl Synthesis<'_> {
    /// Pushes one chunk of audio, reporting each mark between the sample
    /// before it and the sample at it. `marks` are each mark's sample,
    /// counted from the start of the synthesis, in order.
    fn deliver(&mut self, samples: &[i16], marks: &[(usize, IndexMark)]) -> ControlFlow<()> {
        // The samples not yet pushed, which begin `start` samples into the
        // chunk.
        let mut rest = samples;
        let mut start = 0_usize;
        for &(sample, mark) in marks {
            let at = sample.saturating_sub(self.delivered);
            if at > samples.len() {
                log::handled!(
                    Category::Synthesizers,
                    mark = ?mark,
                    sample,
                    chunk_end = self.delivered.saturating_add(samples.len()),
                    "eSpeak NG placed a mark after the audio it came with; it is placed at the chunk's end"
                );
            }
            // A mark before the samples already pushed is reported where the
            // chunk stands, and one past its end at the end.
            let ahead = at.saturating_sub(start).min(rest.len());
            let (before, after) = rest.split_at(ahead);
            if !before.is_empty() {
                self.sink.push_pcm(self.format, before)?;
            }
            self.sink.index_reached(mark);
            self.reported.push(mark);
            rest = after;
            start = start.saturating_add(ahead);
        }
        self.delivered = self.delivered.saturating_add(samples.len());
        if !rest.is_empty() {
            self.sink.push_pcm(self.format, rest)?;
        }
        ControlFlow::Continue(())
    }
}

/// The marks among the events eSpeak NG gives with one chunk, each with its
/// sample counted from the start of the synthesis.
///
/// # Safety
///
/// `events` is eSpeak NG's event list for the current callback: non-null,
/// ending with a terminating event, each mark's name a NUL-terminated
/// string.
unsafe fn marks_in(events: *const EspeakEvent) -> Vec<(usize, IndexMark)> {
    let mut marks = Vec::new();
    let mut event = events;
    loop {
        // SAFETY: the list runs up to and including its terminating event.
        let current = unsafe { &*event };
        match current.kind {
            ESPEAK_EVENT_LIST_TERMINATED => break,
            ESPEAK_EVENT_MARK => {
                // SAFETY: a mark event's id is its name.
                let pointer = unsafe { current.id.name };
                // SAFETY: the name is a NUL-terminated string eSpeak NG owns.
                let name = unsafe { read_c(pointer) };
                match name.parse().ok().and_then(IndexMark::from_number) {
                    Some(mark) => {
                        marks.push((usize::try_from(current.sample).unwrap_or(0), mark));
                    }
                    None => {
                        log::defect!(
                            Category::Synthesizers,
                            %name, "eSpeak NG reported a mark this driver did not place"
                        );
                    }
                }
            }
            _ => {}
        }
        // SAFETY: the current event was not the terminator, so the next one
        // is within the list.
        event = unsafe { event.add(1) };
    }
    marks
}

/// Receives each chunk of audio from `espeak_Synth`.
unsafe extern "C" fn on_audio(wav: *mut i16, count: c_int, events: *mut EspeakEvent) -> c_int {
    if events.is_null() {
        return 0;
    }
    // SAFETY: the first event is always present, checked non-null above.
    let user_data = unsafe { (*events).user_data };
    if user_data.is_null() {
        return 0;
    }
    // SAFETY: eSpeak NG passes the user data given to `espeak_Synth` in
    // every event; the pointer is to the `Synthesis` alive for the whole
    // synchronous `espeak_Synth` call, and nothing else uses it meanwhile.
    let synthesis = unsafe { &mut *user_data.cast::<Synthesis<'_>>() };
    if synthesis.stopped {
        return 1;
    }
    let samples: &[i16] = match usize::try_from(count) {
        // SAFETY: `wav` holds `count` samples for the length of this call.
        Ok(count) if count > 0 && !wav.is_null() => unsafe {
            std::slice::from_raw_parts(wav, count)
        },
        // The end of the synthesis, or a chunk with no audio, which can
        // still carry marks.
        _ => &[],
    };
    // SAFETY: `events` is this callback's event list, checked non-null.
    let marks = unsafe { marks_in(events) };
    if samples.is_empty() && marks.is_empty() {
        return 0;
    }
    // A panic in the sink would abort the process at this C boundary; caught,
    // it stops the synthesis instead, as a sink asking to stop does.
    let pushed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        synthesis.deliver(samples, &marks)
    }));
    match pushed {
        Ok(ControlFlow::Continue(())) => 0,
        Ok(ControlFlow::Break(())) => {
            synthesis.stopped = true;
            1
        }
        Err(_) => {
            log::defect!(
                Category::Synthesizers,
                "an eSpeak NG audio sink panicked; the synthesis stops"
            );
            synthesis.stopped = true;
            1
        }
    }
}

/// The data directory: next to the executable when deployed, else where
/// this crate's build put it.
fn data_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(DATA_DIR)))
        .filter(|path| path.is_dir())
        .unwrap_or_else(|| PathBuf::from(env!("VERBATIM_ESPEAK_BUILD_DATA")))
}

fn unavailable(detail: impl Into<String>) -> SynthError {
    SynthError::Unavailable(detail.into())
}

fn c_string(text: &str) -> Result<CString, SynthError> {
    CString::new(text)
        .map_err(|error| SynthError::Synthesis(format!("the text has a NUL character: {error}")))
}

/// Reads a C string eSpeak NG owns, lossily.
///
/// # Safety
///
/// `pointer` is null or a NUL-terminated string valid for the call.
unsafe fn read_c(pointer: *const c_char) -> String {
    if pointer.is_null() {
        String::new()
    } else {
        // SAFETY: as the caller guarantees.
        unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned()
    }
}

/// Lists eSpeak NG's voices (`spec` null) or its variants (`spec` asking
/// for language "variant").
fn list(spec: Option<&EspeakVoice>) -> Vec<Choice> {
    let mut choices = Vec::new();
    // The returned array is null-terminated and owned by eSpeak NG, and is
    // read before the next call.
    // SAFETY: eSpeak NG is initialized; `spec` is null or a live voice
    // specification.
    let mut entry = unsafe { espeak_ListVoices(spec.map_or(std::ptr::null(), std::ptr::from_ref)) };
    // SAFETY: `entry` is non-null and within the null-terminated array.
    while !entry.is_null() && !unsafe { *entry }.is_null() {
        // SAFETY: as above.
        let element = unsafe { *entry };
        // SAFETY: the element is a non-null pointer to a voice eSpeak NG
        // owns.
        let voice = unsafe { &*element };
        choices.push(Choice {
            // eSpeak NG reports identifiers with the platform's path
            // separator (`gmw\en` on Windows); they are kept with `/`
            // so a saved setting means the same everywhere.
            // SAFETY: the voice's strings are null or NUL-terminated, owned
            // by eSpeak NG.
            id: unsafe { read_c(voice.identifier) }.replace('\\', "/"),
            // SAFETY: as above.
            display_name: unsafe { read_c(voice.name) },
        });
        // SAFETY: the element was not the terminator, so the next one is
        // within the array.
        entry = unsafe { entry.add(1) };
    }
    choices
}

/// Maps a 0 to 100 percent onto `min..=max`.
fn percent_to_param(percent: i32, min: i32, max: i32) -> i32 {
    min.saturating_add(max.saturating_sub(min).saturating_mul(percent) / 100)
}

impl EspeakSynth {
    /// Initializes eSpeak NG with the data next to the executable (or from
    /// the build), selecting English.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Unavailable`] when this process already has an
    /// eSpeak NG driver, or eSpeak NG cannot start with its data.
    pub fn new() -> Result<Self, SynthError> {
        Self::with_data(&data_path())
    }

    /// Initializes eSpeak NG with the data directory at `data`.
    ///
    /// # Errors
    ///
    /// As [`EspeakSynth::new`].
    pub fn with_data(data: &Path) -> Result<Self, SynthError> {
        if IN_USE.swap(true, Ordering::AcqRel) {
            return Err(unavailable("this process already has an eSpeak NG driver"));
        }
        let result = Self::initialize(data);
        if result.is_err() {
            IN_USE.store(false, Ordering::Release);
        }
        result
    }

    fn initialize(data: &Path) -> Result<Self, SynthError> {
        // eSpeak NG falls back to other places (an environment variable,
        // another eSpeak NG's registry entry) when its path does not hold
        // data; this one must, so nothing else is ever loaded.
        if !data.join("phontab").is_file() {
            return Err(unavailable(format!(
                "eSpeak NG's data is missing from {}",
                data.display()
            )));
        }
        // eSpeak NG reads its path with narrow `fopen`, so it must be
        // representable; it accepts the data directory itself.
        let path = c_string(&data.to_string_lossy()).map_err(|error| {
            unavailable(format!(
                "the eSpeak NG data path is not representable: {error}"
            ))
        })?;
        // eSpeak NG copies the path, with "/espeak-ng-data" appended, into a
        // buffer of `_MAX_PATH` bytes, NUL included. A longer path would be
        // cut short, fail its check, and send eSpeak NG on to the other
        // places, so it is refused here instead.
        if path
            .as_bytes()
            .len()
            .saturating_add("/espeak-ng-data".len())
            >= MAX_PATH_BYTES
        {
            return Err(unavailable(format!(
                "the eSpeak NG data path is too long: {}",
                data.display()
            )));
        }
        // SAFETY: a valid NUL-terminated path; DONT_EXIT makes a failure
        // return rather than end the process.
        let sample_rate = unsafe {
            espeak_Initialize(
                AUDIO_OUTPUT_SYNCHRONOUS,
                CHUNK_MS,
                path.as_ptr(),
                ESPEAK_INITIALIZE_DONT_EXIT,
            )
        };
        let sample_rate = u32::try_from(sample_rate)
            .ok()
            .and_then(std::num::NonZeroU32::new)
            .ok_or_else(|| {
                unavailable(format!(
                    "eSpeak NG could not start with its data at {}",
                    data.display()
                ))
            })?;
        // SAFETY: a valid callback for the life of the process.
        unsafe { espeak_SetSynthCallback(on_audio) };
        // SAFETY: eSpeak NG is initialized; the call only sets the noise
        // generator's state, which initializing seeded from the clock.
        unsafe { espeak_ng_SetRandSeed(NOISE_SEED) };

        let variant_spec_language = c"variant";
        let variant_spec = EspeakVoice {
            name: std::ptr::null(),
            languages: variant_spec_language.as_ptr(),
            identifier: std::ptr::null(),
            gender: 0,
            age: 0,
            variant: 0,
            xx1: 0,
            score: 0,
            spare: std::ptr::null_mut(),
        };
        let mut variants = vec![Choice {
            id: NO_VARIANT.to_owned(),
            display_name: "None".to_owned(),
        }];
        variants.extend(list(Some(&variant_spec)).into_iter().map(|variant| {
            Choice {
                // Variant identifiers are paths such as `!v/max`; the name
                // eSpeak NG accepts after a `+` is the file name.
                id: variant
                    .id
                    .rsplit('/')
                    .next()
                    .unwrap_or(&variant.id)
                    .to_owned(),
                display_name: variant.display_name,
            }
        }));
        let mut synth = Self {
            format: PcmFormat::mono(sample_rate),
            voices: list(None),
            variants,
            voice: DEFAULT_VOICE.to_owned(),
            variant: DEFAULT_VARIANT.to_owned(),
            rate: 50,
            pitch: 50,
            inflection: 80,
            volume: 100,
        };
        let Some(first) = synth.voices.first() else {
            return Err(unavailable("eSpeak NG found no voices in its data"));
        };
        if !synth.voices.iter().any(|voice| voice.id == synth.voice) {
            synth.voice.clone_from(&first.id);
        }
        if !synth
            .variants
            .iter()
            .any(|variant| variant.id == synth.variant)
        {
            NO_VARIANT.clone_into(&mut synth.variant);
        }
        synth.apply_voice()?;
        synth.apply_parameters();
        Ok(synth)
    }

    /// Gives eSpeak NG the selected voice and variant.
    fn apply_voice(&self) -> Result<(), SynthError> {
        Self::select(&self.voice, &self.variant)
    }

    /// Gives eSpeak NG `voice` with `variant`.
    fn select(voice: &str, variant: &str) -> Result<(), SynthError> {
        let voice = voice.replace('/', std::path::MAIN_SEPARATOR_STR);
        let name = if variant == NO_VARIANT {
            voice
        } else {
            format!("{voice}+{variant}")
        };
        let name = c_string(&name)?;
        // SAFETY: a valid NUL-terminated name.
        match unsafe { espeak_SetVoiceByName(name.as_ptr()) } {
            EE_OK => Ok(()),
            error => Err(SynthError::Setting(format!(
                "eSpeak NG refused voice {}: error {error}",
                name.to_string_lossy()
            ))),
        }
    }

    /// Gives eSpeak NG the rate, pitch, inflection, and volume, which a
    /// voice change resets.
    fn apply_parameters(&self) {
        let parameters = [
            (
                ESPEAK_RATE,
                percent_to_param(self.rate, ESPEAK_RATE_MINIMUM, ESPEAK_RATE_MAXIMUM),
            ),
            (ESPEAK_PITCH, self.pitch),
            (ESPEAK_RANGE, self.inflection),
            (ESPEAK_VOLUME, self.volume),
        ];
        for (parameter, value) in parameters {
            // SAFETY: plain values within eSpeak NG's documented ranges.
            unsafe {
                espeak_SetParameter(parameter, value, 0);
            }
        }
    }
}

impl Drop for EspeakSynth {
    fn drop(&mut self) {
        // Initialize and terminate are eSpeak NG's supported cycle, so a
        // later driver in the same process can start it again (though not
        // from a clean state: some of its globals survive).
        // SAFETY: eSpeak NG was initialized by this driver, the only one.
        unsafe {
            espeak_Terminate();
        }
        IN_USE.store(false, Ordering::Release);
    }
}

/// Validates and stores a 0 to 100 percent setting.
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

impl SynthDriver for EspeakSynth {
    fn id(&self) -> SynthId {
        SynthId::new(ESPEAK_ID)
    }

    fn settings(&self) -> Vec<Setting> {
        let options = |choices: &[Choice]| {
            choices
                .iter()
                .map(|choice| (choice.id.clone(), choice.display_name.clone()))
                .collect()
        };
        let choices = [
            Setting::choice("voice", "setting-voice", options(&self.voices), &self.voice),
            Setting::choice(
                "variant",
                "setting-variant",
                options(&self.variants),
                &self.variant,
            ),
        ];
        let numbers = [
            Setting::standard_number("rate", "setting-rate", self.rate),
            Setting::standard_number("pitch", "setting-pitch", self.pitch),
            Setting::standard_number("inflection", "setting-inflection", self.inflection),
            Setting::standard_number("volume", "setting-volume", self.volume),
        ];
        choices.into_iter().flatten().chain(numbers).collect()
    }

    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError> {
        match (id.0.as_str(), value) {
            ("voice", SettingValue::Choice(choice)) => {
                if !self.voices.iter().any(|voice| voice.id == choice) {
                    return Err(SynthError::Setting(format!("unknown voice {choice}")));
                }
                // Stored only once eSpeak NG has taken it, so a refused
                // voice never becomes the one reported or restored.
                Self::select(&choice, &self.variant)?;
                self.voice = choice;
            }
            ("variant", SettingValue::Choice(choice)) => {
                if !self.variants.iter().any(|variant| variant.id == choice) {
                    return Err(SynthError::Setting(format!("unknown variant {choice}")));
                }
                Self::select(&self.voice, &choice)?;
                self.variant = choice;
            }
            ("rate", SettingValue::Number(number)) => set_percent(&mut self.rate, number)?,
            ("pitch", SettingValue::Number(number)) => set_percent(&mut self.pitch, number)?,
            ("inflection", SettingValue::Number(number)) => {
                set_percent(&mut self.inflection, number)?;
            }
            ("volume", SettingValue::Number(number)) => set_percent(&mut self.volume, number)?,
            (other, _) => {
                return Err(SynthError::Setting(format!(
                    "unknown or mistyped setting {other}"
                )));
            }
        }
        self.apply_parameters();
        Ok(())
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        let pieces = syntheses(&sequence.items);
        for (index, items) in pieces.iter().enumerate() {
            let last = index.saturating_add(1) == pieces.len();
            if sink.is_cancelled() {
                break;
            }
            // A piece that ends at a sentence end, before a mark, keeps the
            // pause eSpeak NG gives a sentence end within one synthesis.
            if self.synthesize(items, sink, !last)?.is_break() {
                break;
            }
        }
        Ok(())
    }
}

impl EspeakSynth {
    /// Speaks `items` in one call to eSpeak NG, with the pause after its
    /// last clause when `end_pause`. Breaks when the sink stopped it.
    fn synthesize(
        &self,
        items: &[SpeechItem],
        sink: &mut dyn SynthSink,
        end_pause: bool,
    ) -> Result<ControlFlow<()>, SynthError> {
        let marks: Vec<IndexMark> = items
            .iter()
            .filter_map(|item| match item {
                SpeechItem::Mark(mark) => Some(*mark),
                SpeechItem::Text(_)
                | SpeechItem::Character(_)
                | SpeechItem::Break { .. }
                | SpeechItem::Pitch(_)
                | SpeechItem::Sound(_) => None,
            })
            .collect();
        // U+0001 is deleted on both paths, so text cannot give eSpeak NG an
        // embedded command. The plain path is given without eSpeak NG's
        // SSML flag, under which alone it reads entities, so it is not
        // escaped.
        let plain: String = items
            .iter()
            .filter_map(SpeechItem::words)
            .map(|words| strip_embedded(&words).into_owned())
            .collect();
        if plain.trim().is_empty() {
            // Nothing to hear: the marks all stand where the silence is.
            for mark in marks {
                sink.index_reached(mark);
            }
            return Ok(ControlFlow::Continue(()));
        }
        // Marks, pitch changes, characters and breaks are spoken within the one
        // synthesis, as SSML, as NVDA's eSpeak NG driver speaks them
        // (`nvda/source/synthDrivers/espeak.py` 193 to 222); otherwise the
        // text is plain.
        let markup = items.iter().any(|item| match item {
            SpeechItem::Mark(_)
            | SpeechItem::Pitch(_)
            | SpeechItem::Character(_)
            | SpeechItem::Break { .. } => true,
            SpeechItem::Text(_) | SpeechItem::Sound(_) => false,
        });
        let pitch = self.pitch;
        let (text, mut flags) = if markup {
            // The new pitch as a percentage of the configured one (0 to
            // 100), as NVDA's driver gives it, so 50 raised by 30 is 160%.
            // The divisor is at least 1, so the division cannot fail.
            let percent = |offset: i32| {
                pitch
                    .saturating_add(offset)
                    .clamp(0, 100)
                    .saturating_mul(100)
                    .div_euclid(pitch.max(1))
            };
            (
                ssml(items, Controls::Keep, Characters::Spelled, percent),
                ESPEAK_CHARS_UTF8 | ESPEAK_SSML,
            )
        } else {
            (plain, ESPEAK_CHARS_UTF8)
        };
        if end_pause {
            flags |= ESPEAK_ENDPAUSE;
        }
        let text = c_string(&text)?;
        let mut synthesis = Synthesis {
            sink,
            format: self.format,
            stopped: false,
            delivered: 0,
            reported: Vec::with_capacity(marks.len()),
        };
        // SAFETY: `text` is NUL-terminated UTF-8 alive for the call;
        // `synthesis` outlives it, and the synchronous call delivers every
        // callback before it returns.
        let result = unsafe {
            espeak_Synth(
                text.as_ptr().cast(),
                text.as_bytes_with_nul().len(),
                0,
                POS_CHARACTER,
                0,
                flags,
                std::ptr::null_mut(),
                (&raw mut synthesis).cast(),
            )
        };
        if result != EE_OK {
            return Err(SynthError::Synthesis(format!(
                "eSpeak NG failed: error {result}"
            )));
        }
        // A synthesis that ran to its end reported every mark, in order; one
        // missing would leave whatever waits for it waiting.
        if synthesis.stopped {
            return Ok(ControlFlow::Break(()));
        }
        if synthesis.reported != marks {
            return Err(SynthError::Synthesis(format!(
                "eSpeak NG reported marks {:?} for marks {marks:?}",
                synthesis.reported
            )));
        }
        Ok(ControlFlow::Continue(()))
    }
}

/// Divides a sequence's items into the pieces eSpeak NG speaks in one call
/// each: the whole sequence, except that a new piece starts where eSpeak NG
/// would drop what a tag says.
///
/// A tag straight after a full stop, or after whitespace that follows one,
/// makes eSpeak NG wait for the next character that is not whitespace. A
/// lower-case letter runs the sentence on. Anything else ends the clause at
/// the full stop and discards what the tags since then wrote: a mark, a
/// change of pitch, a character to be spelled (`ReadClause`'s
/// `end_clause_after_tag` in eSpeak NG's `readclause.c`; true up to at least
/// its master in October 2026). As the sentence ends there anyway, ending
/// the call there, with its end pause, costs nothing that is heard. No other
/// punctuation waits, and at a break or the end of the text nothing is
/// dropped. A pitch change in force at a division is repeated at the start
/// of the next piece.
fn syntheses(items: &[SpeechItem]) -> Vec<Vec<SpeechItem>> {
    let mut pieces = Vec::new();
    let mut piece = Vec::new();
    // Only whitespace and tags stand between the last full stop and here.
    let mut full_stop = false;
    let mut pitch = 0;
    let mut rest = items;
    while let Some((item, after)) = rest.split_first() {
        let tag = match item {
            SpeechItem::Mark(_) | SpeechItem::Pitch(_) | SpeechItem::Character(_) => true,
            SpeechItem::Text(_) | SpeechItem::Break { .. } | SpeechItem::Sound(_) => false,
        };
        if full_stop && tag && ends_the_clause(rest) {
            pieces.push(std::mem::take(&mut piece));
            if pitch != 0 {
                piece.push(SpeechItem::Pitch(pitch));
            }
            full_stop = false;
        }
        match item {
            SpeechItem::Text(text) => {
                let text = strip_embedded(text);
                let text = text.trim_end_matches(is_space);
                if !text.is_empty() {
                    full_stop = text.ends_with('.');
                }
            }
            SpeechItem::Pitch(offset) => pitch = *offset,
            // A full stop that is spelled ends no clause.
            SpeechItem::Character(_) | SpeechItem::Break { .. } => full_stop = false,
            SpeechItem::Mark(_) | SpeechItem::Sound(_) => {}
        }
        piece.push(item.clone());
        rest = after;
    }
    pieces.push(piece);
    pieces
}

/// Whether eSpeak NG ends the clause at a full stop that the tag at the start
/// of `rest` follows, by what is said next.
fn ends_the_clause(rest: &[SpeechItem]) -> bool {
    for item in rest {
        match item {
            SpeechItem::Text(text) => {
                if let Some(next) = text.chars().find(|&next| !is_space(next)) {
                    // SAFETY: a pure lookup, for any code point.
                    return unsafe { ucd_islower(u32::from(next)) } == 0;
                }
            }
            SpeechItem::Character(_) => return true,
            SpeechItem::Break { .. } => return false,
            SpeechItem::Mark(_) | SpeechItem::Pitch(_) | SpeechItem::Sound(_) => {}
        }
    }
    false
}

/// Whether eSpeak NG takes `character` for whitespace, which a no-break
/// space is not.
fn is_space(character: char) -> bool {
    // SAFETY: a pure lookup, for any code point.
    unsafe { ucd_isspace(u32::from(character)) != 0 }
}

#[cfg(test)]
mod tests {
    use verbatim_model::SpeechMark;

    use super::*;

    /// A mark within a sentence stays in its synthesis, as does one at a full
    /// stop that a lower-case letter, a break or nothing follows. One after a
    /// full stop that anything else follows starts the next synthesis, with
    /// whitespace between or not, and with the pitch change in force.
    #[test]
    fn a_synthesis_ends_at_a_full_stop_whose_mark_would_be_dropped() {
        let text = |text: &str| SpeechItem::Text(text.to_owned());
        let mark = |number| SpeechItem::Mark(IndexMark::Speech(SpeechMark(number)));
        let items = vec![
            mark(1),
            text("The quick, e.g. "),
            mark(2),
            text("brown fox."),
            SpeechItem::Break { milliseconds: 100 },
            mark(3),
            SpeechItem::Pitch(30),
            text("B."),
            text(" "),
            mark(4),
            mark(5),
            text("2 of 5."),
            mark(6),
            text(" "),
        ];
        assert_eq!(
            syntheses(&items),
            vec![
                items[..9].to_vec(),
                [&[SpeechItem::Pitch(30)], &items[9..]].concat(),
            ]
        );
    }
}
