//! Sounds in the speech pipeline: a sound
//! item placed in the speech stream reaches the mixer at its place, between
//! the words around it, without the synthesizer ever seeing it; the queued
//! text names it; and an event with no sound to play is spoken instead.

// Test code may panic, index, cast and compute freely.
#![allow(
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
    clippy::unwrap_used
)]

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};
use verbatim_recording::recorder::testing::by;

use verbatim_audio::{
    AudioDevice, AudioError, AudioTap, DeviceEvents, DeviceFormat, MixerBuilder, OpenError, OpenOn,
    Refusal, SilentDevice, SilentWake, Sound,
};
use verbatim_config::{
    Indication, IndicationSetting, Presentation, SoundSource, Theme, ThemeOptions,
};
use verbatim_model::{
    Earcon, Origin, SegmentContent, SpeechMark, SpeechPriority, TextFormat, TraceId, Utterance,
    UtteranceEnding, UtteranceId, UtteranceSegment,
};
use verbatim_recording::files::Disk;
use verbatim_speech::{
    ActiveTheme, EarconHeard, Renderer, SettingId, SettingValue, SpeakToken, SpeechEvents,
    SpeechFault, SpeechItem, SpeechManager, SpeechManagerConfig, SpeechSettingsStore, SynthDriver,
    SynthId, SynthRegistry,
};
use verbatim_synth_capture::{CaptureLog, CaptureSynth};
use verbatim_test_temp::TempFolder;

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

const STEP_TIMEOUT: Duration = Duration::from_secs(5);

/// The level of the test's sound, far above the capture synth's tone.
const LOUD: i16 = 30_000;

/// How many frames the test's sound lasts, at the silent device's rate.
const SOUND_FRAMES: usize = 480;

/// A value the pipeline's threads change and a test waits on.
#[derive(Default)]
struct Watched<T> {
    value: Mutex<T>,
    changed: Condvar,
}

impl<T: Clone> Watched<T> {
    fn update(&self, change: impl FnOnce(&mut T)) {
        change(&mut self.value.lock().unwrap());
        self.changed.notify_all();
    }

    /// Waits until `done` holds of the value, then returns it. Fails, naming
    /// `what` it waited for, at [`STEP_TIMEOUT`].
    fn wait_until(&self, what: &str, done: impl Fn(&T) -> bool) -> T {
        let (value, timeout) = self
            .changed
            .wait_timeout_while(self.value.lock().unwrap(), STEP_TIMEOUT, |value| {
                !done(value)
            })
            .unwrap();
        assert!(!timeout.timed_out(), "waited {STEP_TIMEOUT:?} for {what}");
        value.clone()
    }

    fn get(&self) -> T {
        self.value.lock().unwrap().clone()
    }
}

#[derive(Default)]
struct Recorder {
    queued: Mutex<Vec<String>>,
    marks: Mutex<Vec<SpeechMark>>,
    endings: Watched<Vec<(UtteranceId, UtteranceEnding)>>,
    sounds: Mutex<Vec<Indication>>,
    /// Each fault, as a recording writes it.
    faults: Mutex<Vec<serde_json::Value>>,
    /// Each pause and resume reported.
    pauses: Watched<Vec<bool>>,
}

impl Recorder {
    /// Waits until `id` has ended, then returns every ending so far.
    fn endings_through(&self, id: UtteranceId) -> Vec<(UtteranceId, UtteranceEnding)> {
        self.endings
            .wait_until(&format!("the ending of {id:?}"), |endings| {
                endings.iter().any(|(utterance, _)| *utterance == id)
            })
    }
}

impl SpeechEvents for Recorder {
    fn fault(&self, fault: &SpeechFault<'_>) {
        let fault = serde_json::to_value(fault).expect("plain data");
        self.faults.lock().unwrap().push(fault);
    }

    fn speech_paused(&self, paused: bool, _: Instant) {
        self.pauses.update(|pauses| pauses.push(paused));
    }

    fn sound_played(&self, indication: Indication, _: Instant) {
        self.sounds.lock().unwrap().push(indication);
    }

    fn utterance_queued(&self, _: UtteranceId, _: TraceId, text: &str, _: Instant) {
        self.queued.lock().unwrap().push(text.to_owned());
    }

