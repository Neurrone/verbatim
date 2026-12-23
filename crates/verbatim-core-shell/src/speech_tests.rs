//! The bridge between Core and today's speech pipeline: what it tells Core
//! of what speech reached, and the settings it gives a synthesizer.

use std::collections::BTreeMap;
use verbatim_recording::recorder::{Carrier, unrecorded};

use std::sync::Mutex;
use verbatim_config::{ConfigValue, Indication, SpeechConfig};
use verbatim_model::{
    CallerUtteranceId, Earcon, SpeechMark, TraceId, UtteranceEnding, UtteranceId,
};

use verbatim_control::plane::Broadcast;
use verbatim_core_rewrite::SpeechProgress;
use verbatim_speech::{SettingId, SettingValue, SpeechEvents, SpeechSettingsStore, SynthId};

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
        lines: Carrier::of(unrecorded()),
    }
}

/// Everything told and reported since the last call, in order.
fn taken(events: &ToCoreEvents<Heard>) -> Vec<String> {
    std::mem::take(&mut *events.sink.0.lock().expect("unpoisoned"))
}

/// The trace Core numbers `number`.
fn trace(number: u64) -> TraceId {
    format!("core-1:{number}").parse().expect("a trace id")
}

/// Core's first utterance.
const CORES: UtteranceId = CallerUtteranceId::FIRST.id();

#[test]
fn a_mark_and_the_end_of_cores_utterance_are_told_to_core_in_order() {
    let events = told();
    let before = verbatim_process::clock::now_us();
    let now = crate::tests::instant();
    let after = verbatim_process::clock::now_us();
    events.mark_reached(CORES, trace(1), SpeechMark(3), now);
    events.utterance_ended(CORES, trace(1), &UtteranceEnding::Completed, now);
    let mut told = taken(&events);
    // The mark is stamped with the callback's own time, on the run's clock,
    // within a microsecond and the gap between `at_us`'s two readings.
    let reached = told[0]
        .strip_prefix("told Mark { utterance: UtteranceId(1), mark: SpeechMark(3), reached: Time(")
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
    let now = crate::tests::instant();
    let own = UtteranceId::PIPELINE_FIRST;
    let trace = trace(1);
    events.utterance_queued(own, trace, "hello", now);
    events.audio_started(own, trace, false, now);
    let reported = taken(&events);
    let reported: Vec<_> = reported.iter().map(|frame| strip_times(frame)).collect();
    assert_eq!(
        reported,
        [
            format!(
                "frame SpeechQueued {{ utterance: {own:?}, trace_id: {trace:?}, text: \"hello\", event_observed_at: None, queued_at: Time(_) }}"
            ),
            format!("frame SpeechStarted {{ utterance: {own:?}, at: Time(_) }}"),
        ]
    );
}

/// The frame of Core's utterance carries the time its key was pressed, which
/// the ledger read from its path.
#[test]
fn cores_speech_frame_carries_its_keys_time() {
    use verbatim_core_rewrite::Unsaid;
    use verbatim_protocol::cause::{Began, Cause};
    use verbatim_protocol::peer::Time;

    let events = told();
    let cause = Cause::new(trace(17), Began::Key(Time(5_000_000)), Time(5_000_100));
    let asks = (0, 0, (0, 0, 0));
    let path = Unsaid::fixture(
        cause,
        (Time(5_000_100), Time(5_000_100)),
        asks,
        (0, 0),
        [0; 4],
    )
    .said(Time(5_000_200));
    events.ledger.said(CORES, path);
    let trace = trace(17);
    events.utterance_queued(CORES, trace, "hello", crate::tests::instant());
    let reported = taken(&events);
    let reported: Vec<_> = reported.iter().map(|frame| strip_times(frame)).collect();
    assert_eq!(
        reported,
        [format!(
            "frame SpeechQueued {{ utterance: {CORES:?}, trace_id: {trace:?}, text: \"hello\", event_observed_at: Some(Time(5000000)), queued_at: Time(_) }}"
        )]
    );
}

/// Speech's start with silent audio and no synthesizer host, so that the
/// capture synthesizer alone starts, whatever `synthesizer` is.
fn configured(synthesizer: &str) -> super::SpeechStart {
    super::SpeechStart {
        section: SpeechConfig {
            synthesizer: Some(synthesizer.to_owned()),
            ..SpeechConfig::default()
        },
        theme: super::ActiveTheme::new(
            super::LoadedTheme::builtin().theme,
            |_| None,
            verbatim_config::Settings::default().theme.options,
        ),
        host: std::path::PathBuf::new(),
        audio: crate::harness::Audio::Silent,
        record: None,
    }
}

