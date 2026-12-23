//! The rig: a synthesizer the test steps, a store of settings, and a recorder of
//! what the pipeline told.

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvError, Sender, unbounded};
use verbatim_audio::{MixerBuilder, PcmFormat, PlaybackEvent, SpeechLane};
use verbatim_config::{Theme, ThemeOptions};
use verbatim_model::{
    CallerUtteranceId, KeySeq, SpeechMark, SpeechPriority, TraceId, Utterance, UtteranceEnding,
    UtteranceId, UtteranceSegment,
};
use verbatim_recording::recorder::Hands;
use verbatim_recording::recorder::testing::by;
use verbatim_speech::{
    ActiveTheme, IndexMark, Renderer, SettingId, SettingValue, SettingsAnswer, SettingsHost,
    SpeakToken, SpeechEvents, SpeechManager, SpeechManagerConfig, SpeechSequence,
    SpeechSettingsHost, SpeechSettingsStore, SynthDriver, SynthError, SynthId, SynthRegistry,
    SynthSink,
};
use verbatim_synth_capture::{CaptureLog, CaptureSynth};

pub(super) const STEP_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) const FORMAT: PcmFormat = PcmFormat::mono(std::num::NonZeroU32::new(22_050).unwrap());

/// What the pipeline reported: every ending and every mark, in order.
#[derive(Default)]
pub(super) struct Recorder {
    endings: Mutex<Vec<(UtteranceId, UtteranceEnding)>>,
    /// Signalled whenever an ending is reported.
    ended: Condvar,
    pub(super) marks: Mutex<Vec<(UtteranceId, SpeechMark)>>,
    /// Every pause, `true`, and resume, `false`, in the order reported.
    pauses: Mutex<Vec<bool>>,
    /// Signalled whenever a pause or resume is reported.
    paused: Condvar,
    /// Where the control synth hears how far playback has got.
    progress: Option<Sender<Progress>>,
    /// Where each utterance with marks cut off, or failed, is reported
    /// with its marks and whether it failed.
    cut: Option<Sender<Unheard>>,
    /// Each utterance announced queued, as `queued` and its text, and what
    /// a test adds beside them, in order.
    pub(super) queued: Mutex<Vec<String>>,
}

/// An utterance with marks that ended unheard: its id, its marks, and
/// whether it failed (rather than being cut off).
type Unheard = (UtteranceId, Vec<SpeechMark>, bool);

/// How far playback has got, as the control synth paces itself by it.
enum Progress {
    /// Playback reached a mark.
    Mark(UtteranceId, SpeechMark),
    /// An utterance ended.
    Ended(UtteranceId),
}

impl SpeechEvents for Recorder {
    fn utterance_queued(&self, _: UtteranceId, _: TraceId, text: &str, _: Instant) {
        self.queued.lock().unwrap().push(format!("queued {text}"));
    }

    fn speech_paused(&self, paused: bool, _: Instant) {
        self.pauses.lock().unwrap().push(paused);
        self.paused.notify_all();
    }

    fn audio_started(&self, _: UtteranceId, _: TraceId, _: bool, _: Instant) {}

    fn mark_reached(&self, utterance: UtteranceId, _: TraceId, mark: SpeechMark, _: Instant) {
        self.marks.lock().unwrap().push((utterance, mark));
        if let Some(progress) = &self.progress {
            let _ = progress.send(Progress::Mark(utterance, mark));
        }
    }

    fn marks_cancelled(
        &self,
        utterance: UtteranceId,
        _: TraceId,
        marks: &[SpeechMark],
        _: Instant,
    ) {
        if let Some(cut) = &self.cut {
            let _ = cut.send((utterance, marks.to_vec(), false));
        }
    }

    fn marks_failed(&self, utterance: UtteranceId, _: TraceId, marks: &[SpeechMark], _: Instant) {
        if let Some(cut) = &self.cut {
            let _ = cut.send((utterance, marks.to_vec(), true));
        }
    }