    fn audio_started(&self, _: UtteranceId, _: TraceId, _: bool, _: Instant) {}

    fn mark_reached(&self, _: UtteranceId, _: TraceId, mark: SpeechMark, _: Instant) {
        self.marks.lock().unwrap().push(mark);
    }

    fn utterance_ended(
        &self,
        utterance: UtteranceId,
        _: TraceId,
        ending: &UtteranceEnding,
        _: Instant,
    ) {
        self.endings
            .update(|endings| endings.push((utterance, ending.clone())));
    }
}

/// Keeps one channel of everything the mixer played.
#[derive(Clone, Default)]
struct Tap {
    frames: Arc<Watched<Vec<f32>>>,
}

impl AudioTap for Tap {
    fn played(&mut self, samples: &[f32], format: DeviceFormat) {
        let channels = usize::from(format.channels.get());
        self.frames
            .update(|frames| frames.extend(samples.iter().step_by(channels)));
    }
}

/// Whether a frame is the test's sound, far above any speech.
fn is_loud(frame: f32) -> bool {
    frame.abs() > 0.8
}

fn loud_count(frames: &[f32]) -> usize {
    frames.iter().filter(|frame| is_loud(**frame)).count()
}

/// A speech section with nothing saved, which saves nothing.
struct NoSettings;

impl SpeechSettingsStore for NoSettings {
    fn saved(&self, _: &SynthId) -> Vec<(SettingId, SettingValue)> {
        Vec::new()
    }

    fn persist(&mut self, _: &SynthId, _: bool, _: &[(SettingId, SettingValue)]) {}
}

struct Harness {
    manager: SpeechManager,
    /// Of the built-in default theme with no sound files found.
    renderer: Renderer,
    token: SpeakToken,
    log: CaptureLog,
    recorder: Arc<Recorder>,
    tap: Tap,
}

fn harness() -> Harness {
    harness_on(MixerBuilder::silent())
}

fn harness_on(mut mixer: MixerBuilder) -> Harness {
    let log: CaptureLog = CaptureSynth::new().log();
    let log_for_factory = Arc::clone(&log);
    let mut registry = SynthRegistry::new();
    registry.register(
        SynthId::new("capture"),
        "Capture synth",
        Box::new(move |_| {
            Ok(
                Box::new(CaptureSynth::with_log(Arc::clone(&log_for_factory)))
                    as Box<dyn SynthDriver>,
            )
        }),
    );
    let tap = Tap::default();
    mixer.tap(Box::new(tap.clone()));
    let recorder = Arc::new(Recorder::default());
    let (manager, token, _sounds) = SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new("capture"),
        settings: Box::new(NoSettings),
        mixer,
        events: Arc::clone(&recorder) as Arc<dyn SpeechEvents>,
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .expect("pipeline starts");
    let theme = ActiveTheme::new(Theme::builtin_default(), |_| None, ThemeOptions::default());
    Harness {
        manager,
        renderer: Renderer::new(theme, None),
        token,
        log,
        recorder,
        tap,
    }
}

impl Harness {
    fn say(&mut self, utterance: Utterance) -> UtteranceId {
        let handed = self.renderer.speak(utterance, None);
        let id = handed.id();
        self.manager.say(&self.token, handed, None, &by());
        id
    }

    /// `earcon` as the renderer reports it, to wait on.
    fn play_heard(&mut self, earcon: Earcon) -> EarconHeard {
        let event = self.renderer.event(earcon, TRACE, &by());
        let mut heard = self.manager.heard();
        if let Some(sound) = event.sound {
            self.manager.play(&mut self.token, sound, Some(&mut heard));
        }
        if let Some(words) = event.words {
            self.manager
                .say(&self.token, words, Some(&mut heard), &by());
        }
        heard
    }
}

fn plain(text: &str) -> Utterance {
    Utterance {
        trace_id: TRACE,
        priority: SpeechPriority::Queued,
        segments: vec![UtteranceSegment::text(text)],
        source: None,
        say_all: false,
    }
}

