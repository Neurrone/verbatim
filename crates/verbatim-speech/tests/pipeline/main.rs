//! Pipeline tests (`docs/design/rewrite/design.md`, "Three kinds of test"): priority lanes,
//! cancellation, and each utterance's single ending (decision D17), driven
//! by a step-controlled synth through the real mixer on a silent real-time
//! device; token rendering and the mark fallback asserted through the
//! capture synth; and the settings host round-tripped, its changes answered
//! and its commits saved on the synth thread.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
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

mod dropping;
mod marks;
mod rig;
mod settings;

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, unbounded};
use verbatim_audio::SpeechLane;
use verbatim_model::{
    FocusValidity, NodeId, Origin, Role, SegmentContent, SpeechPriority, TraceId, Utterance,
    UtteranceEnding, UtteranceId, UtteranceSegment,
};
use verbatim_speech::{
    SettingId, SettingValue, SpeechEvents, SpeechManager, SpeechManagerConfig, SpeechSequence,
    SynthDriver, SynthError, SynthId, SynthRegistry, SynthSink,
};

use rig::{
    FORMAT, Recorder, STEP_TIMEOUT, TestStore, capture_manager, control_manager, mixer, queued,
    recv_started, theme_without_sounds, utterance,
};

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

#[test]
fn next_lane_jumps_ahead_of_queued_and_each_completes_once_played() {
    let harness = control_manager();

    let first = harness.manager.speak(&harness.token, queued("first"));
    assert_eq!(recv_started(&harness.started), "first");

    // With "first" streaming, enqueue a queued then a next utterance.
    let second = harness
        .manager
        .speak(&harness.token, queued("second-queued"));
    let third = harness.manager.speak(
        &harness.token,
        utterance("third-next", SpeechPriority::Next),
    );

    // Finish each; the pipeline must serve the next-lane utterance first.
    harness.finish.send(()).unwrap();
    assert_eq!(recv_started(&harness.started), "third-next");
    harness.finish.send(()).unwrap();
    assert_eq!(recv_started(&harness.started), "second-queued");
    harness.finish.send(()).unwrap();

    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (first, UtteranceEnding::Completed),
            (second, UtteranceEnding::Completed),
            (third, UtteranceEnding::Completed),
        ]
    );
}

#[test]
fn interrupt_cancels_current_and_queued_each_exactly_once() {
    let harness = control_manager();

    let current = harness.manager.speak(&harness.token, queued("current"));
    assert_eq!(recv_started(&harness.started), "current");

    // Queue a victim, then interrupt: the interrupt cancels "current" and
    // drops "queued-victim" before speaking.
    let victim = harness
        .manager
        .speak(&harness.token, queued("queued-victim"));
    let urgent = harness.manager.speak(
        &harness.token,
        utterance("urgent", SpeechPriority::Interrupt),
    );

    assert_eq!(recv_started(&harness.started), "urgent");
    harness.finish.send(()).unwrap();

    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (current, UtteranceEnding::Cancelled),
            (victim, UtteranceEnding::Cancelled),
            (urgent, UtteranceEnding::Completed),
        ]
    );
}

/// What runs after the queued utterances runs on the queue thread after
/// each utterance given before it was announced queued, so that the
/// end-to-end harness's idle reply, given from it, comes after the speech
/// frame of everything said before it.
#[test]
fn what_runs_after_the_queued_follows_each_announced_queued() {
    let harness = control_manager();
    let _ = harness.manager.speak(&harness.token, queued("one"));
    let _ = harness.manager.speak(&harness.token, queued("two"));
    let recorder = Arc::clone(&harness.recorder);
    let (done_tx, done_rx) = unbounded();
    harness.manager.after_queued(move || {
        recorder.queued.lock().unwrap().push("after".to_owned());
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(STEP_TIMEOUT)
        .expect("the queue thread answers");
    assert_eq!(
        *harness.recorder.queued.lock().unwrap(),
        ["queued one", "queued two", "after"]
    );
    for text in ["one", "two"] {
        assert_eq!(recv_started(&harness.started), text);
        harness.finish.send(()).unwrap();
    }
}

#[test]
fn failed_synthesis_ends_the_utterance_as_failed_and_speech_carries_on() {
    let harness = control_manager();

    let failing = harness.manager.speak(&harness.token, queued("fail"));
    assert_eq!(recv_started(&harness.started), "fail");
    let next = harness.manager.speak(&harness.token, queued("next"));
    assert_eq!(recv_started(&harness.started), "next");
    harness.finish.send(()).unwrap();

    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (
                failing,
                UtteranceEnding::Failed("synthesis failed: asked to fail".to_owned())
            ),
            (next, UtteranceEnding::Completed),
        ]
    );
}

