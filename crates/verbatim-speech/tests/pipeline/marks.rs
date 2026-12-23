//! Marks: kept with their utterance when it is cut off or fails, and placed by
//! the synthesizer or by a split.

use std::sync::{Arc, Mutex};
use verbatim_recording::recorder::testing::by;

use crossbeam_channel::unbounded;
use verbatim_model::{
    SegmentContent, SpeechMark, SpeechPriority, Utterance, UtteranceEnding, UtteranceSegment,
};
use verbatim_speech::{
    IndexMark, SettingId, SettingValue, SpeechEvents, SpeechItem, SpeechManager,
    SpeechManagerConfig, SpeechSequence, SynthDriver, SynthError, SynthId, SynthRegistry,
    SynthSink,
};

use crate::rig::{
    FORMAT, Recorder, STEP_TIMEOUT, TestStore, capture_manager, control_manager_reporting, mixer,
    queued, recv_started, theme_without_sounds, utterance,
};

/// An utterance of `text` between index marks `marks`, queued.
fn marked(text: &str, marks: [u32; 2]) -> Utterance {
    Utterance {
        segments: vec![
            UtteranceSegment::new(SegmentContent::Mark(SpeechMark(marks[0]))),
            UtteranceSegment::text(text),
            UtteranceSegment::new(SegmentContent::Mark(SpeechMark(marks[1]))),
        ],
        ..queued(text)
    }
}

/// Every utterance with marks that is cut off, the one being spoken and
/// one still waiting, is reported once with all its marks, so the reducer
/// waiting on them hears of the cut; an utterance with marks that plays to
/// its end, or one with none, is not.
#[test]
fn utterances_with_marks_cut_off_are_reported_with_their_marks() {
    let (cut_tx, cut_rx) = unbounded();
    let harness = control_manager_reporting(Some(cut_tx));
    let current = harness
        .manager
        .speak(&harness.token, marked("current", [1, 2]));
    assert_eq!(recv_started(&harness.started), "current");
    let waiting = harness
        .manager
        .speak(&harness.token, marked("waiting", [3, 4]));
    let _plain = harness.manager.speak(&harness.token, queued("plain"));
    let urgent = harness.manager.speak(
        &harness.token,
        utterance("urgent", SpeechPriority::Interrupt),
    );
    // The waiting one is ended by the queue thread as the cut is made, the
    // current one when the mixer has stopped it.
    let reported = vec![
        cut_rx.recv_timeout(STEP_TIMEOUT).expect("a cut reported"),
        cut_rx
            .recv_timeout(STEP_TIMEOUT)
            .expect("a second cut reported"),
    ];
    assert_eq!(
        reported,
        vec![
            (waiting, vec![SpeechMark(3), SpeechMark(4)], false),
            (current, vec![SpeechMark(1), SpeechMark(2)], false),
        ]
    );
    assert_eq!(recv_started(&harness.started), "urgent");
    harness.finish.send(()).unwrap();
    // One with marks played to its end.
    let heard = harness
        .manager
        .speak(&harness.token, marked("heard", [5, 6]));
    assert_eq!(recv_started(&harness.started), "heard");
    harness.finish.send(()).unwrap();
    let endings = harness.recorder.endings_through(heard);
    assert_eq!(endings.last(), Some(&(heard, UtteranceEnding::Completed)));
    assert!(endings.contains(&(urgent, UtteranceEnding::Completed)));
    // The mixer hands the queue thread an ending before it reports it, so
    // everything the queue thread could report of "heard" is before this.
    let (done_tx, done_rx) = unbounded();
    harness.manager.after_queued(
        move || {
            let _ = done_tx.send(());
        },
        &by(),
    );
    done_rx
        .recv_timeout(STEP_TIMEOUT)
        .expect("the queue thread answers");
    assert_eq!(cut_rx.try_recv().ok(), None);
}

