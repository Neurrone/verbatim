//! The synthesizer thread: the driver it runs, its settings, and each job's
//! audio to the mixer.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use verbatim_audio::{PcmFormat, SpeechLane};
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{LAST_SYNTH_START_LIMIT, SYNTHS_START_LIMIT, UtteranceId};

use super::control::QueueEvent;
use super::{choice_of, snapshot_values};
use crate::SwitchDone;
use crate::driver::{
    Boundary, CancelToken, CancelWake, IndexMark, SoundCue, SpeechItem, SpeechSequence,
    SynthDriver, SynthError, SynthSink, SynthTiming,
};
use crate::events::{SpeechEvents, SpeechFault};
use crate::host::{Description, Mirror, SpeechSettingsStore};
use crate::inbox::{self, SpeechInbox};
use crate::registry::SynthRegistry;
use crate::settings::{Setting, SettingId, SettingValue, SynthId};
use crate::trim::Trimmer;

/// Commands the synth thread accepts from the queue thread.
pub(super) enum SynthCommand {
    Job(Job),
    SetSetting {
        id: SettingId,
        value: SettingValue,
        change: u64,
    },
    Commit,
    Revert,
    Switch {
        id: SynthId,
        reply: SwitchDone,
    },
    Settle(Box<dyn FnOnce() + Send>),
    Shutdown,
}

/// One sequence handed to the synth thread, with its own cancellation flag
/// and the speech source's cancel generation when it was handed on.
pub(super) struct Job {
    pub(super) sequence: SpeechSequence,
    pub(super) cancel: Arc<CancelToken>,
    pub(super) generation: u64,
}

/// The synth thread: owns the active driver, which it runs
/// [`SynthDriver::speak`] on, the speech section of the settings, the
/// committed values and whether the active synthesizer is the user's
/// choice, and writes the settings host's mirror.
pub(super) struct SynthThread {
    registry: SynthRegistry,
    settings: Box<dyn SpeechSettingsStore>,
    mirror: Arc<Mirror>,
    driver: Box<dyn SynthDriver>,
    /// The values a revert restores: the driver's when last committed, or
    /// as it started.
    committed: Vec<(SettingId, SettingValue)>,
    /// The active synthesizer is the user's choice, not a fallback.
    chosen: bool,
    /// The number of the latest change applied.
    applied: u64,
}

impl SynthThread {
    /// Starts the initial synthesizer with its saved settings, or the first
    /// that can start, and reports to `startup_tx` the mirror describing
    /// it; `None` when none could start.
    pub(super) fn start(
        registry: SynthRegistry,
        initial_synth: &SynthId,
        settings: Box<dyn SpeechSettingsStore>,
        events: &dyn SpeechEvents,
        startup_tx: &Sender<Result<Arc<Mirror>, SynthError>>,
    ) -> Option<Self> {
        let started = start_first_available(&registry, initial_synth, settings.as_ref(), events)
            .and_then(|driver| Ok((describe(&registry, driver.as_ref())?, driver)));
        let (description, driver) = match started {
            Ok(started) => started,
            Err(error) => {
                let _ = startup_tx.send(Err(error));
                return None;
            }
        };
        let chosen = driver.id() == *initial_synth;
        let committed = description.values.clone();
        let mirror = Arc::new(Mirror::new(description));
        let _ = startup_tx.send(Ok(Arc::clone(&mirror)));
        Some(Self {
            registry,
            settings,
            mirror,
            driver,
            committed,
            chosen,
            applied: 0,
        })
    }