#[test]
fn renders_tokens_through_capture_synth() {
    let (manager, token, log, recorder) = capture_manager();

    let id = manager.speak(
        &token,
        Utterance {
            trace_id: TRACE,
            priority: SpeechPriority::Queued,
            segments: vec![
                UtteranceSegment::text("Settings"),
                UtteranceSegment::new(SegmentContent::Role(Role::MenuItem)),
            ],
            source: None,
            say_all: false,
            validity: None,
        },
    );

    let marker = manager.speak(&token, queued("marker"));
    assert_eq!(
        recorder.endings_before(marker),
        vec![(id, UtteranceEnding::Completed)]
    );
    let texts: Vec<String> = log
        .lock()
        .unwrap()
        .iter()
        .map(|record| record.sequence.text())
        .collect();
    assert_eq!(texts, ["Settings menu item", "marker"]);
}

fn about(text: &str, node: u64) -> Utterance {
    Utterance {
        say_all: false,
        validity: Some(FocusValidity {
            node: NodeId::new(node),
            window: None,
        }),
        ..queued(text)
    }
}

/// Plays `length` of quiet tone through a source of its own on `mixer` and
/// waits until it has all played.
fn play_to_the_end(probe: &mut SpeechLane, ended: &Receiver<UtteranceEnding>, length: Duration) {
    let utterance = UtteranceId(u64::MAX);
    probe.register(utterance, TRACE, 0);
    let frames =
        usize::try_from(length.as_millis()).unwrap() * FORMAT.sample_rate.get() as usize / 1_000;
    assert!(
        probe
            .write(utterance, FORMAT, &vec![1_000i16; frames])
            .is_continue(),
        "the probe's audio is accepted"
    );
    probe.finish(utterance);
    assert_eq!(
        ended.recv_timeout(STEP_TIMEOUT).expect("the probe ended"),
        UtteranceEnding::Completed
    );
}

/// A silent synth with a pitch setting that records the pitch it held for
/// each piece of text it spoke.
struct PitchSynth {
    pitch: i32,
    spoken: Arc<Mutex<Vec<(String, i32)>>>,
}

impl SynthDriver for PitchSynth {
    fn id(&self) -> SynthId {
        SynthId::new("pitch")
    }

    fn supported_settings(&self) -> Vec<verbatim_speech::SettingDescriptor> {
        vec![verbatim_speech::SettingDescriptor::standard_numeric(
            "pitch",
            "setting-pitch",
        )]
    }

    fn setting(&self, id: &SettingId) -> Option<SettingValue> {
        (id.0.as_str() == "pitch").then_some(SettingValue::Number(self.pitch))
    }

    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError> {
        match (id.0.as_str(), value) {
            ("pitch", SettingValue::Number(pitch)) => {
                self.pitch = pitch;
                Ok(())
            }
            _ => Err(SynthError::Setting(format!("no setting {id}"))),
        }
    }

    fn places_marks(&self) -> bool {
        true
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        self.spoken
            .lock()
            .unwrap()
            .push((sequence.text(), self.pitch));
        let _ = sink.push_pcm(FORMAT, &[1_000i16; 64]);
        Ok(())
    }
}

/// NVDA's raised pitch for capitals when spelling: the capital is spoken
/// with the pitch setting 30 higher, and the setting is put back after.
#[test]
fn a_spelled_capital_is_spoken_at_a_raised_pitch() {
    let spoken = Arc::new(Mutex::new(Vec::new()));
    let for_factory = Arc::clone(&spoken);
    let mut registry = SynthRegistry::new();
    registry.register(
        SynthId::new("pitch"),
        "Pitch synth",
        Box::new(move || {
            Ok(Box::new(PitchSynth {
                pitch: 50,
                spoken: Arc::clone(&for_factory),
            }) as Box<dyn SynthDriver>)
        }),
    );
    let recorder = Arc::new(Recorder::default());
    let (manager, token, _sounds) = SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new("pitch"),
        settings: Box::new(TestStore::default()),
        mixer: mixer(),
        events: Arc::clone(&recorder) as Arc<dyn SpeechEvents>,
        theme: theme_without_sounds(),
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .expect("pipeline starts");

    let spelled = manager.speak(
        &token,
        Utterance {
            segments: vec![
                UtteranceSegment::text("a"),
                UtteranceSegment::new(SegmentContent::SpelledCapital("B".to_owned())),
                UtteranceSegment::text("c"),
            ],
            ..queued("unused")
        },
    );
    let after = manager.speak(&token, queued("after"));
    let marker = manager.speak(&token, queued("marker"));
    assert_eq!(
        recorder.endings_before(marker),
        vec![
            (spelled, UtteranceEnding::Completed),
            (after, UtteranceEnding::Completed),
        ]
    );
    assert_eq!(
        *spoken.lock().unwrap(),
        vec![
            ("a".to_owned(), 50),
            ("B".to_owned(), 80),
            ("c".to_owned(), 50),
            ("after".to_owned(), 50),
            ("marker".to_owned(), 50),
        ]
    );
}