    fn utterance_ended(
        &self,
        utterance: UtteranceId,
        _: TraceId,
        ending: &UtteranceEnding,
        _: Instant,
    ) {
        self.endings
            .lock()
            .unwrap()
            .push((utterance, ending.clone()));
        self.ended.notify_all();
        if let Some(progress) = &self.progress {
            let _ = progress.send(Progress::Ended(utterance));
        }
    }
}

impl Recorder {
    /// Waits until `marker`, an utterance spoken after everything the test
    /// checks, has completed, checks that its ending is the last and the
    /// only one of it, and returns every ending reported before it, in the
    /// order reported: an ending of earlier speech is reported before the
    /// marker's, so a second one cannot come after the read. Fails at
    /// [`STEP_TIMEOUT`].
    pub(super) fn endings_before(
        &self,
        marker: UtteranceId,
    ) -> Vec<(UtteranceId, UtteranceEnding)> {
        let mut endings = self.endings_through(marker);
        assert_eq!(
            endings.pop(),
            Some((marker, UtteranceEnding::Completed)),
            "the marker's ending is the last: {endings:?}"
        );
        endings
    }

    /// Waits until `id` has ended, then returns every ending reported, in
    /// the order reported. Fails at [`STEP_TIMEOUT`].
    pub(super) fn endings_through(&self, id: UtteranceId) -> Vec<(UtteranceId, UtteranceEnding)> {
        self.wait_until(
            |endings| endings.iter().any(|(utterance, _)| *utterance == id),
            || format!("the ending of {id:?}"),
        )
    }

    fn wait_until(
        &self,
        done: impl Fn(&[(UtteranceId, UtteranceEnding)]) -> bool,
        what: impl Fn() -> String,
    ) -> Vec<(UtteranceId, UtteranceEnding)> {
        let (endings, timeout) = self
            .ended
            .wait_timeout_while(self.endings.lock().unwrap(), STEP_TIMEOUT, |endings| {
                !done(endings)
            })
            .unwrap();
        assert!(
            !timeout.timed_out(),
            "waited {STEP_TIMEOUT:?} for {}; ended: {:?}",
            what(),
            *endings
        );
        endings.clone()
    }

    /// Waits until at least `count` pauses and resumes have been reported,
    /// then returns them all, in the order reported: evidence that the
    /// `count`th was applied, not that no more will come, which
    /// [`pauses_so_far`](Self::pauses_so_far) after a marker shows. Fails
    /// at [`STEP_TIMEOUT`].
    pub(super) fn pauses(&self, count: usize) -> Vec<bool> {
        let (pauses, timeout) = self
            .paused
            .wait_timeout_while(self.pauses.lock().unwrap(), STEP_TIMEOUT, |pauses| {
                pauses.len() < count
            })
            .unwrap();
        assert!(
            !timeout.timed_out(),
            "waited {STEP_TIMEOUT:?} for {count} pauses and resumes; reported: {:?}",
            *pauses
        );
        pauses.clone()
    }

    /// Every pause and resume reported so far, in the order reported. The
    /// queue thread reports each toggle as it applies it, before it takes
    /// a later command, so once an utterance spoken after the toggles has
    /// ended every toggle's report has come.
    pub(super) fn pauses_so_far(&self) -> Vec<bool> {
        self.pauses.lock().unwrap().clone()
    }

    /// The endings reported so far, in the order reported.
    pub(super) fn ended_so_far(&self) -> Vec<(UtteranceId, UtteranceEnding)> {
        self.endings.lock().unwrap().clone()
    }
}

/// A synth whose `speak` announces its start and then streams quiet tone
/// until the test signals it to finish or the pipeline cancels it, and
/// announces its return. Text "fail" fails at once. Text "wait" pushes
/// nothing and waits for the cancel to wake it, as a driver waiting for its
/// synthesizer does ([`SynthSink::on_cancel`]), failing if nothing wakes it.
struct ControlSynth {
    started: Sender<String>,
    finish: Receiver<()>,
    returned: Sender<String>,
    /// How far playback has got, from the harness's [`Recorder`].
    progress: Receiver<Progress>,
}