/// A start with another synthesizer than the configured one, which failed or
/// has no such id, is told to Core before anything else, once, with their
/// names, in the form its line holds; a start with the configured one tells
/// nothing.
#[test]
fn a_start_with_another_synthesizer_than_the_configured_one_is_told_to_core() {
    use crate::shell::{CoreInbox, Item, ToCore};
    use verbatim_control::plane::ControlPlane;
    use verbatim_live::core_shell::door::link::{RootPort, Woke, port_queue};

    let pipe = crate::shell::test_pipe();
    let plane = ControlPlane::start_on(&pipe, crate::harness::Keyboard::Unhooked, Box::new(drop))
        .expect("the plane");
    let told = |synthesizer: &str| {
        let mut port = RootPort::<ToCore>::new().expect("Core's port");
        let core = CoreInbox::new(port.inbox(), unrecorded());
        let last_key = std::sync::Arc::new(verbatim_input_windows::LastKey::new());
        let ledger = std::sync::Arc::new(crate::latency::Ledger::new(last_key));
        let queue = port_queue().expect("speech's port");
        let inboxes = (core.outside(), plane.inbox());
        let _speech =
            super::Speech::start(configured(synthesizer), queue, inboxes, ledger).expect("speech");
        // What it told is on the port before it has started.
        let waiting = || match port.wait(Some(std::time::Duration::ZERO)).expect("a wait") {
            Woke::Inbox(told) => Some(told),
            Woke::Due => None,
            Woke::Io(io) => panic!("{io:?}"),
        };
        std::iter::from_fn(waiting)
            .flatten()
            .map(|told| {
                let ToCore::Item(item) = told else {
                    panic!("{told:?}");
                };
                let Item::Spoke(progress) = item.item() else {
                    panic!("{item:?}");
                };
                let line = serde_json::to_string(progress).expect("its line");
                serde_json::from_str::<SpeechProgress>(&line).expect("read back")
            })
            .collect::<Vec<_>>()
    };
    let fell_back = |chosen: &str| SpeechProgress::FellBack {
        chosen: chosen.to_owned(),
        used: "Capture (test audio)".to_owned(),
    };
    assert_eq!(told("capture"), []);
    assert_eq!(told("espeak"), [fell_back("eSpeak NG")]);
    assert_eq!(told("absent"), [fell_back("absent")]);
}

/// Speech as it starts hands the plane its ledger's records: what the
/// ledger then finishes is what the plane answers `Latency` with.
#[test]
fn started_speechs_records_are_the_planes_answer() {
    use verbatim_control::client::Client;
    use verbatim_control::plane::ControlPlane;
    use verbatim_control::protocol::{Frame, ReplyPayload, Request};
    use verbatim_core_rewrite::Unsaid;
    use verbatim_live::core_shell::door::link::{RootPort, port_queue};
    use verbatim_protocol::cause::{Began, Cause};
    use verbatim_protocol::peer::Time;

    let pipe = crate::shell::test_pipe();
    let plane = ControlPlane::start_on(&pipe, crate::harness::Keyboard::Unhooked, Box::new(drop))
        .expect("the plane");
    let port = RootPort::<crate::shell::ToCore>::new().expect("Core's port");
    let recorder = verbatim_recording::recorder::unrecorded();
    let core = crate::shell::CoreInbox::new(port.inbox(), recorder);
    let last_key = std::sync::Arc::new(verbatim_input_windows::LastKey::new());
    let ledger = std::sync::Arc::new(crate::latency::Ledger::new(last_key));
    let start = configured("capture");
    let queue = port_queue().expect("speech's port");
    let inboxes = (core.outside(), plane.inbox());
    let _speech = super::Speech::start(start, queue, inboxes, ledger.clone()).expect("speech");

    let cause = Cause::new(trace(17), Began::Key(Time(1_000)), Time(1_100));
    let ran = (Time(1_100), Time(1_100));
    let path = Unsaid::fixture(cause, ran, (0, 0, (0, 0, 0)), (0, 0), [0; 4]).said(Time(1_200));
    ledger.said(CORES, path);
    ledger.queued(CORES, "hello", Time(1_300));
    ledger.audio_started(CORES, false, Time(2_000));

    let mut client = Client::connect_pipe_named(&pipe).expect("a client");
    let answer = client.request(Request::Latency { last_n: 10 });
    let Ok(Frame::Reply {
        payload: ReplyPayload::Latency(records),
        ..
    }) = answer
    else {
        panic!("a latency reply: {answer:?}");
    };
    let traces: Vec<TraceId> = records.iter().map(|record| record.trace_id).collect();
    assert_eq!(traces, [trace(17)]);
}

/// `frame` with the time of its own moment, its `at` or `queued_at`, written
/// as `_`.
fn strip_times(frame: &str) -> String {
    for field in [" at: Time(", " queued_at: Time("] {
        if let Some((before, after)) = frame.split_once(field)
            && let Some((us, rest)) = after.split_once(')')
        {
            assert!(us.parse::<u64>().is_ok(), "{frame}");
            return format!("{before}{field}_){rest}");
        }
    }
    frame.to_owned()
}

/// The pipeline's own utterances, its sounds and its own speech, are no
/// utterances of Core's.
#[test]
fn what_speech_reached_of_the_pipelines_own_utterance_is_not_told() {
    let events = told();
    let now = crate::tests::instant();
    let own = UtteranceId::PIPELINE_FIRST;
    events.mark_reached(own, trace(1), SpeechMark(3), now);
    events.utterance_ended(own, trace(1), &UtteranceEnding::Completed, now);
    assert_eq!(
        taken(&events),
        ["frame SpeechEnded { utterance: UtteranceId(9223372036854775808), ending: Completed }"]
    );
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
/// `speech` line while the process records, its time aside, as is a cut, and
/// a sound played on its own.
#[test]
fn an_utterances_progress_is_written_as_speech_lines() {
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .expect("a recorder");
    let mut events = told();
    events.lines = Carrier::of(memory.recorder);
    let now = crate::tests::instant();
    let next = UtteranceId(CORES.0 + 1);
    events.utterance_queued(CORES, trace(1), "hello", now);
    events.audio_started(CORES, trace(1), true, now);
    events.mark_reached(CORES, trace(1), SpeechMark(3), now);
    events.utterance_ended(CORES, trace(1), &UtteranceEnding::Completed, now);
    events.utterance_ended(next, trace(1), &UtteranceEnding::Cancelled, now);
    events.sound_played(Indication::of_earcon(Earcon::Start), now);
    let written: Vec<(&str, serde_json::Value)> = memory
        .written()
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
            (
                "speech",
                serde_json::json!({"what": "sound", "item": {"indication": "start"}})
            ),
        ]
    );
}
