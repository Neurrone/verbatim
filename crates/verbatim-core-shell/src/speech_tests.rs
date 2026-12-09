//! The bridge between Core and today's speech pipeline: what it tells Core
//! of what speech reached, and the settings it gives a synthesizer.

use std::collections::BTreeMap;
use std::time::Instant;

use std::sync::Mutex;
use verbatim_config::{ConfigValue, SpeechConfig};
use verbatim_model::{CallerUtteranceId, TraceId, UtteranceEnding, UtteranceId};

use verbatim_control::plane::Broadcast;
use verbatim_core_rewrite::SpeechProgress;
use verbatim_speech::{
    IndexMark, SettingId, SettingValue, SpeechEvents, SpeechSettingsStore, SynthId,
};

use super::{ReadOnly, Sink, ToCoreEvents};

/// What Core is told and the plane is reported, in the one order they
/// were sent in, each as its `Debug` text.
#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl Sink for Heard {
    fn tell(&self, progress: SpeechProgress) {
        self.0
            .lock()
            .expect("unpoisoned")
            .push(format!("told {progress:?}"));
    }

    fn report(&self, broadcast: Broadcast) {
        let frame = broadcast.frame();
        self.0
            .lock()
            .expect("unpoisoned")
            .push(format!("frame {frame:?}"));
    }
}

/// The events, telling and reporting to a record of both.
fn told() -> ToCoreEvents<Heard> {
    ToCoreEvents {
        sink: Heard::default(),
    }
}

/// Everything told and reported since the last call, in order.
fn taken(events: &ToCoreEvents<Heard>) -> Vec<String> {
    std::mem::take(&mut *events.sink.0.lock().expect("unpoisoned"))
}

/// Core's first utterance.
const CORES: UtteranceId = CallerUtteranceId::FIRST.id();

#[test]
fn a_mark_and_the_end_of_cores_utterance_are_told_to_core_in_order() {
    let events = told();
    let now = Instant::now();
    events.mark_reached(CORES, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(CORES, TraceId::mint(), &UtteranceEnding::Completed, now);
    assert_eq!(
        taken(&events),
        [
            "told Mark { utterance: UtteranceId(1), mark: 3 }",
            "frame SpeechEnded { utterance: UtteranceId(1), ending: Completed }",
            "told Ended { utterance: UtteranceId(1) }",
        ]
    );
}

/// Every utterance's speech is reported to the plane, the pipeline's own
/// too, with its text, and its start.
#[test]
fn speech_is_reported_to_the_plane() {
    let events = told();
    let now = Instant::now();
    let own = UtteranceId::PIPELINE_FIRST;
    let trace = TraceId::mint();
    events.utterance_queued(own, trace, "hello", now);
    events.audio_started(own, trace, false, now);
    let reported = taken(&events);
    let reported: Vec<_> = reported.iter().map(|frame| strip_times(frame)).collect();
    assert_eq!(
        reported,
        [
            format!(
                "frame Speech {{ utterance: {own:?}, trace_id: {trace:?}, text: \"hello\", event_observed_at_ms: None, queued_at_ms: _ }}"
            ),
            format!("frame SpeechStarted {{ utterance: {own:?}, at_ms: _ }}"),
        ]
    );
}

/// `frame` with each time in milliseconds written as `_`.
fn strip_times(frame: &str) -> String {
    let mut shown = String::new();
    let mut rest = frame;
    while let Some(at) = rest.find("_ms: ") {
        let (before, after) = rest.split_at(at + "_ms: ".len());
        shown.push_str(before);
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        if digits == 0 {
            rest = after;
            continue;
        }
        shown.push('_');
        rest = &after[digits..];
    }
    shown.push_str(rest);
    shown
}

/// The pipeline's own utterances, its sounds and its own speech, are no
/// utterances of Core's.
#[test]
fn what_speech_reached_of_the_pipelines_own_utterance_is_not_told() {
    let events = told();
    let now = Instant::now();
    let own = UtteranceId::PIPELINE_FIRST;
    events.mark_reached(own, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(own, TraceId::mint(), &UtteranceEnding::Completed, now);
    assert_eq!(
        taken(&events),
        ["frame SpeechEnded { utterance: UtteranceId(9223372036854775808), ending: Completed }"]
    );
}

/// Core numbers its marks in 32 bits; a larger mark is a defect, logged, and
/// not told.
#[test]
fn a_mark_core_never_numbers_is_not_told() {
    let events = told();
    let beyond = IndexMark(u64::from(u32::MAX) + 1);
    let defects = crate::tests::defects_logged(|| {
        events.mark_reached(CORES, TraceId::mint(), beyond, Instant::now());
    });
    assert_eq!(defects, 1);
    assert_eq!(taken(&events), [""; 0]);
}

/// The speech section, holding one synthesizer's `settings`.
fn section(settings: &[(&str, ConfigValue)]) -> ReadOnly {
    let held = settings
        .iter()
        .map(|(id, value)| ((*id).to_owned(), value.clone()));
    let synth_settings = BTreeMap::from([("espeak".to_owned(), held.collect())]);
    ReadOnly(SpeechConfig {
        synth_settings,
        ..SpeechConfig::default()
    })
}

#[test]
fn a_synthesizers_saved_settings_are_given_as_their_kinds() {
    let read = section(&[
        ("rate", ConfigValue::Integer(40)),
        ("variant", ConfigValue::Text("max".to_owned())),
        ("rate_boost", ConfigValue::Flag(true)),
    ]);
    // In the order of their ids.
    assert_eq!(
        read.saved(&SynthId::new("espeak")),
        [
            (SettingId::new("rate"), SettingValue::Number(40)),
            (SettingId::new("rate_boost"), SettingValue::Toggle(true)),
            (
                SettingId::new("variant"),
                SettingValue::Choice("max".to_owned())
            ),
        ]
    );
    assert_eq!(read.saved(&SynthId::new("onecore")), []);
}

/// A number the settings file holds beyond what a synthesizer's setting
/// takes is left out, and the synthesizer keeps its own value; the others
/// are given.
#[test]
fn a_saved_number_out_of_range_is_left_out() {
    let read = section(&[
        ("pitch", ConfigValue::Integer(i64::from(i32::MAX) + 1)),
        ("rate", ConfigValue::Integer(i64::from(i32::MIN))),
    ]);
    assert_eq!(
        read.saved(&SynthId::new("espeak")),
        [(SettingId::new("rate"), SettingValue::Number(i32::MIN))]
    );
}