impl ControlSynth {
    /// Streams tone for `utterance`, whose text is `text`, until told to
    /// finish or cancelled. It pushes one chunk at a time with a mark after
    /// it, and pushes the next once playback reaches that mark, so it stays
    /// just ahead of the device and never waits in the mixer for room. Until
    /// then it waits for the mark, for the test to say finish, or for the
    /// utterance to end, which a cancel does; the next push then learns of
    /// the cancel.
    fn stream(
        &self,
        utterance: UtteranceId,
        text: &str,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        if text == "fail" {
            return Err(SynthError::Synthesis("asked to fail".to_owned()));
        }
        if text == "wait" {
            let (woken_tx, woken) = crossbeam_channel::bounded::<()>(1);
            sink.on_cancel(Box::new(move || {
                let _ = woken_tx.try_send(());
            }));
            return woken.recv_timeout(STEP_TIMEOUT).map_err(|error| {
                SynthError::Synthesis(format!(
                    "the cancel did not wake the control synth: {error}"
                ))
            });
        }
        let chunk = [1_000i16; 16];
        let deadline = Instant::now() + STEP_TIMEOUT;
        for mark in 1.. {
            if let ControlFlow::Break(()) = sink.push_pcm(FORMAT, &chunk) {
                return Ok(());
            }
            let mark = SpeechMark(mark);
            sink.index_reached(IndexMark::Speech(mark));
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                crossbeam_channel::select! {
                    recv(self.finish) -> _ => return Ok(()),
                    recv(self.progress) -> progress => match progress {
                        Ok(Progress::Mark(played, reached))
                            if played == utterance && reached == mark => break,
                        Ok(Progress::Ended(ended)) if ended == utterance => break,
                        Ok(_) => {}
                        Err(RecvError) => return Ok(()),
                    },
                    default(remaining) => {
                        return Err(SynthError::Synthesis("control synth timed out".to_owned()));
                    }
                }
            }
        }
        Ok(())
    }
}

impl SynthDriver for ControlSynth {
    fn id(&self) -> SynthId {
        SynthId::new("control")
    }

    fn supported_settings(&self) -> Vec<verbatim_speech::SettingDescriptor> {
        Vec::new()
    }

    fn setting(&self, _id: &SettingId) -> Option<SettingValue> {
        None
    }

    fn set_setting(&mut self, id: &SettingId, _value: SettingValue) -> Result<(), SynthError> {
        Err(SynthError::Setting(format!("no setting {id}")))
    }

    fn places_marks(&self) -> bool {
        true
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        let text = sequence.text();
        self.started.send(text.clone()).unwrap();
        let result = self.stream(sequence.utterance, &text, sink);
        let _ = self.returned.send(text);
        result
    }
}

pub(super) fn said(text: &str) -> Vec<UtteranceSegment> {
    vec![UtteranceSegment::text(text)]
}

pub(super) fn queued(text: &str) -> Utterance {
    utterance(text, SpeechPriority::Queued)
}

pub(super) fn utterance(text: &str, priority: SpeechPriority) -> Utterance {
    Utterance {
        trace_id: crate::TRACE,
        priority,
        segments: vec![UtteranceSegment::text(text)],
        source: None,
        say_all: false,
    }
}

pub(super) fn mixer() -> MixerBuilder {
    MixerBuilder::silent()
}

type SavedStore = Arc<Mutex<Vec<(SynthId, Vec<(SettingId, SettingValue)>)>>>;

/// A synthesizer saved, whether as the user's choice, and its values.
type Persisted = (SynthId, bool, Vec<(SettingId, SettingValue)>);