#[test]
fn a_sound_plays_at_its_place_between_the_words_and_the_synth_never_sees_it() {
    // A theme that reports a spelling error by the loud sound alone.
    let mut harness = harness();
    let (folder, wav) = loud_wav("spelling");
    let mut theme = Theme::new("sounded", "Sounded");
    theme.indications.insert(
        Indication::SpellingError,
        IndicationSetting {
            report: Presentation::Sound,
            sound: Some(SoundSource::File("loud.wav".to_owned())),
            ..IndicationSetting::default()
        },
    );
    harness.renderer.switch(ActiveTheme::new(
        theme,
        |_| Sound::from_wav_file(&mut Disk, &wav).transpose(),
        ThemeOptions::default(),
    ));
    drop(folder);
    let id = harness.say(Utterance {
        trace_id: TRACE,
        priority: SpeechPriority::Queued,
        segments: vec![
            UtteranceSegment::text("the"),
            UtteranceSegment::new(SegmentContent::Format(TextFormat::SpellingError)),
            UtteranceSegment::text("wrold"),
        ],
        source: None,
        say_all: false,
    });

    // The utterance ends once its own audio has played, and the sound,
    // which may play on past that, plays whole.
    assert_eq!(
        harness.recorder.endings_through(id),
        [(id, UtteranceEnding::Completed)]
    );
    let heard = harness.tap.frames.wait_until("the whole sound", |frames| {
        loud_count(frames) >= SOUND_FRAMES
    });

    // The sound starts after the first word's audio, as one unbroken run,
    // and the second word's audio is mixed under it: until the utterance
    // is finished, the mixer mixes a sound only alongside the utterance's
    // own audio (`Source::sound`), so all of the word, which is shorter
    // than the sound, is heard at its place under the sound, and none of it
    // after the run, however the word's synthesis and playback interleave. The few frames the
    // resampler still held of the first word when the sound was placed come
    // after the sound's start too (`Source::mark`).
    let first_loud = heard
        .iter()
        .position(|frame| is_loud(*frame))
        .expect("the sound played");
    assert!(first_loud > 0, "the first word was heard before the sound");
    assert!(
        heard[..first_loud].iter().all(|frame| *frame != 0.0),
        "the first word's audio runs up to the sound: {:?}",
        &heard[..first_loud]
    );

    let sound_alone = f32::from(LOUD) / 32_768.0;
    let run = &heard[first_loud..first_loud + SOUND_FRAMES];
    assert!(run.iter().all(|frame| is_loud(*frame)), "one unbroken run");
    assert!(
        run.iter().any(|frame| (frame - sound_alone).abs() > 1e-6),
        "the second word is mixed under the sound"
    );
    assert!(
        heard[first_loud + SOUND_FRAMES..]
            .iter()
            .all(|frame| *frame == 0.0),
        "nothing of the second word comes after the sound: {:?}",
        &heard[first_loud + SOUND_FRAMES..]
    );

    // A later utterance is heard to its end, so anything the first left
    // playing, such as the sound placed a second time, has played by then.
    let after = harness.say(plain("after"));
    assert_eq!(
        harness.recorder.endings_through(after),
        [
            (id, UtteranceEnding::Completed),
            (after, UtteranceEnding::Completed)
        ]
    );
    assert_eq!(
        *harness.recorder.queued.lock().unwrap(),
        ["the sound: spelling-error wrold", "after"],
        "the queued text names the sound in its place"
    );

    // The synthesizer was asked for the words on either side of the sound,
    // and never for the sound or the mark standing for it.
    let synthesized: Vec<Vec<SpeechItem>> = harness
        .log
        .lock()
        .unwrap()
        .iter()
        .map(|record| record.sequence.items.clone())
        .collect();
    assert_eq!(
        synthesized,
        [
            vec![SpeechItem::Text("the".to_owned())],
            vec![SpeechItem::Text("wrold".to_owned())],
            vec![SpeechItem::Text("after".to_owned())]
        ]
    );
    assert_eq!(*harness.recorder.marks.lock().unwrap(), []);

    // The sound played once.
    assert_eq!(
        loud_count(&harness.tap.frames.get()),
        SOUND_FRAMES,
        "the sound played once"
    );
}