    /// Takes commands until shut down.
    pub(super) fn run(
        &mut self,
        lane: &mut SpeechLane,
        events: &dyn SpeechEvents,
        synth_rx: &Receiver<SynthCommand>,
        queue_tx: &dyn SpeechInbox,
    ) {
        while let Ok(command) = synth_rx.recv() {
            match command {
                SynthCommand::Job(job) => {
                    log::under(SpanKind::Synthesis, job.sequence.trace_id, || {
                        run_job(self.driver.as_mut(), lane, events, &job);
                    });
                    // A hosted driver's values change by themselves when a
                    // new host refuses one: the mirror, which the settings
                    // dialog shows, is compared with the driver's values
                    // and written when they differ. Every other command
                    // writes it from the driver already.
                    self.mirror
                        .refresh_values(snapshot_values(self.driver.as_ref()));
                    let _ = inbox::post_outside(queue_tx, QueueEvent::SynthFinished);
                }
                SynthCommand::SetSetting { id, value, change } => {
                    if let Err(error) = self.driver.set_setting(&id, value) {
                        log::warning!(
                            Category::Synthesizers,
                            %id, %error, "applying setting failed"
                        );
                        refused(events, self.driver.as_ref(), &id, &error);
                    }
                    self.applied = change;
                    self.answer();
                }
                SynthCommand::Commit => self.commit(),
                SynthCommand::Revert => {
                    for (id, value) in self.committed.clone() {
                        if let Err(error) = self.driver.set_setting(&id, value) {
                            log::warning!(
                                Category::Synthesizers,
                                %id, %error, "restoring setting failed"
                            );
                            refused(events, self.driver.as_ref(), &id, &error);
                        }
                    }
                    self.answer();
                }
                SynthCommand::Switch { id, reply } => {
                    let settings = self.settings.as_ref();
                    let started = start_synth(&self.registry, &id, settings, events, None)
                        .map_err(|unstarted| unstarted.error)
                        .and_then(|driver| {
                            Ok((describe(&self.registry, driver.as_ref())?, driver))
                        });
                    match started {
                        Ok((description, driver)) => {
                            self.driver = driver;
                            self.chosen = true;
                            self.committed.clone_from(&description.values);
                            self.mirror.set_driver(description);
                            reply.answer(Ok(()));
                        }
                        // The previous synthesizer stays: a synthesizer that
                        // cannot start, or whose host is lost or does not
                        // answer within its time limit, at a saved setting
                        // too, fails here.
                        Err(error) => reply.answer(Err(error)),
                    }
                }
                SynthCommand::Settle(done) => done(),
                SynthCommand::Shutdown => break,
            }
        }
    }

    /// Reads every value back from the driver and answers with them, into
    /// the mirror and to the settings GUI.
    fn answer(&self) {
        self.mirror
            .answer(self.applied, snapshot_values(self.driver.as_ref()));
    }

    /// Saves the active synthesizer and the values its driver has, as NVDA
    /// saves what the driver has, and keeps them as the committed values.
    fn commit(&mut self) {
        let values = snapshot_values(self.driver.as_ref());
        self.settings
            .persist(&self.driver.id(), self.chosen, &values);
        self.committed.clone_from(&values);
        self.mirror.set_values(values);
    }
}

/// What the settings host shows of `driver`, just started: the registered
/// synthesizers, the driver's choice among them, its settings and their
/// values as it started, which become the committed ones.
fn describe(registry: &SynthRegistry, driver: &dyn SynthDriver) -> Result<Description, SynthError> {
    Ok(Description {
        synths: registry.choices(),
        active: choice_of(registry, driver)?,
        settings: driver
            .supported_settings()
            .into_iter()
            .map(Setting::parse)
            .collect(),
        values: snapshot_values(driver),
    })
}