/// The speech section as a test keeps it: what a synthesizer starts with,
/// read live from `saved` as a commit leaves it, and every commit recorded.
#[derive(Clone, Default)]
pub(super) struct TestStore {
    pub(super) saved: SavedStore,
    pub(super) persisted: Arc<(Mutex<Vec<Persisted>>, Condvar)>,
}

impl SpeechSettingsStore for TestStore {
    fn saved(&self, synth: &SynthId) -> Vec<(SettingId, SettingValue)> {
        self.saved
            .lock()
            .unwrap()
            .iter()
            .find(|(id, _)| id == synth)
            .map_or_default(|(_, values)| values.clone())
    }

    fn persist(&mut self, synth: &SynthId, chosen: bool, values: &[(SettingId, SettingValue)]) {
        let (persisted, changed) = &*self.persisted;
        persisted
            .lock()
            .unwrap()
            .push((synth.clone(), chosen, values.to_vec()));
        changed.notify_all();
    }
}

impl TestStore {
    /// Waits until at least `count` commits have been saved, then returns
    /// them all, in order. Fails at [`STEP_TIMEOUT`].
    pub(super) fn persisted(&self, count: usize) -> Vec<Persisted> {
        let (persisted, changed) = &*self.persisted;
        let (persisted, timeout) = changed
            .wait_timeout_while(persisted.lock().unwrap(), STEP_TIMEOUT, |persisted| {
                persisted.len() < count
            })
            .unwrap();
        assert!(
            !timeout.timed_out(),
            "waited {STEP_TIMEOUT:?} for {count} commits; saved: {:?}",
            *persisted
        );
        persisted.clone()
    }
}

/// Every answer the synth thread gives `host`, as they come.
pub(super) fn answers(host: &SettingsHost) -> Receiver<SettingsAnswer> {
    let (answer_tx, answers) = unbounded();
    host.answer_to(Box::new(move |answer| {
        let _ = answer_tx.send(answer);
    }));
    answers
}

/// The next answer. Fails at [`STEP_TIMEOUT`].
pub(super) fn answer(answers: &Receiver<SettingsAnswer>) -> SettingsAnswer {
    answers
        .recv_timeout(STEP_TIMEOUT)
        .expect("the synth thread answers")
}

pub(super) struct ControlHarness {
    pub(super) manager: SpeechManager,
    pub(super) token: SpeakToken,
    pub(super) recorder: Arc<Recorder>,
    pub(super) started: Receiver<String>,
    pub(super) finish: Sender<()>,
    /// The text of each utterance the synth has returned from speaking.
    pub(super) returned: Receiver<String>,
    /// A lane to another source of the mixer the manager plays through, for
    /// a test to play other audio alongside its speech, and its endings.
    pub(super) probe: SpeechLane,
    pub(super) probe_ended: Receiver<UtteranceEnding>,
}

pub(super) fn control_manager() -> ControlHarness {
    control_manager_reporting(None)
}

/// [`control_manager`], reporting each utterance cut off with its marks to
/// `cut`.
pub(super) fn control_manager_reporting(cut: Option<Sender<Unheard>>) -> ControlHarness {
    let (started_tx, started_rx) = unbounded::<String>();
    let (finish_tx, finish_rx) = unbounded::<()>();
    let (returned_tx, returned_rx) = unbounded::<String>();
    let (progress_tx, progress_rx) = unbounded::<Progress>();
    let mut mixer = mixer();
    let (ended_tx, probe_ended) = unbounded::<UtteranceEnding>();
    let probe_source = mixer
        .source(Arc::new(move |event, _| {
            if let PlaybackEvent::Ended { ending, .. } = event {
                let _ = ended_tx.send(ending);
            }
        }))
        .expect("a source");
    let probe = mixer.speech_lane(probe_source);

    let mut registry = SynthRegistry::new();
    registry.register(
        SynthId::new("control"),
        "Control synth",
        Box::new(move |_| {
            Ok(Box::new(ControlSynth {
                started: started_tx.clone(),
                finish: finish_rx.clone(),
                returned: returned_tx.clone(),
                progress: progress_rx.clone(),
            }) as Box<dyn SynthDriver>)
        }),
    );

    let recorder = Arc::new(Recorder {
        progress: Some(progress_tx),
        cut,
        ..Recorder::default()
    });
    let (manager, token, _sounds) = SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new("control"),
        settings: Box::new(TestStore::default()),
        mixer,
        events: Arc::clone(&recorder) as Arc<dyn SpeechEvents>,
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .expect("pipeline starts");

    ControlHarness {
        manager,
        token,
        recorder,
        started: started_rx,
        finish: finish_tx,
        returned: returned_rx,
        probe,
        probe_ended,
    }
}

