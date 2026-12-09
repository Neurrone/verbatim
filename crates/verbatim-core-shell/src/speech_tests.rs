//! The bridge between Core and today's speech pipeline: what it tells Core
//! of what speech reached, and the settings it gives a synthesizer.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use verbatim_config::{ConfigValue, SpeechConfig};
use verbatim_model::{CallerUtteranceId, TraceId, UtteranceEnding, UtteranceId};
use verbatim_process::link::{RootPort, Woke};
use verbatim_speech::{
    IndexMark, SettingId, SettingValue, SpeechEvents, SpeechSettingsStore, SynthId,
};

use verbatim_control::protocol::Frame;
use verbatim_process::link::Inbox;

use super::{ReadOnly, Report, ToCoreEvents};
use crate::shell::ToCore;

/// Reports each frame into Core's own inbox, so that the test reads the
/// frames and what Core is told in the one order they were sent in.
struct Beside(Inbox<ToCore>);

impl Report for Beside {
    fn report(&self, frame: Frame) {
        let frame = std::io::Error::other(format!("{frame:?}"));
        self.0
            .send(ToCore::IoFailed(frame))
            .expect("the port takes it");
    }
}

/// A port for Core's thread, and the events that tell it and report
/// beside it.
fn told() -> (RootPort<ToCore>, ToCoreEvents<Beside>) {
    let port = RootPort::new().expect("a port");
    let events = ToCoreEvents {
        core: port.inbox(),
        plane: Beside(port.inbox()),
    };
    (port, events)
}

/// Everything Core's port holds, each as its `Debug` text, a frame
/// reported as `frame` and its text; none when its inbox is empty.
fn taken(port: &mut RootPort<ToCore>) -> Vec<String> {
    let shown = |item: &ToCore| match item {
        ToCore::IoFailed(frame) => format!("frame {frame}"),
        item @ (ToCore::Item(_) | ToCore::PlaneFailed(_)) => format!("{item:?}"),
    };
    match port.wait(Some(Duration::ZERO)).expect("the wait") {
        Woke::Inbox(items) => items.iter().map(shown).collect(),
        Woke::Due => Vec::new(),
        Woke::Io(completion) => panic!("no file is associated: {completion:?}"),
    }
}

/// Core's first utterance.
const CORES: UtteranceId = CallerUtteranceId::FIRST.id();

#[test]
fn a_mark_and_the_end_of_cores_utterance_are_told_to_core_in_order() {
    let (mut port, events) = told();
    let now = Instant::now();
    events.mark_reached(CORES, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(CORES, TraceId::mint(), &UtteranceEnding::Completed, now);
    assert_eq!(
        taken(&mut port),
        [
            "Item(Spoke(Mark { utterance: UtteranceId(1), mark: 3 }))",
            "frame SpeechEnded { utterance: UtteranceId(1), ending: Completed }",
            "Item(Spoke(Ended { utterance: UtteranceId(1) }))",
        ]
    );
}

/// Every utterance's speech is reported to the plane, the pipeline's own
/// too, with its text, and its start.
#[test]
fn speech_is_reported_to_the_plane() {
    let (mut port, events) = told();
    let now = Instant::now();
    let own = UtteranceId::PIPELINE_FIRST;
    let trace = TraceId::mint();
    events.utterance_queued(own, trace, "hello", now);
    events.audio_started(own, trace, false, now);
    let reported = taken(&mut port);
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
    let (mut port, events) = told();
    let now = Instant::now();
    let own = UtteranceId::PIPELINE_FIRST;
    events.mark_reached(own, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(own, TraceId::mint(), &UtteranceEnding::Completed, now);
    assert_eq!(
        taken(&mut port),
        ["frame SpeechEnded { utterance: UtteranceId(9223372036854775808), ending: Completed }"]
    );
}

/// Core numbers its marks in 32 bits; a larger mark is a defect, logged, and
/// not told.
#[test]
fn a_mark_core_never_numbers_is_not_told() {
    let (mut port, events) = told();
    let beyond = IndexMark(u64::from(u32::MAX) + 1);
    let defects = crate::tests::defects_logged(|| {
        events.mark_reached(CORES, TraceId::mint(), beyond, Instant::now());
    });
    assert_eq!(defects, 1);
    assert_eq!(taken(&mut port), [""; 0]);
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