/// Starts `preferred`, or when it cannot start, the first other registered
/// synthesizer that can, in registration order. NVDA's fallback tries its
/// fixed list, `oneCore`, `espeak`, then `silence`, instead
/// (`nvda/source/synthDriverHandler.py` 501 to 579, `setSynth` and
/// `findAndSetNextSynth`; `docs/parity/speech-audio.md`, "Speech settings
/// model").
///
/// All but the last share [`SYNTHS_START_LIMIT`]; the last has
/// [`LAST_SYNTH_START_LIMIT`] of its own. One whose host is lost or hangs
/// while its saved settings are applied is given up too, but for the last:
/// speech with default settings is better than none, so it is kept, and its
/// next utterance starts a new host with the settings applied until then.
fn start_first_available(
    registry: &SynthRegistry,
    preferred: &SynthId,
    settings: &dyn SpeechSettingsStore,
    events: &dyn SpeechEvents,
) -> Result<Box<dyn SynthDriver>, SynthError> {
    let shared = Instant::now().checked_add(SYNTHS_START_LIMIT);
    let others = registry
        .choices()
        .into_iter()
        .map(|choice| choice.id)
        .filter(|id| id != preferred);
    let mut failures = Vec::new();
    let mut left = std::iter::once(preferred.clone()).chain(others).peekable();
    while let Some(id) = left.next() {
        let last = left.peek().is_none();
        let began = Instant::now();
        let give_up_at = if last {
            began.checked_add(LAST_SYNTH_START_LIMIT)
        } else {
            shared
        };
        match start_synth(registry, &id, settings, events, give_up_at) {
            Ok(driver) => {
                if failures.is_empty() {
                    log::info!(Category::Synthesizers, synth = %id, "synthesizer started");
                } else {
                    log::warning!(
                        Category::Synthesizers,
                        synth = %id,
                        configured = %preferred,
                        "the configured synthesizer could not start; fell back"
                    );
                }
                return Ok(driver);
            }
            Err(Unstarted {
                step,
                error,
                driver,
            }) => {
                log::warning!(
                    Category::Synthesizers,
                    synth = %id,
                    %step,
                    spent_ms = began.elapsed().as_millis(),
                    %error,
                    "a synthesizer's start failed"
                );
                if last && let Some(driver) = driver {
                    log::warning!(
                        Category::Synthesizers,
                        synth = %id,
                        configured = %preferred,
                        "the last synthesizer left is kept without the rest of its saved settings"
                    );
                    return Ok(driver);
                }
                failures.push(format!("{id}: {error}"));
            }
        }
    }
    Err(SynthError::Unavailable(format!(
        "no synthesizer could start ({})",
        failures.join("; ")
    )))
}

/// Why a synthesizer did not start.
struct Unstarted {
    /// What it was doing, for the log.
    step: String,
    error: SynthError,
    /// The driver, if it had started and its settings were being applied.
    driver: Option<Box<dyn SynthDriver>>,
}

/// Builds the synthesizer registered as `id` and applies its saved
/// settings, giving up at `give_up_at`, or at its driver's own limits.
fn start_synth(
    registry: &SynthRegistry,
    id: &SynthId,
    settings: &dyn SpeechSettingsStore,
    events: &dyn SpeechEvents,
    give_up_at: Option<Instant>,
) -> Result<Box<dyn SynthDriver>, Unstarted> {
    let unstarted = |step: String, error: SynthError, driver| {
        events.fault(&SpeechFault::Unstarted {
            synth: id,
            step: &step,
            why: error.to_string(),
        });
        Unstarted {
            step,
            error,
            driver,
        }
    };
    let mut driver = registry
        .build(id, give_up_at)
        .map_err(|error| unstarted("starting".to_owned(), error, None))?;
    match apply_saved_settings(driver.as_mut(), &settings.saved(id), events, give_up_at) {
        Ok(()) => Ok(driver),
        Err((setting, error)) => Err(unstarted(
            format!("applying the saved setting {setting}"),
            error,
            Some(driver),
        )),
    }
}

/// Tells `events` that `driver` refused `setting`, which is logged.
fn refused(
    events: &dyn SpeechEvents,
    driver: &dyn SynthDriver,
    setting: &SettingId,
    error: &SynthError,
) {
    events.fault(&SpeechFault::SettingRefused {
        synth: driver.id(),
        setting,
        why: error.to_string(),
    });
}