#[test]
fn an_event_without_a_sound_to_play_is_spoken_instead() {
    // The harness's theme is the default theme with no sound files found,
    // so browse mode, a sound in the default theme, is spoken.
    let mut harness = harness();
    let event = harness.renderer.event(Earcon::BrowseMode, TRACE, &by());
    assert_eq!(event.sound, None);
    let words = event.words.expect("it is spoken");
    harness.manager.say(&harness.token, words, None, &by());
    let endings = harness
        .recorder
        .endings
        .wait_until("an ending", |endings| !endings.is_empty());
    assert_eq!(
        endings
            .iter()
            .map(|(_, ending)| ending.clone())
            .collect::<Vec<_>>(),
        [UtteranceEnding::Completed]
    );
    assert_eq!(*harness.recorder.queued.lock().unwrap(), ["browse mode"]);
    assert_eq!(*harness.recorder.sounds.lock().unwrap(), []);
}

/// A folder of its own for the test `name`, and in it a WAV file of the
/// loud test sound, at 48 kHz.
fn loud_wav(name: &str) -> (TempFolder, std::path::PathBuf) {
    let dir = TempFolder::new(&format!("speech-sounds-{name}"));
    let path = dir.join("loud.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create the WAV");
    for _ in 0..SOUND_FRAMES {
        writer.write_sample(LOUD).expect("write a sample");
    }
    writer.finalize().expect("finish the WAV");
    (dir, path)
}

#[test]
fn waiting_for_an_event_returns_once_its_sound_has_played_to_its_end() {
    let mut harness = harness();
    let (folder, wav) = loud_wav("exit");
    harness.renderer.switch(ActiveTheme::new(
        Theme::builtin_default(),
        |_| Sound::from_wav_file(&mut Disk, &wav).transpose(),
        ThemeOptions::default(),
    ));
    assert!(
        harness
            .play_heard(Earcon::Exit)
            .wait_until(Instant::now() + STEP_TIMEOUT),
        "the exit sound is heard within the bound"
    );
    assert_eq!(
        loud_count(&harness.tap.frames.get()),
        SOUND_FRAMES,
        "all of the sound played before it returned"
    );
    assert_eq!(
        *harness.recorder.sounds.lock().unwrap(),
        [Indication::Exit],
        "the sound is reported as played"
    );
    assert!(
        harness.recorder.queued.lock().unwrap().is_empty(),
        "and nothing is spoken"
    );
    drop(harness);
    drop(folder);
}

#[test]
fn waiting_for_an_event_without_a_sound_returns_once_its_words_are_heard() {
    // No sounds loaded: the exit sound is spoken instead.
    let mut harness = harness();
    assert!(
        harness
            .play_heard(Earcon::Exit)
            .wait_until(Instant::now() + STEP_TIMEOUT)
    );
    let endings: Vec<UtteranceEnding> = harness
        .recorder
        .endings
        .get()
        .iter()
        .map(|(_, ending)| ending.clone())
        .collect();
    assert_eq!(
        endings,
        [UtteranceEnding::Completed],
        "the words were heard in full before it returned"
    );
    assert_eq!(
        *harness.recorder.queued.lock().unwrap(),
        ["Exiting Verbatim"]
    );
}

/// A silent device whose first wait stands until its gate is dropped, so that the
/// audio thread takes no more sounds from their lane.
struct Stalled {
    device: SilentDevice,
    gate: mpsc::Receiver<()>,
}

impl AudioDevice for Stalled {
    fn open(&mut self, on: OpenOn) -> Result<DeviceFormat, OpenError> {
        self.device.open(on)
    }
    fn refuse(&mut self, refusal: Refusal) {
        self.device.refuse(refusal);
    }
    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        self.device.queued_frames()
    }
    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.device.write(samples)
    }
    fn start(&mut self) -> Result<(), AudioError> {
        self.device.start()
    }
    fn stop(&mut self) {
        self.device.stop();
    }
    fn wait(&mut self, timeout: Duration) -> Result<(), AudioError> {
        // Nothing is ever sent: it ends as the gate is dropped.
        let _ = self.gate.recv();
        self.device.wait(timeout)
    }
}