impl ControlHarness {
    /// Every ending reported before a marker utterance, spoken and finished
    /// now, ended, sorted by utterance; the marker's own ending is checked
    /// to be the last and the only one of it. The queue thread and the mixer
    /// each report endings in order, so any second ending of earlier speech
    /// would be reported before the marker's, and is caught here. The two
    /// threads' reports interleave as they run, so the endings before the
    /// marker are compared by utterance rather than in the order reported.
    pub(super) fn endings_before_a_marker(&self) -> Vec<(UtteranceId, UtteranceEnding)> {
        let marker = self.manager.utter(&self.token, queued("marker"));
        assert_eq!(recv_started(&self.started), "marker");
        self.finish.send(()).unwrap();
        let mut endings = self.recorder.endings_before(marker);
        endings.sort_by_key(|(utterance, _)| *utterance);
        endings
    }
}

thread_local! {
    /// The test's renderer: the built-in default theme, with no sound files to
    /// play, since the pipeline tests hear words alone.
    static RENDERER: RefCell<Renderer> = RefCell::new(Renderer::new(
        ActiveTheme::new(Theme::builtin_default(), |_| None, ThemeOptions::default()),
        None,
    ));
}

/// Speaking an utterance that Core's renderer has yet to render.
pub(super) trait Speaks {
    fn utter(&self, token: &SpeakToken, utterance: Utterance) -> UtteranceId {
        self.utter_for_key(token, utterance, None)
    }

    fn utter_for_key(
        &self,
        token: &SpeakToken,
        utterance: Utterance,
        key: Option<KeySeq>,
    ) -> UtteranceId;

    /// As Core says its own.
    fn utter_as(
        &self,
        token: &SpeakToken,
        id: CallerUtteranceId,
        segments: Vec<UtteranceSegment>,
        said: (KeySeq, TraceId),
        by: &impl Hands,
    );
}

impl Speaks for SpeechManager {
    fn utter_for_key(
        &self,
        token: &SpeakToken,
        utterance: Utterance,
        key: Option<KeySeq>,
    ) -> UtteranceId {
        let handed = RENDERER.with_borrow_mut(|renderer| renderer.speak(utterance, key));
        let id = handed.id();
        self.say(token, handed, None, &by());
        id
    }

    fn utter_as(
        &self,
        token: &SpeakToken,
        id: CallerUtteranceId,
        segments: Vec<UtteranceSegment>,
        said: (KeySeq, TraceId),
        by: &impl Hands,
    ) {
        let handed = RENDERER.with_borrow(|renderer| renderer.say(id, segments, said));
        self.say(token, handed, None, by);
    }
}

pub(super) fn recv_started(started: &Receiver<String>) -> String {
    started.recv_timeout(STEP_TIMEOUT).expect("synth started")
}

pub(super) fn capture_manager() -> (SpeechManager, SpeakToken, CaptureLog, Arc<Recorder>) {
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
    let recorder = Arc::new(Recorder::default());
    let (manager, token, _sounds) = SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new("capture"),
        settings: Box::new(TestStore::default()),
        mixer: mixer(),
        events: Arc::clone(&recorder) as Arc<dyn SpeechEvents>,
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .expect("pipeline starts");
    (manager, token, log, recorder)
}