/// Applies saved values in the driver's descriptor order, which puts the
/// voice first. A value the descriptors or the driver refuse, such as a
/// voice no longer installed, is skipped with a warning and the driver
/// keeps its own value, so one stale setting never costs speech, which
/// NVDA does for the voice alone (`docs/parity/speech-audio.md`, "Speech
/// settings model").
/// Saved values for settings the driver does
/// not have are ignored. Any other error ends it, with the setting it came
/// at: the driver's host is lost, and no other setting is tried.
fn apply_saved_settings(
    driver: &mut dyn SynthDriver,
    saved: &[(SettingId, SettingValue)],
    events: &dyn SpeechEvents,
    give_up_at: Option<Instant>,
) -> Result<(), (SettingId, SynthError)> {
    for descriptor in driver.supported_settings() {
        let id = descriptor.id();
        let Some((_, value)) = saved.iter().find(|(saved_id, _)| saved_id == id) else {
            continue;
        };
        let applied = crate::host::validate(std::iter::once(&descriptor), id, value)
            .and_then(|()| driver.set_saved_setting(id, value.clone(), give_up_at));
        match applied {
            Ok(()) => {}
            Err(error @ SynthError::Setting(_)) => {
                log::warning!(
                    Category::Synthesizers,
                    synth = %driver.id(),
                    setting = %id,
                    %error,
                    "saved setting refused; keeping the synthesizer's own value"
                );
                refused(events, driver, id, &error);
            }
            Err(error) => return Err((id.clone(), error)),
        }
    }
    Ok(())
}

/// Synthesizes one job into the mixer. The job's utterance is registered
/// first, under the generation it was handed on under, a cancelled one
/// too, so the mixer, which reports its ending, ends it exactly once; this
/// then tells the mixer when the audio is complete or that synthesis
/// failed.
fn run_job(
    driver: &mut dyn SynthDriver,
    lane: &mut SpeechLane,
    events: &dyn SpeechEvents,
    job: &Job,
) {
    // Sounds become marks the sink places them at, so they keep their
    // places in the audio however the driver handles marks.
    let (sequence, sounds) = sounds_as_marks(&job.sequence);
    let sequence = &sequence;
    let utterance = sequence.utterance;
    lane.register(utterance, sequence.trace_id, job.generation);
    if job.cancel.is_cancelled() {
        // Cancelled before it started: the cancel raised the generation
        // before it cancelled the token, so the mixer ends it cancelled.
        return;
    }
    events.synthesis_started(utterance, sequence.trace_id, Instant::now());
    // A driver that changes pitch itself is given the pitch changes. For
    // any other, a pitch change is its own pitch setting, changed between
    // pieces from the value it had when the job began, and always put back;
    // a driver with no pitch setting is not split for pitch at all.
    let inline_pitch = driver.changes_pitch();
    let base_pitch = match driver.setting(&PITCH) {
        Some(SettingValue::Number(pitch)) if !inline_pitch && sequence.has_pitch_changes() => {
            Some(pitch)
        }
        _ => None,
    };
    let split_marks = !driver.places_marks() && sequence.has_marks();
    let split_pitch = base_pitch.is_some();
    let sequence = if inline_pitch || split_pitch {
        sequence.clone()
    } else {
        sequence.without_pitch_changes()
    };
    let pieces = if split_marks || split_pitch {
        sequence.split(split_marks, split_pitch)
    } else {
        vec![(sequence.clone(), None)]
    };
    let mut sink = PipelineSink {
        lane,
        utterance,
        trace_id: sequence.trace_id,
        sounds: &sounds,
        events,
        cancel: &job.cancel,
        trimmer: Trimmer::default(),
        stopped: false,
        driver_audio: false,
        mixer_audio: false,
    };
    let mut result = Ok(());
    for (piece, mark) in pieces {
        if piece.has_text() {
            result = driver.speak(&piece, &mut sink);
            if result.is_err() || sink.stopped || job.cancel.is_cancelled() {
                break;
            }
        } else {
            // Nothing to synthesize, as in a sound with no words: its marks,
            // and the sounds standing as marks, are placed where it stands.
            for mark in piece.marks() {
                sink.index_reached(mark);
            }
        }
        match mark {
            Some(Boundary::Mark(mark)) => sink.index_reached(mark),
            Some(Boundary::Pitch(offset)) => {
                if let Some(base) = base_pitch {
                    set_pitch(driver, events, base.saturating_add(offset));
                }
            }
            None => {}
        }
    }
    if let Some(base) = base_pitch {
        set_pitch(driver, events, base);
    }
    match result {
        Ok(()) => sink.lane.finish(utterance),
        Err(error) => {
            log::warning!(Category::Synthesizers, %utterance, %error, "synthesis failed");
            sink.lane.fail(utterance, error.to_string());
        }
    }
}

