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
    let last_key = std::sync::Arc::new(verbatim_input_windows::LastKey::new());
    ToCoreEvents {
        sink: Heard::default(),
        ledger: std::sync::Arc::new(crate::latency::Ledger::new(last_key)),
        recorder: verbatim_recording::recorder::unrecorded(),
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
    let before = verbatim_live::core_shell::door::run::now_us();
    let now = Instant::now();
    let after = verbatim_live::core_shell::door::run::now_us();
    events.mark_reached(CORES, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(CORES, TraceId::mint(), &UtteranceEnding::Completed, now);
    let mut told = taken(&events);
    // The mark is stamped with the callback's own time, on the run's clock,
    // within a microsecond and the gap between `at_us`'s two readings.
    let reached = told[0]
        .strip_prefix("told Mark { utterance: UtteranceId(1), mark: 3, reached: Time(")
        .and_then(|rest| rest.strip_suffix(") }"))
        .and_then(|us| us.parse::<u64>().ok())
        .expect("a stamped mark");
    assert!(
        (before.saturating_sub(1)..=after.saturating_add(1_000)).contains(&reached),
        "{reached} outside {before}..={after}"
    );
    "told Mark".clone_into(&mut told[0]);
    assert_eq!(
        told,
        [
            "told Mark",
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

/// The frame of Core's utterance carries the time its key was pressed, in
/// milliseconds on the run's clock, which the ledger read from its path.
#[test]
fn cores_speech_frame_carries_its_keys_time() {
    use std::num::NonZeroU64;
    use verbatim_core_rewrite::Unsaid;
    use verbatim_protocol::cause::{Began, Cause, TraceNumber};
    use verbatim_protocol::peer::Time;

    let events = told();
    let number = TraceNumber::fixture(NonZeroU64::new(17).expect("a trace"));
    let cause = Cause::new(number, Began::Key(Time(5_000_000)), Time(5_000_100));
    let asks = (0, 0, (0, 0, 0));
    let path =
        Unsaid::fixture(cause, (Time(5_000_100), Time(5_000_100)), asks).said(Time(5_000_200));
    events.ledger.said(CORES, path);
    let trace = TraceId::from_raw(17);
    events.utterance_queued(CORES, trace, "hello", Instant::now());
    let reported = taken(&events);
    let reported: Vec<_> = reported.iter().map(|frame| strip_times(frame)).collect();
    assert_eq!(
        reported,
        [format!(
            "frame Speech {{ utterance: {CORES:?}, trace_id: {trace:?}, text: \"hello\", event_observed_at_ms: Some(5000), queued_at_ms: _ }}"
        )]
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

/// Each utterance's queueing, start, mark and end is written as a
/// `speech` line while the process records, its time aside, and a cut
/// is written as one (`docs/design/recording.md`, section 3.6).
#[test]
fn an_utterances_progress_is_written_as_speech_lines() {
    let (memory, _) =
        verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        })
        .expect("a recorder");
    let mut events = told();
    events.recorder = memory.recorder;
    let now = Instant::now();
    let next = UtteranceId(CORES.0 + 1);
    events.utterance_queued(CORES, TraceId::mint(), "hello", now);
    events.audio_started(CORES, TraceId::mint(), true, now);
    events.mark_reached(CORES, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(CORES, TraceId::mint(), &UtteranceEnding::Completed, now);
    events.utterance_ended(next, TraceId::mint(), &UtteranceEnding::Cancelled, now);
    let written: Vec<(&str, serde_json::Value)> = memory
        .written(&verbatim_protocol::api::Lines)
        .expect("a log")
        .into_iter()
        .map(|(kind, content)| {
            let mut content: serde_json::Value = serde_json::from_str(&content).expect("JSON");
            content["item"]
                .as_object_mut()
                .expect("an item")
                .remove("at")
                .expect("a time");
            (kind, content)
        })
        .collect();
    assert_eq!(
        written,
        [
            (
                "speech",
                serde_json::json!({"what": "queued", "item": {"utterance": 1, "text": "hello"}})
            ),
            (
                "speech",
                serde_json::json!({"what": "start", "item": {"utterance": 1, "clocked": true}})
            ),
            (
                "speech",
                serde_json::json!({"what": "mark", "item": {"utterance": 1, "mark": 3}})
            ),
            (
                "speech",
                serde_json::json!({"what": "end", "item": {"utterance": 1, "ending": "Completed"}})
            ),
            (
                "speech",
                serde_json::json!({"what": "cut", "item": {"utterance": 2, "ending": "Cancelled"}})
            ),
        ]
    );
}