/// An utterance with marks that fails is reported as failed, not cut, so
/// what waited on its marks carries on past it.
#[test]
fn an_utterance_with_marks_that_fails_is_reported_as_failed() {
    let (cut_tx, cut_rx) = unbounded();
    let harness = control_manager_reporting(Some(cut_tx));
    let failing = harness
        .manager
        .speak(&harness.token, marked("fail", [1, 2]));
    assert_eq!(recv_started(&harness.started), "fail");
    assert_eq!(
        cut_rx
            .recv_timeout(STEP_TIMEOUT)
            .expect("the failure reported"),
        (failing, vec![SpeechMark(1), SpeechMark(2)], true)
    );
}

/// "one", mark 1, "two", mark 2, queued.
fn one_two_marked() -> Utterance {
    Utterance {
        segments: vec![
            UtteranceSegment::text("one"),
            UtteranceSegment::new(SegmentContent::Mark(SpeechMark(1))),
            UtteranceSegment::text("two"),
            UtteranceSegment::new(SegmentContent::Mark(SpeechMark(2))),
        ],
        ..queued("unused")
    }
}

#[test]
fn a_synth_that_cannot_place_marks_gets_the_sequence_split_and_marks_stay_exact() {
    let (manager, token, log, recorder) = capture_manager();

    let id = manager.speak(&token, one_two_marked());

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
    assert_eq!(
        texts,
        ["one", "two", "marker"],
        "one synthesis per piece, no marks inside"
    );
    assert_eq!(
        *recorder.marks.lock().unwrap(),
        vec![(id, SpeechMark(1)), (id, SpeechMark(2))]
    );
}

/// A silent synth that places marks itself: it records each sequence it is
/// given, pushes audio for each text item, and reports each mark where it
/// stands.
struct MarkPlacingSynth {
    given: Arc<Mutex<Vec<Vec<SpeechItem>>>>,
}

impl SynthDriver for MarkPlacingSynth {
    fn id(&self) -> SynthId {
        SynthId::new("marks")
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
        self.given.lock().unwrap().push(sequence.items.clone());
        for item in &sequence.items {
            match item {
                SpeechItem::Text(_) => {
                    let _ = sink.push_pcm(FORMAT, &[1_000i16; 64]);
                }
                SpeechItem::Mark(mark) => sink.index_reached(*mark),
                SpeechItem::Pitch(_) | SpeechItem::Sound(_) => {}
            }
        }
        Ok(())
    }
}

/// A synthesizer that places marks itself, as eSpeak NG and `OneCore` do, is
/// given the whole sequence, marks included, in one call, and the marks it
/// reports are the ones playback reaches.
#[test]
fn a_synth_that_places_marks_gets_the_whole_sequence_in_one_call() {
    let given = Arc::new(Mutex::new(Vec::new()));
    let for_factory = Arc::clone(&given);
    let mut registry = SynthRegistry::new();
    registry.register(
        SynthId::new("marks"),
        "Mark-placing synth",
        Box::new(move |_| {
            Ok(Box::new(MarkPlacingSynth {
                given: Arc::clone(&for_factory),
            }) as Box<dyn SynthDriver>)
        }),
    );
    let recorder = Arc::new(Recorder::default());
    let (manager, token, _sounds) = SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new("marks"),
        settings: Box::new(TestStore::default()),
        mixer: mixer(),
        events: Arc::clone(&recorder) as Arc<dyn SpeechEvents>,
        theme: theme_without_sounds(),
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .expect("pipeline starts");

    let id = manager.speak(&token, one_two_marked());

    let marker = manager.speak(&token, queued("marker"));
    assert_eq!(
        recorder.endings_before(marker),
        vec![(id, UtteranceEnding::Completed)]
    );
    assert_eq!(
        *given.lock().unwrap(),
        vec![
            vec![
                SpeechItem::Text("one".to_owned()),
                SpeechItem::Mark(IndexMark::Speech(SpeechMark(1))),
                SpeechItem::Text("two".to_owned()),
                SpeechItem::Mark(IndexMark::Speech(SpeechMark(2))),
            ],
            vec![SpeechItem::Text("marker".to_owned())]
        ]
    );
    assert_eq!(
        *recorder.marks.lock().unwrap(),
        vec![(id, SpeechMark(1)), (id, SpeechMark(2))]
    );
}