/// `sequence` with each sound replaced by the mark of its place
/// ([`IndexMark::Sound`]), and the sounds in order. A sound past the last
/// index would be left out.
fn sounds_as_marks(sequence: &SpeechSequence) -> (SpeechSequence, Vec<SoundCue>) {
    let mut sounds = Vec::new();
    let items = sequence
        .items
        .iter()
        .filter_map(|item| match item {
            SpeechItem::Sound(cue) => {
                let index = u32::try_from(sounds.len()).ok()?;
                sounds.push(cue.clone());
                Some(SpeechItem::Mark(IndexMark::Sound(index)))
            }
            other @ (SpeechItem::Text(_) | SpeechItem::Mark(_) | SpeechItem::Pitch(_)) => {
                Some(other.clone())
            }
        })
        .collect();
    (
        SpeechSequence {
            utterance: sequence.utterance,
            trace_id: sequence.trace_id,
            language: sequence.language.clone(),
            items,
        },
        sounds,
    )
}

/// The setting a [`SpeechItem::Pitch`] changes.
static PITCH: std::sync::LazyLock<SettingId> = std::sync::LazyLock::new(|| SettingId::new("pitch"));

/// Sets the driver's pitch, within the 0 to 100 every numeric setting
/// uses.
fn set_pitch(driver: &mut dyn SynthDriver, events: &dyn SpeechEvents, pitch: i32) {
    if let Err(error) = driver.set_setting(&PITCH, SettingValue::Number(pitch.clamp(0, 100))) {
        log::warning!(Category::Synthesizers, %error, "changing pitch for a capital failed");
        refused(events, driver, &PITCH, &error);
    }
}

/// Bridges a driver's [`SynthSink`] output, its leading silence trimmed, to
/// the mixer.
struct PipelineSink<'a> {
    lane: &'a mut SpeechLane,
    utterance: UtteranceId,
    trace_id: verbatim_model::TraceId,
    /// The sequence's sounds, placed where the marks standing for them
    /// arrive.
    sounds: &'a [SoundCue],
    events: &'a dyn SpeechEvents,
    /// The driver has given audio, and the trimmer has passed audio on.
    driver_audio: bool,
    mixer_audio: bool,
    cancel: &'a CancelToken,
    trimmer: Trimmer,
    /// The mixer refused audio: the utterance has ended.
    stopped: bool,
}