/// A theme that reports the exit by the sound `exit.wav` alone.
fn exit_by_sound() -> Theme {
    let mut theme = Theme::new("sounded", "Sounded");
    theme.indications.insert(
        Indication::Exit,
        IndicationSetting {
            report: Presentation::Sound,
            sound: Some(SoundSource::File("exit.wav".to_owned())),
            ..IndicationSetting::default()
        },
    );
    theme
}

/// An event's sound that the mixer has no room for is told as a fault, by the
/// number its line has and why, and not as played; whoever waits for it is not
/// kept.
#[test]
fn an_events_sound_the_mixer_refuses_is_told_and_not_waited_for() {
    let (gate, held) = mpsc::channel::<()>();
    let wake = SilentWake::default();
    let device = wake.clone();
    let mixer = MixerBuilder::new(Box::new(wake), move || {
        Box::new(Stalled {
            device: SilentDevice::waking(device),
            gate: held,
        })
    });
    let mut harness = harness_on(mixer);
    // Dropped before the harness, whose mixer ends only once the audio thread runs.
    let gate = gate;
    harness.renderer.switch(ActiveTheme::new(
        exit_by_sound(),
        |file| (file == "exit.wav").then(|| Sound::tone(440, 10)),
        ThemeOptions::default(),
    ));
    let mut played = 0;
    let (id, refused) = loop {
        assert!(played < 1_000, "the lane is never full");
        let event = harness.renderer.event(Earcon::Exit, TRACE, &by());
        let sound = event.sound.expect("a sound");
        let line = serde_json::to_value(&sound).expect("plain data");
        let mut heard = harness.manager.heard();
        harness
            .manager
            .play(&mut harness.token, sound, Some(&mut heard));
        if !harness.recorder.faults.lock().unwrap().is_empty() {
            break (line["id"].clone(), heard);
        }
        played += 1;
    };
    assert_eq!(
        *harness.recorder.faults.lock().unwrap(),
        [serde_json::json!({"SoundUnplayed": {
            "utterance": id,
            "indication": "exit",
            "why": "audio stream error: the mixer's lane is full"
        }})]
    );
    assert_eq!(harness.recorder.sounds.lock().unwrap().len(), played);
    assert!(
        refused.wait_until(Instant::now() + STEP_TIMEOUT),
        "a sound that was refused is not waited for"
    );
    drop(gate);
}

/// A silent device each open of which stands until the test says what it comes
/// to, and which asks for another when the test does.
struct Told {
    device: SilentDevice,
    opens: mpsc::Receiver<Result<(), OpenError>>,
    asked: Arc<AtomicBool>,
}

impl AudioDevice for Told {
    fn open(&mut self, on: OpenOn) -> Result<DeviceFormat, OpenError> {
        self.asked.store(false, Ordering::SeqCst);
        let told = self.opens.recv_timeout(STEP_TIMEOUT);
        told.expect("the test says what the open comes to")?;
        self.device.open(on)
    }
    fn refuse(&mut self, refusal: Refusal) {
        self.device.refuse(refusal);
    }
    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        self.device.queued_frames()
    }
    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.device.write(samples)
    }
    fn start(&mut self) -> Result<(), AudioError> {
        self.device.start()
    }
    fn stop(&mut self) {
        self.device.stop();
    }
    fn wait(&mut self, timeout: Duration) -> Result<(), AudioError> {
        self.device.wait(timeout)
    }
    fn needs_reopen(&self) -> Option<OpenOn> {
        self.asked
            .load(Ordering::SeqCst)
            .then_some(OpenOn::Evidence)
    }
}