impl SynthSink for PipelineSink<'_> {
    fn push_pcm(&mut self, format: PcmFormat, samples: &[i16]) -> ControlFlow<()> {
        if self.stopped || self.cancel.is_cancelled() {
            return ControlFlow::Break(());
        }
        if !self.driver_audio {
            self.driver_audio = true;
            self.events
                .synthesizer_audio(self.utterance, self.trace_id, Instant::now());
        }
        let samples = self.trimmer.push(format, samples);
        if samples.is_empty() {
            return ControlFlow::Continue(());
        }
        if !self.mixer_audio {
            self.mixer_audio = true;
            self.events
                .audio_to_mixer(self.utterance, self.trace_id, Instant::now());
        }
        if self.lane.write(self.utterance, format, samples).is_break() {
            self.stopped = true;
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }

    fn synth_timing(&mut self, timing: SynthTiming) {
        self.events
            .synth_timing(self.utterance, self.trace_id, timing);
    }

    fn index_reached(&mut self, mark: IndexMark) {
        if self.stopped {
            return;
        }
        let index = match mark {
            IndexMark::Speech(mark) => {
                self.lane.mark(self.utterance, mark);
                return;
            }
            IndexMark::Sound(index) => index,
        };
        if let Ok(index) = usize::try_from(index)
            && let Some(cue) = self.sounds.get(index)
            && let Err(error) = self.lane.sound(self.utterance, &cue.sound, cue.gain)
        {
            log::warning!(
                Category::Synthesizers,
                utterance = %self.utterance, %error, "placing a sound failed"
            );
            self.events.fault(&SpeechFault::SoundUnplayed {
                utterance: self.utterance,
                indication: &cue.indication,
                why: error.to_string(),
            });
        }
    }

    fn is_cancelled(&self) -> bool {
        self.stopped || self.cancel.is_cancelled()
    }

    fn on_cancel(&mut self, wake: CancelWake) {
        self.cancel.on_cancel(wake);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use crossbeam_channel::unbounded;
    use serde_json::json;
    use verbatim_audio::MixerBuilder;
    use verbatim_log::LineKind;
    use verbatim_model::{TraceId, UtteranceEnding};
    use verbatim_test_log::{Line, logged};

    use super::*;
    use crate::SettingDescriptor;

    /// Fails every utterance.
    struct Failing;

    impl SynthDriver for Failing {
        fn id(&self) -> SynthId {
            SynthId::new("failing")
        }
        fn supported_settings(&self) -> Vec<SettingDescriptor> {
            Vec::new()
        }
        fn setting(&self, _: &SettingId) -> Option<SettingValue> {
            None
        }
        fn set_setting(&mut self, id: &SettingId, _: SettingValue) -> Result<(), SynthError> {
            Err(SynthError::Setting(format!("no setting {id}")))
        }
        fn places_marks(&self) -> bool {
            true
        }
        fn speak(&mut self, _: &SpeechSequence, _: &mut dyn SynthSink) -> Result<(), SynthError> {
            Err(SynthError::Synthesis("asked to fail".to_owned()))
        }
    }

    /// Saves nothing.
    struct NoStore;

    impl SpeechSettingsStore for NoStore {
        fn saved(&self, _: &SynthId) -> Vec<(SettingId, SettingValue)> {
            Vec::new()
        }
        fn persist(&mut self, _: &SynthId, _: bool, _: &[(SettingId, SettingValue)]) {}
    }

    /// Hears nothing but the faults, each as a recording writes it.
    #[derive(Default)]
    struct Faults(Mutex<Vec<serde_json::Value>>);

    impl SpeechEvents for Faults {
        fn fault(&self, fault: &SpeechFault<'_>) {
            let fault = serde_json::to_value(fault).expect("JSON");
            self.0.lock().unwrap().push(fault);
        }
        fn utterance_queued(&self, _: UtteranceId, _: TraceId, _: &str, _: Instant) {}
        fn audio_started(&self, _: UtteranceId, _: TraceId, _: bool, _: Instant) {}
        fn utterance_ended(&self, _: UtteranceId, _: TraceId, _: &UtteranceEnding, _: Instant) {}
    }

    /// A synthesizer whose host is lost at the saved setting `lost_at`, and
    /// which notes each setting it is asked to take in `asked`.
    struct Starting {
        id: &'static str,
        lost_at: Option<&'static str>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl SynthDriver for Starting {
        fn id(&self) -> SynthId {
            SynthId::new(self.id)
        }
        fn supported_settings(&self) -> Vec<SettingDescriptor> {
            vec![
                SettingDescriptor::standard_numeric("rate", "setting-rate"),
                SettingDescriptor::standard_numeric("pitch", "setting-pitch"),
            ]
        }
        fn setting(&self, _: &SettingId) -> Option<SettingValue> {
            None
        }
        fn set_setting(&mut self, id: &SettingId, _: SettingValue) -> Result<(), SynthError> {
            self.asked.lock().unwrap().push(format!("{} {id}", self.id));
            if self.lost_at == Some(id.0.as_str()) {
                return Err(SynthError::Synthesis("its host hung".to_owned()));
            }
            Ok(())
        }
        fn places_marks(&self) -> bool {
            true
        }
        fn speak(&mut self, _: &SpeechSequence, _: &mut dyn SynthSink) -> Result<(), SynthError> {
            Ok(())
        }
    }

    /// Has a rate and a pitch saved for every synthesizer, of this number.
    struct RateAndPitch(i32);

    impl SpeechSettingsStore for RateAndPitch {
        fn saved(&self, _: &SynthId) -> Vec<(SettingId, SettingValue)> {
            ["rate", "pitch"]
                .map(|id| (SettingId::new(id), SettingValue::Number(self.0)))
                .to_vec()
        }
        fn persist(&mut self, _: &SynthId, _: bool, _: &[(SettingId, SettingValue)]) {}
    }

    /// Starts the first of `synths`, each with the setting its host is lost
    /// at and `saved` for its settings: the one started, the settings asked
    /// for, the lines logged and the faults told.
    fn started_of(
        synths: &[(&'static str, Option<&'static str>)],
        saved: i32,
    ) -> (SynthId, Vec<String>, Vec<Line>, Vec<serde_json::Value>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut registry = SynthRegistry::new();
        for &(id, lost_at) in synths {
            let asked = Arc::clone(&asked);
            registry.register(
                SynthId::new(id),
                id,
                Box::new(move |_| {
                    Ok(Box::new(Starting {
                        id,
                        lost_at,
                        asked: Arc::clone(&asked),
                    }) as Box<dyn SynthDriver>)
                }),
            );
        }
        let first = SynthId::new(synths[0].0);
        let faults = Faults::default();
        let (driver, lines) =
            logged(|| start_first_available(&registry, &first, &RateAndPitch(saved), &faults));
        let id = driver.expect("a synthesizer starts").id();
        let asked = asked.lock().unwrap().clone();
        (id, asked, lines, faults.0.into_inner().unwrap())
    }

    /// The synthesizers tried as Core starts are given one time to give up
    /// at between them, and the last a longer one of its own, from when it
    /// is tried.
    #[test]
    fn the_last_synthesizer_tried_at_start_has_a_limit_of_its_own() {
        let given = Arc::new(Mutex::new(Vec::new()));
        let mut registry = SynthRegistry::new();
        for id in ["first", "second", "last"] {
            let given = Arc::clone(&given);
            registry.register(
                SynthId::new(id),
                id,
                Box::new(move |give_up_at| {
                    given.lock().unwrap().push((give_up_at, Instant::now()));
                    Err(SynthError::Unavailable("its host hung".to_owned()))
                }),
            );
        }
        let before = Instant::now();
        let failed = start_first_available(
            &registry,
            &SynthId::new("first"),
            &NoStore,
            &Faults::default(),
        );
        assert!(failed.is_err(), "none starts");
        let given = given.lock().unwrap().clone();
        let [(first, tried), (second, second_tried), (last, last_tried)] = given[..] else {
            panic!("three are tried: {given:?}");
        };
        assert_eq!(first, second, "the limit is shared");
        let first = first.expect("a limit");
        assert!(first >= before + SYNTHS_START_LIMIT && first <= tried + SYNTHS_START_LIMIT);
        let last = last.expect("a limit");
        assert!(last >= second_tried + LAST_SYNTH_START_LIMIT);
        assert!(last <= last_tried + LAST_SYNTH_START_LIMIT);
    }

    /// A synthesizer whose host is lost at a saved setting is asked for no
    /// other, and the next is started; the log says which was given up, at
    /// what step and after how long.
    #[test]
    fn a_synthesizer_lost_at_a_saved_setting_is_given_up_for_the_next() {
        let (id, asked, lines, faults) = started_of(&[("lost", Some("rate")), ("next", None)], 70);
        assert_eq!(id, SynthId::new("next"));
        assert_eq!(asked, ["lost rate", "next rate", "next pitch"]);
        let failed = lines
            .iter()
            .find(|line| line.message == "a synthesizer's start failed")
            .expect("the failure is logged");
        let field = |name| {
            let mut fields = failed.fields.iter();
            fields
                .find(|(field, _)| *field == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(field("synth"), Some("lost"));
        assert_eq!(field("step"), Some("applying the saved setting rate"));
        assert!(field("spent_ms").is_some(), "{failed:?}");
        let why = SynthError::Synthesis("its host hung".to_owned()).to_string();
        let step = "applying the saved setting rate";
        assert_eq!(
            faults,
            [json!({"Unstarted": {"synth": "lost", "step": step, "why": why}})]
        );
    }

    /// Each saved value that cannot be taken is told, with its synthesizer, and
    /// none reaches it.
    #[test]
    fn a_saved_value_refused_is_told() {
        let (_, asked, _, faults) = started_of(&[("only", None)], 700);
        assert_eq!(asked, Vec::<String>::new());
        let refused = |fault: &serde_json::Value| {
            let refused = &fault["SettingRefused"];
            (refused["synth"].clone(), refused["setting"].clone())
        };
        let refused: Vec<_> = faults.iter().map(refused).collect();
        assert_eq!(
            refused,
            [
                (json!("only"), json!("rate")),
                (json!("only"), json!("pitch"))
            ]
        );
    }

    /// The last synthesizer left is kept when its host is lost at a saved
    /// setting, without the settings after it: speech with default settings
    /// is better than none.
    #[test]
    fn the_last_synthesizer_lost_at_a_saved_setting_is_kept() {
        let (id, asked, ..) = started_of(&[("lost", Some("rate")), ("last", Some("rate"))], 70);
        assert_eq!(id, SynthId::new("last"));
        assert_eq!(asked, ["lost rate", "last rate"]);
    }

    /// The line of an utterance whose synthesis failed shows the
    /// utterance's trace.
    #[test]
    fn a_failed_synthesis_is_logged_on_its_utterances_trace() {
        let mut registry = SynthRegistry::new();
        registry.register(
            SynthId::new("failing"),
            "Failing synth",
            Box::new(|_| Ok(Box::new(Failing) as Box<dyn SynthDriver>)),
        );
        let (started, _answer) = unbounded();
        let mut synth = SynthThread::start(
            registry,
            &SynthId::new("failing"),
            Box::new(NoStore),
            &Faults::default(),
            &started,
        )
        .expect("the synthesizer starts");
        let mut mixer = MixerBuilder::silent();
        let source = mixer.source(Arc::new(|_, _| {})).expect("a source");
        let mut lane = mixer.speech_lane(source);
        let _mixer = mixer.start().expect("the mixer starts");
        let trace: TraceId = "listener-1.2:17".parse().expect("a trace id");
        let (commands, taken) = unbounded();
        let job = Job {
            sequence: SpeechSequence {
                utterance: UtteranceId(5),
                trace_id: trace,
                language: None,
                items: vec![SpeechItem::Text("alpha".to_owned())],
            },
            cancel: Arc::new(CancelToken::new()),
            generation: 0,
        };
        for command in [SynthCommand::Job(job), SynthCommand::Shutdown] {
            assert!(commands.send(command).is_ok(), "the thread's end is here");
        }
        let (inbox, _queue) = inbox::channel_inbox(verbatim_recording::recorder::unrecorded());
        let ((), lines) =
            logged(|| synth.run(&mut lane, &Faults::default(), &taken, inbox.as_ref()));
        let failed: Vec<(LineKind, &str, Option<TraceId>)> = lines
            .iter()
            .map(|line: &Line| (line.kind, line.message.as_str(), line.trace))
            .collect();
        assert_eq!(
            failed,
            [(LineKind::Warning, "synthesis failed", Some(trace))]
        );
    }
}