/// With no audio device, speech and an event's sound that waited for one, and
/// speech said after, each fail once, their marks not reached; the pause that
/// held them ends; and what is said once a device has opened is heard.
#[test]
fn with_no_device_speech_and_sounds_fail_and_what_is_said_after_one_opens_is_heard() {
    let (say, opens) = mpsc::channel();
    let asked = Arc::new(AtomicBool::new(false));
    let wake = SilentWake::default();
    let (device, asks) = (wake.clone(), Arc::clone(&asked));
    let waker = wake.waker();
    let mut harness = harness_on(MixerBuilder::new(Box::new(wake), move || {
        Box::new(Told {
            device: SilentDevice::waking(device),
            opens,
            asked: asks,
        })
    }));
    harness.renderer.switch(ActiveTheme::new(
        exit_by_sound(),
        |file| (file == "exit.wav").then(|| Sound::tone(440, 10)),
        ThemeOptions::default(),
    ));

    let marked = |text: &str| Utterance {
        segments: vec![
            UtteranceSegment::text(text),
            UtteranceSegment {
                content: SegmentContent::Mark(SpeechMark(1)),
                ..UtteranceSegment::text("")
            },
        ],
        ..plain(text)
    };
    let sound = harness.play_heard(Earcon::Exit);
    let held = harness.say(marked("held"));
    let waiting = harness.say(marked("waiting"));
    assert!(harness.manager.control().toggle_pause());
    assert_eq!(
        harness
            .recorder
            .pauses
            .wait_until("the pause", |p| !p.is_empty()),
        [true]
    );
    assert_eq!(harness.recorder.endings.get(), []);

    say.send(Err(OpenError::NoDevice("unplugged".to_owned())))
        .unwrap();
    assert!(sound.wait_until(Instant::now() + STEP_TIMEOUT));
    let failed = || UtteranceEnding::Failed("no audio device can play".to_owned());
    assert_eq!(
        harness.recorder.endings_through(waiting),
        [(held, failed()), (waiting, failed())]
    );
    assert_eq!(
        harness
            .recorder
            .pauses
            .wait_until("the pause's end", |p| p.len() > 1),
        [true, false]
    );
    let faults = harness.recorder.faults.lock().unwrap().clone();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert_eq!(
        faults[0].pointer("/SoundUnplayed/why"),
        Some(&serde_json::json!("no audio device can play"))
    );
    let after = harness.say(marked("after"));
    assert_eq!(
        harness.recorder.endings_through(after).last(),
        Some(&(after, failed()))
    );
    assert_eq!(*harness.recorder.marks.lock().unwrap(), []);

    asked.store(true, Ordering::SeqCst);
    say.send(Ok(())).unwrap();
    waker();
    harness.tap.frames.update(Vec::clear);
    // Said until one meets the device open, as none before does.
    let deadline = Instant::now() + STEP_TIMEOUT;
    let heard = loop {
        assert!(
            Instant::now() < deadline,
            "nothing said is heard within {STEP_TIMEOUT:?} of the device being asked for"
        );
        let id = harness.say(marked("heard"));
        let endings = harness.recorder.endings_through(id);
        let (_, ending) = endings.last().unwrap();
        if *ending != failed() {
            break ending.clone();
        }
    };
    assert_eq!(heard, UtteranceEnding::Completed);
    assert_eq!(*harness.recorder.marks.lock().unwrap(), [SpeechMark(1)]);
}

/// An event's sound is mixed at the volume its line has, not at its file's own,
/// whether or not anything waits for it.
#[test]
fn an_events_sound_plays_at_the_volume_of_its_line() {
    for waited in [false, true] {
        let mut harness = harness();
        let (_folder, wav) = loud_wav("quiet");
        let mut theme = Theme::builtin_default();
        theme.gain = 50;
        harness.renderer.switch(ActiveTheme::new(
            theme,
            |_| Sound::from_wav_file(&mut Disk, &wav).transpose(),
            ThemeOptions::default(),
        ));
        let event = harness.renderer.event(Earcon::Exit, TRACE, &by());
        let sound = event.sound.expect("a sound");
        let line = serde_json::to_value(&sound).expect("plain data");
        let gain = line["gain"].as_f64().expect("its volume");
        assert!(gain < 0.9, "it is quieter than its file: {gain}");
        let mut heard = harness.manager.heard();
        let manager = &harness.manager;
        manager.play(&mut harness.token, sound, waited.then_some(&mut heard));
        let sounded = |frame: &&f32| **frame != 0.0;
        let frames = harness.tap.frames.wait_until("the whole sound", |frames| {
            frames.iter().filter(sounded).count() >= SOUND_FRAMES
        });
        let loudest = frames.into_iter().fold(0.0, f32::max);
        let expected = f64::from(LOUD) / 32_768.0 * gain;
        assert!(
            (f64::from(loudest) - expected).abs() < 1e-3,
            "waited for, {waited}: heard at {loudest}, its line says {expected}"
        );
    }
}
