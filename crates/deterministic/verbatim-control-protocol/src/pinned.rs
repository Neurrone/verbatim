//! The protocol's serialized form, pinned: the exact JSON of every request,
//! frame and reply, and of every enum in them that is this protocol's or the
//! protocol crate's, each variant, with the model's [`UtteranceEnding`]. A
//! client may be of another build, so a change here is a change of the
//! protocol, which [`PROTOCOL_VERSION`] records. The model's other enums,
//! [`Role`] and the states of a [`StateSet`], and the rules' own lists, such as
//! [`Behaviour`], are pinned only in the variants the values here hold.
//!
//! [`pinned!`] matches each enum by its rows' patterns, so a variant without
//! a row does not compile. Each struct and variant is built with every field
//! named, so neither does a field added.
//!
//! What Core is asked ([`Asked`]) is pinned too, as Verbatim's recordings hold it: it
//! is on no wire, so a change of it breaks older recordings, not the protocol.
//!
//! [`pin`] also takes each `null` out in turn, which must be refused.

use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use verbatim_model::property::{Attribute, Attributes};
use verbatim_model::{CellPosition, Pid, Rect, Role, State, StateSet, TableCounts, WindowHandle};
use verbatim_protocol::peer::batch::StepRefusal;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::walk_answers::{PauseWhy, StopWhy};
use verbatim_protocol::peer::{
    AppFailure, AppName, Failure, Id, Keeper, NoAnswer, NotRead, PeerGeneration, ProcessKey,
    RequestNumber, ServedBy, StepFailed, Unanswered, WorkerId,
};
use verbatim_rule_types::{Behaviour, Change, ModuleName, Presentation, RuleId, Transform};

use super::*;

/// `value` is written as `json`, which reads back as what is written the
/// same, and which is refused with any one of its nones left out.
fn pin<T: Serialize + DeserializeOwned>(value: &T, json: &str) {
    assert_eq!(serde_json::to_string(value).expect("written"), json);
    let read: T = serde_json::from_str(json).unwrap_or_else(|error| panic!("{json}: {error}"));
    assert_eq!(serde_json::to_string(&read).expect("written"), json);
    let whole: Value = serde_json::from_str(json).expect("JSON");
    // The keys of a `Value` are in another order, which must not be what a
    // refusal below is for.
    serde_json::from_str::<T>(&whole.to_string())
        .unwrap_or_else(|error| panic!("{whole}: {error}"));
    for none in nones(&whole) {
        let mut missing = whole.clone();
        let (object, key) = none.rsplit_once('/').expect("a pointer to a field");
        missing
            .pointer_mut(object)
            .and_then(Value::as_object_mut)
            .and_then(|object| object.remove(key))
            .expect("the none is there");
        assert!(
            serde_json::from_str::<T>(&missing.to_string()).is_err(),
            "read with its {none} left out: {missing}"
        );
    }
}

/// The pointer to each field of `json` that is `null`.
fn nones(json: &Value) -> Vec<String> {
    let fields: Vec<(String, &Value)> = match json {
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (key.clone(), value))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, item)| (index.to_string(), item))
            .collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Vec::new(),
    };
    fields
        .into_iter()
        .flat_map(|(key, value)| {
            let inside = if value.is_null() {
                vec![String::new()]
            } else {
                nones(value)
            };
            inside.into_iter().map(move |rest| format!("/{key}{rest}"))
        })
        .collect()
}

/// Pins each variant of an enum, a row each: its pattern, and one or more
/// values of it with their JSON.
macro_rules! pinned {
    ($enum:ty: $($variant:pat => [$($value:expr => $json:expr),+ $(,)?]),+ $(,)?) => {{
        // Compiles only while the rows are every variant.
        let _every_variant = |value: &$enum| match value { $($variant => ()),+ };
        $($({
            let value: $enum = $value;
            assert!(matches!(value, $variant), "{value:?} is in another variant's row");
            pin(&value, $json);
        })+)+
    }};
}

fn run() -> ProcessRun {
    ProcessRun {
        pid: Pid::of::<40>(),
        created: 133_000_000_000_000_001,
    }
}

fn trace() -> TraceId {
    "listener-1.2:481".parse().expect("a trace id")
}

fn number(number: u64) -> RequestNumber {
    RequestNumber(NonZeroU64::new(number).expect("not 0"))
}

#[test]
fn every_request_is_pinned() {
    pin(
        &RequestEnvelope {
            id: 7,
            request: Request::Status,
        },
        r#"{"id":7,"request":"Status"}"#,
    );
    pinned!(Request:
        Request::Hello { .. } => [
            Request::Hello { protocol_version: 9 } => r#"{"Hello":{"protocol_version":9}}"#,
        ],
        Request::Status => [Request::Status => r#""Status""#],
        Request::SubscribeEvents => [Request::SubscribeEvents => r#""SubscribeEvents""#],
        Request::SubscribeSpeech => [Request::SubscribeSpeech => r#""SubscribeSpeech""#],
        Request::OpenMenu => [Request::OpenMenu => r#""OpenMenu""#],
        Request::SendKeys { .. } => [
            Request::SendKeys { keys: vec!["shift+tab".into(), "enter".into()] }
                => r#"{"SendKeys":{"keys":["shift+tab","enter"]}}"#,
        ],
        Request::Latency { .. } => [
            Request::Latency { last_n: 10 } => r#"{"Latency":{"last_n":10}}"#,
        ],
        Request::DumpTree { .. } => [
            Request::DumpTree { locations: true } => r#"{"DumpTree":{"locations":true}}"#,
        ],
        Request::DumpRecorder => [Request::DumpRecorder => r#""DumpRecorder""#],
        Request::StartRecording { .. } => [
            Request::StartRecording { folder: r"C:\r".into(), video: true }
                => r#"{"StartRecording":{"folder":"C:\\r","video":true}}"#,
        ],
        Request::StopRecording => [Request::StopRecording => r#""StopRecording""#],
        Request::Quit => [Request::Quit => r#""Quit""#],
        Request::AwaitIdle { .. } => [
            Request::AwaitIdle { after_input: Some(3), timeout_us: 1_500_000 }
                => r#"{"AwaitIdle":{"after_input":3,"timeout_us":1500000}}"#,
            Request::AwaitIdle { after_input: None, timeout_us: 0 }
                => r#"{"AwaitIdle":{"after_input":null,"timeout_us":0}}"#,
        ],
        Request::DumpFocus => [Request::DumpFocus => r#""DumpFocus""#],
        Request::DumpQueue => [Request::DumpQueue => r#""DumpQueue""#],
        Request::ReloadRules { .. } => [
            Request::ReloadRules { of: ReloadOf::All } => r#"{"ReloadRules":{"of":"All"}}"#,
        ],
        Request::InjectFault { .. } => [
            Request::InjectFault { fault: InjectedFault::Hang }
                => r#"{"InjectFault":{"fault":"Hang"}}"#,
        ],
    );
    pinned!(ReloadOf:
        ReloadOf::All => [ReloadOf::All => r#""All""#],
        ReloadOf::Module(_) => [
            ReloadOf::Module("Excel".into()) => r#"{"Module":"Excel"}"#,
        ],
    );
    pinned!(InjectedFault:
        InjectedFault::PanicCore => [InjectedFault::PanicCore => r#""PanicCore""#],
        InjectedFault::PanicThread => [InjectedFault::PanicThread => r#""PanicThread""#],
        InjectedFault::PanicHook => [InjectedFault::PanicHook => r#""PanicHook""#],
        InjectedFault::Crash => [InjectedFault::Crash => r#""Crash""#],
        InjectedFault::FastFail => [InjectedFault::FastFail => r#""FastFail""#],
        InjectedFault::Hang => [InjectedFault::Hang => r#""Hang""#],
    );
}

/// What Core is asked, as a recording holds it: one made before a change of these types
/// is read after it.
#[test]
fn every_recorded_request_is_pinned() {
    type Recorded = Asked<(), String>;
    pinned!(Recorded:
        Asked::Read(_) => [Asked::Read(Read::Status(())) => r#"{"Read":"Status"}"#],
        Asked::AwaitIdle { .. } => [
            Asked::AwaitIdle { after: Some(7), within: Duration::from_millis(1_500), reply: () }
                => r#"{"AwaitIdle":{"after":7,"within":{"secs":1,"nanos":500000000}}}"#,
            Asked::AwaitIdle { after: None, within: Duration::from_secs(1), reply: () }
                => r#"{"AwaitIdle":{"after":null,"within":{"secs":1,"nanos":0}}}"#,
        ],
        Asked::DumpTree { .. } => [
            Asked::DumpTree { locations: true, reply: () } => r#"{"DumpTree":{"locations":true}}"#,
        ],
        Asked::ReloadRules { .. } => [
            Asked::ReloadRules { of: ReloadOf::All, reply: () }
                => r#"{"ReloadRules":{"of":"All"}}"#,
            Asked::ReloadRules { of: ReloadOf::Module("explorer".into()), reply: () }
                => r#"{"ReloadRules":{"of":{"Module":"explorer"}}}"#,
        ],
        Asked::Quit => [Asked::Quit => r#""Quit""#],
        Asked::OpenMenu(()) => [Asked::OpenMenu(()) => r#""OpenMenu""#],
        Asked::DumpRecorder(()) => [Asked::DumpRecorder(()) => r#""DumpRecorder""#],
        Asked::StartRecording { .. } => [
            Asked::StartRecording { folder: r"C:\kept".into(), video: false, reply: () }
                => r#"{"StartRecording":{"folder":"C:\\kept","video":false}}"#,
        ],
        Asked::StopRecording(()) => [Asked::StopRecording(()) => r#""StopRecording""#],
        Asked::InjectFault(_) => [
            Asked::InjectFault(CoreFault::Hang) => r#"{"InjectFault":"hang"}"#,
        ],
    );
    pinned!(Read<()>:
        Read::Status(()) => [Read::Status(()) => r#""Status""#],
        Read::Focus(()) => [Read::Focus(()) => r#""Focus""#],
        Read::Queue(()) => [Read::Queue(()) => r#""Queue""#],
    );
    pinned!(CoreFault:
        CoreFault::PanicCore => [CoreFault::PanicCore => r#""panic_core""#],
        CoreFault::PanicThread => [CoreFault::PanicThread => r#""panic_thread""#],
        CoreFault::Crash => [CoreFault::Crash => r#""crash""#],
        CoreFault::FastFail => [CoreFault::FastFail => r#""fast_fail""#],
        CoreFault::Hang => [CoreFault::Hang => r#""hang""#],
    );
}

#[test]
fn every_frame_is_pinned() {
    let utterance = UtteranceId(3);
    pinned!(Frame:
        Frame::Reply { .. } => [
            Frame::Reply { to: 7, payload: ReplyPayload::Ok }
                => r#"{"Reply":{"to":7,"payload":"Ok"}}"#,
        ],
        Frame::Error { .. } => [
            Frame::Error { to: 7, message: "why".into() }
                => r#"{"Error":{"to":7,"message":"why"}}"#,
        ],
        Frame::JobStarted { .. } => [
            Frame::JobStarted {
                trace_id: trace(),
                at: Time(1_700_000_000_000_001),
                job: "focus".into(),
                event: Some("focus".into()),
                place: JobPlace::Window {
                    served_by: ServedBy::Process(ProcessKey::Run(run())),
                    window: WindowHandle::of::<9>(),
                },
            } => r#"{"JobStarted":{"trace_id":"listener-1.2:481","at":1700000000000001,"job":"focus","event":"focus","place":{"Window":{"served_by":{"Process":{"Run":{"pid":40,"created":133000000000000001}}},"window":9}}}}"#,
            Frame::JobStarted {
                trace_id: trace(),
                at: Time(5),
                job: "pump".into(),
                event: None,
                place: JobPlace::Nowhere,
            } => r#"{"JobStarted":{"trace_id":"listener-1.2:481","at":5,"job":"pump","event":null,"place":"Nowhere"}}"#,
        ],
        Frame::SpeechQueued { .. } => [
            Frame::SpeechQueued {
                utterance,
                trace_id: trace(),
                text: "OK".into(),
                event_observed_at: Some(Time(1_700_000_000_000_001)),
                queued_at: Time(1_700_000_000_005_002),
            } => r#"{"SpeechQueued":{"utterance":3,"trace_id":"listener-1.2:481","text":"OK","event_observed_at":1700000000000001,"queued_at":1700000000005002}}"#,
            Frame::SpeechQueued {
                utterance,
                trace_id: trace(),
                text: String::new(),
                event_observed_at: None,
                queued_at: Time(5),
            } => r#"{"SpeechQueued":{"utterance":3,"trace_id":"listener-1.2:481","text":"","event_observed_at":null,"queued_at":5}}"#,
        ],
        Frame::SpeechStarted { .. } => [
            Frame::SpeechStarted { utterance, at: Time(5) }
                => r#"{"SpeechStarted":{"utterance":3,"at":5}}"#,
        ],
        Frame::SpeechEnded { .. } => [
            Frame::SpeechEnded { utterance, ending: UtteranceEnding::Completed }
                => r#"{"SpeechEnded":{"utterance":3,"ending":"Completed"}}"#,
            Frame::SpeechEnded { utterance, ending: UtteranceEnding::Cancelled }
                => r#"{"SpeechEnded":{"utterance":3,"ending":"Cancelled"}}"#,
            Frame::SpeechEnded { utterance, ending: UtteranceEnding::Failed("why".into()) }
                => r#"{"SpeechEnded":{"utterance":3,"ending":{"Failed":"why"}}}"#,
        ],
        Frame::OutpostEnded { .. } => [
            Frame::OutpostEnded { program: run(), end: ChildEnd::EndedByCore }
                => r#"{"OutpostEnded":{"program":{"pid":40,"created":133000000000000001},"end":"EndedByCore"}}"#,
        ],
        Frame::Sound { .. } => [
            Frame::Sound { indication: "exit".into(), at: Time(5) }
                => r#"{"Sound":{"indication":"exit","at":5}}"#,
        ],
        Frame::SpeechPaused { .. } => [
            Frame::SpeechPaused { paused: true, at: Time(5) }
                => r#"{"SpeechPaused":{"paused":true,"at":5}}"#,
        ],
    );
}

/// What every API reads of a dumped node, each read in a way no other
/// field is, its location `location`.
fn properties(location: Location) -> DumpedProperties {
    DumpedProperties {
        role: Err(AppFailure::TimedOut),
        name: Ok(None),
        value: Ok(Some("on".into())),
        states: Ok(Some(StateSet::default())),
        description: Ok(Some("about".into())),
        keyboard_shortcut: Err(AppFailure::Unreadable),
        position_in_set: Ok(Some(5)),
        set_size: Ok(Some(6)),
        level: Ok(None),
        class_name: Ok(Some("Button".into())),
        location,
    }
}

/// [`properties`]' JSON, its location's `location`.
fn properties_json(location: &str) -> String {
    format!(
        r#"{{"role":{{"Err":"TimedOut"}},"name":{{"Ok":null}},"value":{{"Ok":"on"}},"states":{{"Ok":0}},"description":{{"Ok":"about"}},"keyboard_shortcut":{{"Err":"Unreadable"}},"position_in_set":{{"Ok":5}},"set_size":{{"Ok":6}},"level":{{"Ok":null}},"class_name":{{"Ok":"Button"}},"location":{location}}}"#
    )
}

fn recording_stopped() -> ReplyPayload {
    ReplyPayload::RecordingStopped {
        path: r"C:\r".into(),
        short: vec![ShortLog {
            log: "core-7.1".into(),
            why: "no".into(),
        }],
    }
}

#[test]
fn every_reply_is_pinned() {
    let rect = Rect {
        left: -1,
        top: 2,
        width: 3,
        height: 4,
    };
    let root = DumpedNode::Uia {
        properties: properties(Location::Read(Ok(Some(rect)))),
        cell: Ok(Some(CellPosition { row: 8, column: 9 })),
        table_counts: Ok(Some(TableCounts {
            rows: 11,
            columns: 12,
        })),
        children: vec![DumpedNode::Msaa {
            properties: properties(Location::Read(Err(AppFailure::TimedOut))),
            children: Vec::new(),
        }],
    };
    let root_json = format!(
        r#"{{"Uia":{{"properties":{},"cell":{{"Ok":{{"row":8,"column":9}}}},"table_counts":{{"Ok":{{"rows":11,"columns":12}}}},"children":[{{"Msaa":{{"properties":{},"children":[]}}}}]}}}}"#,
        properties_json(r#"{"Read":{"Ok":{"left":-1,"top":2,"width":3,"height":4}}}"#),
        properties_json(r#"{"Read":{"Err":"TimedOut"}}"#),
    );
    let asked = |asked| {
        ReplyPayload::Queue(QueueReport {
            pending: Vec::new(),
            asked,
            held: Vec::new(),
        })
    };
    pinned!(ReplyPayload:
        ReplyPayload::Hello { .. } => [
            ReplyPayload::Hello { protocol_version: 8 } => r#"{"Hello":{"protocol_version":8}}"#,
        ],
        ReplyPayload::Ok => [ReplyPayload::Ok => r#""Ok""#],
        ReplyPayload::Status(_) => [
            ReplyPayload::Status(StatusInfo {
                pid: Pid::of::<1>(),
                version: "v".into(),
                active_synth: Some("espeak".into()),
                outposts: vec![OutpostStatus {
                    program: run(),
                    state: OutpostState::Restarting,
                }],
                ready: true,
            }) => r#"{"Status":{"pid":1,"version":"v","active_synth":"espeak","outposts":[{"program":{"pid":40,"created":133000000000000001},"state":"Restarting"}],"ready":true}}"#,
            ReplyPayload::Status(StatusInfo {
                pid: Pid::of::<1>(),
                version: "v".into(),
                active_synth: None,
                outposts: Vec::new(),
                ready: false,
            }) => r#"{"Status":{"pid":1,"version":"v","active_synth":null,"outposts":[],"ready":false}}"#,
        ],
        ReplyPayload::Latency(_) => [
            ReplyPayload::Latency(vec![
                LatencyRecord {
                    trace_id: trace(),
                    began_at: Time(1),
                    speech_queued_at: Time(2),
                    audio_started_at: Time(10),
                    waited_us: Some(7),
                    stages: vec![
                        LatencyStage {
                            kind: LatencyStageKind::Reads { calls: 5 },
                            duration_us: 6,
                        },
                        LatencyStage {
                            kind: LatencyStageKind::Reducer,
                            duration_us: 4,
                        },
                    ],
                },
                LatencyRecord {
                    trace_id: trace(),
                    began_at: Time(1),
                    speech_queued_at: Time(2),
                    audio_started_at: Time(10),
                    waited_us: None,
                    stages: Vec::new(),
                },
            ]) => r#"{"Latency":[{"trace_id":"listener-1.2:481","began_at":1,"speech_queued_at":2,"audio_started_at":10,"waited_us":7,"stages":[{"kind":{"Reads":{"calls":5}},"duration_us":6},{"kind":"Reducer","duration_us":4}]},{"trace_id":"listener-1.2:481","began_at":1,"speech_queued_at":2,"audio_started_at":10,"waited_us":null,"stages":[]}]}"#,
        ],
        ReplyPayload::DumpTree(_) => [
            ReplyPayload::DumpTree(TreeDump { root, end: DumpEnd::Whole })
                => &format!(r#"{{"DumpTree":{{"root":{root_json},"end":"Whole"}}}}"#),
        ],
        ReplyPayload::TreeNotDumped(_) => [
            ReplyPayload::TreeNotDumped(TreeNotDumped::NoFocus)
                => r#"{"TreeNotDumped":"NoFocus"}"#,
        ],
        ReplyPayload::DumpRecorder { .. } => [
            ReplyPayload::DumpRecorder { path: r"C:\dumps\1.jsonl".into() }
                => r#"{"DumpRecorder":{"path":"C:\\dumps\\1.jsonl"}}"#,
        ],
        ReplyPayload::RecordingStarted { .. } => [
            ReplyPayload::RecordingStarted {
                folder: r"C:\r".into(),
                video: VideoOf::NotAsked,
            } => r#"{"RecordingStarted":{"folder":"C:\\r","video":"NotAsked"}}"#,
        ],
        ReplyPayload::RecordingStopped { .. } => [
            recording_stopped()
                => r#"{"RecordingStopped":{"path":"C:\\r","short":[{"log":"core-7.1","why":"no"}]}}"#,
        ],
        ReplyPayload::Idle => [ReplyPayload::Idle => r#""Idle""#],
        ReplyPayload::NotIdle(_) => [
            ReplyPayload::NotIdle(Outstanding {
                awaited_input: Some(1),
                handled_input: Some(2),
                unanswered: vec![Pid::of::<3>()],
                queue: 4,
                front: Some("five".into()),
                requests: 6,
                unsettled: 7,
                utterances: 8,
                dues: 9,
            }) => r#"{"NotIdle":{"awaited_input":1,"handled_input":2,"unanswered":[3],"queue":4,"front":"five","requests":6,"unsettled":7,"utterances":8,"dues":9}}"#,
            ReplyPayload::NotIdle(Outstanding {
                awaited_input: None,
                handled_input: None,
                unanswered: Vec::new(),
                queue: 0,
                front: None,
                requests: 0,
                unsettled: 0,
                utterances: 0,
                dues: 0,
            }) => r#"{"NotIdle":{"awaited_input":null,"handled_input":null,"unanswered":[],"queue":0,"front":null,"requests":0,"unsettled":0,"utterances":0,"dues":0}}"#,
        ],
        ReplyPayload::Focus(_) => [
            ReplyPayload::Focus(CommittedFocus::None) => r#"{"Focus":"None"}"#,
        ],
        ReplyPayload::Queue(_) => [
            ReplyPayload::Queue(QueueReport {
                pending: vec![
                    PendingEntry {
                        job: "focus".into(),
                        waits: Some(WaitsAt { file: "a.rs".into(), line: 10, column: 11 }),
                    },
                    PendingEntry { job: "tell".into(), waits: None },
                ],
                asked: Some(AskedRequest::Out {
                    number: number(12),
                    of: AskedOf::Outpost(run()),
                    due: Some(Time(13)),
                }),
                held: vec![HeldIds {
                    reader: PeerGeneration(number(14)),
                    ids: vec![Id::mint(Keeper::Root, 15)],
                }],
            }) => r#"{"Queue":{"pending":[{"job":"focus","waits":{"file":"a.rs","line":10,"column":11}},{"job":"tell","waits":null}],"asked":{"Out":{"number":12,"of":{"Outpost":{"pid":40,"created":133000000000000001}},"due":13}},"held":[{"reader":14,"ids":[{"keeper":"Root","number":15}]}]}}"#,
            asked(None) => r#"{"Queue":{"pending":[],"asked":null,"held":[]}}"#,
        ],
        ReplyPayload::RulesReloaded { .. } => [
            ReplyPayload::RulesReloaded {
                generation: 2,
                modules: vec![ModuleReload {
                    module: "Excel".into(),
                    outcome: ReloadOutcome::Removed,
                }],
            } => r#"{"RulesReloaded":{"generation":2,"modules":[{"module":"Excel","outcome":"Removed"}]}}"#,
        ],
    );
    pinned!(VideoOf:
        VideoOf::NotAsked => [VideoOf::NotAsked => r#""NotAsked""#],
        VideoOf::Running => [VideoOf::Running => r#""Running""#],
        VideoOf::Failed => [VideoOf::Failed => r#""Failed""#],
    );
    pinned!(AskedRequest:
        AskedRequest::Out { .. } => [
            AskedRequest::Out { number: number(12), of: AskedOf::Listener, due: None }
                => r#"{"Out":{"number":12,"of":"Listener","due":null}}"#,
        ],
        AskedRequest::NotFound { .. } => [
            AskedRequest::NotFound { number: number(12) } => r#"{"NotFound":{"number":12}}"#,
        ],
    );
    pinned!(AskedOf:
        AskedOf::Listener => [AskedOf::Listener => r#""Listener""#],
        AskedOf::Outpost(_) => [
            AskedOf::Outpost(run())
                => r#"{"Outpost":{"pid":40,"created":133000000000000001}}"#,
        ],
    );
}

/// A message of the file itself names no rule.
#[test]
fn every_outcome_of_a_reload_is_pinned() {
    pinned!(ReloadOutcome:
        ReloadOutcome::Loaded { .. } => [
            ReloadOutcome::Loaded {
                rule_count: 3,
                warnings: vec![RuleMessage {
                    rule: Some("rule \"x\"".into()),
                    key: "when.role".into(),
                    reason: "why".into(),
                }],
            } => r#"{"Loaded":{"rule_count":3,"warnings":[{"rule":"rule \"x\"","key":"when.role","reason":"why"}]}}"#,
        ],
        ReloadOutcome::Refused { .. } => [
            ReloadOutcome::Refused {
                refusals: vec![RuleMessage {
                    rule: None,
                    key: String::new(),
                    reason: "why".into(),
                }],
                old_still_runs: true,
            } => r#"{"Refused":{"refusals":[{"rule":null,"key":"","reason":"why"}],"old_still_runs":true}}"#,
        ],
        ReloadOutcome::Removed => [ReloadOutcome::Removed => r#""Removed""#],
    );
}

/// Each node of a dump is of one API, with only that API's reads, and its
/// location not asked apart from one read as none; the walk's every end and
/// every failure of the dump are typed.
#[test]
fn every_dumped_node_end_and_failure_is_pinned() {
    let leaf = |location| properties(location);
    let not_asked = properties_json(r#""NotAsked""#);
    pinned!(DumpedNode:
        DumpedNode::Uia { .. } => [
            DumpedNode::Uia {
                properties: leaf(Location::NotAsked),
                cell: Err(AppFailure::TimedOut),
                table_counts: Ok(None),
                children: Vec::new(),
            } => &format!(r#"{{"Uia":{{"properties":{not_asked},"cell":{{"Err":"TimedOut"}},"table_counts":{{"Ok":null}},"children":[]}}}}"#),
        ],
        DumpedNode::Msaa { .. } => [
            DumpedNode::Msaa { properties: leaf(Location::NotAsked), children: Vec::new() }
                => &format!(r#"{{"Msaa":{{"properties":{not_asked},"children":[]}}}}"#),
        ],
        DumpedNode::Ia2 { .. } => [
            DumpedNode::Ia2 { properties: leaf(Location::NotAsked), children: Vec::new() }
                => &format!(r#"{{"Ia2":{{"properties":{not_asked},"children":[]}}}}"#),
        ],
    );
    pinned!(Location:
        Location::NotAsked => [Location::NotAsked => r#""NotAsked""#],
        Location::Read(_) => [
            Location::Read(Ok(None)) => r#"{"Read":{"Ok":null}}"#,
            Location::Read(Err(AppFailure::Unreadable)) => r#"{"Read":{"Err":"Unreadable"}}"#,
        ],
    );
    pinned!(DumpEnd:
        DumpEnd::Whole => [DumpEnd::Whole => r#""Whole""#],
        DumpEnd::Paused(_) => [
            DumpEnd::Paused(PauseWhy::Matched) => r#"{"Paused":"Matched"}"#,
            DumpEnd::Paused(PauseWhy::Budget) => r#"{"Paused":"Budget"}"#,
        ],
        DumpEnd::Stopped(_) => [
            DumpEnd::Stopped(StopWhy::Repeated) => r#"{"Stopped":"Repeated"}"#,
            DumpEnd::Stopped(StopWhy::TooDeep) => r#"{"Stopped":"TooDeep"}"#,
        ],
    );
    pinned!(TreeNotDumped:
        TreeNotDumped::NoFocus => [TreeNotDumped::NoFocus => r#""NoFocus""#],
        TreeNotDumped::NoProgram => [TreeNotDumped::NoProgram => r#""NoProgram""#],
        TreeNotDumped::NotRead(_) => [
            TreeNotDumped::NotRead(NotRead::Unanswered(Unanswered::Left))
                => r#"{"NotRead":{"Unanswered":"Left"}}"#,
        ],
    );
    pinned!(NotRead:
        NotRead::Unanswered(_) => [
            NotRead::Unanswered(Unanswered::NotThere) => r#"{"Unanswered":"NotThere"}"#,
        ],
        NotRead::Step(_) => [
            NotRead::Step(StepFailed::NotThere) => r#"{"Step":"NotThere"}"#,
        ],
    );
    pinned!(Unanswered:
        Unanswered::NotThere => [Unanswered::NotThere => r#""NotThere""#],
        Unanswered::NotResponding => [Unanswered::NotResponding => r#""NotResponding""#],
        Unanswered::Left => [Unanswered::Left => r#""Left""#],
        Unanswered::ReaderEnded => [Unanswered::ReaderEnded => r#""ReaderEnded""#],
        Unanswered::Malformed => [Unanswered::Malformed => r#""Malformed""#],
    );
    pinned!(StepFailed:
        StepFailed::NotThere => [StepFailed::NotThere => r#""NotThere""#],
        StepFailed::Failed(_) => [
            StepFailed::Failed(Failure::PastDue) => r#"{"Failed":"PastDue"}"#,
        ],
        StepFailed::Refused(_) => [
            StepFailed::Refused(StepRefusal::Unsupported) => r#"{"Refused":"Unsupported"}"#,
        ],
    );
    pinned!(Failure:
        Failure::Call(_) => [
            Failure::Call(AppFailure::TimedOut) => r#"{"Call":"TimedOut"}"#,
        ],
        Failure::PastDue => [Failure::PastDue => r#""PastDue""#],
        Failure::NoUnit => [Failure::NoUnit => r#""NoUnit""#],
        Failure::Defect => [Failure::Defect => r#""Defect""#],
    );
    pinned!(StepRefusal:
        StepRefusal::NoText => [StepRefusal::NoText => r#""NoText""#],
        StepRefusal::NoSuchUnit => [StepRefusal::NoSuchUnit => r#""NoSuchUnit""#],
        StepRefusal::Unsupported => [StepRefusal::Unsupported => r#""Unsupported""#],
        StepRefusal::OutsideText => [StepRefusal::OutsideText => r#""OutsideText""#],
    );
}

/// The focus and an ancestor have the same fields, each read, none, failed or, of a
/// level, not asked.
#[test]
fn every_committed_focus_is_pinned() {
    let ancestry = || FocusAncestry {
        focus: Box::new(AncestryEntry {
            role: Ok(Some(Role::Button)),
            name: Ok(Some("OK".into())),
            value: Ok(Some("on".into())),
            states: Ok(Some(StateSet::default())),
            description: Ok(Some("more".into())),
            level: LevelRead::Read(Ok(Some(2))),
            position_in_set: Ok(Some(1)),
            set_size: Ok(Some(5)),
            changed_by: vec![ChangedBy {
                module: ModuleName::new("notepad").expect("a module's name"),
                rule: RuleId::new("is-edit".into()).expect("a rule's name"),
                change: PropertyChange::Role(Role::EditableText),
            }],
            window: WindowHandle::of::<3>(),
            served_by: ServedBy::Process(ProcessKey::Run(run())),
            app: AppName::of("notepad"),
            window_read: Ok(Some(EntryWindow {
                class: Some(WindowClass {
                    seen: "Edit".into(),
                    real: "TEdit".into(),
                }),
                control_id: -3,
            })),
            identity: ControlIdentity::Uia {
                automation_id: Ok(Some("15".into())),
                class_name: Ok(Some(String::new())),
                framework: Err(AppFailure::TimedOut),
                control_type: Ok(Some(50_004)),
            },
        }),
        ancestors: vec![AncestryEntry {
            role: Err(AppFailure::TimedOut),
            name: Ok(None),
            value: Err(AppFailure::Unreadable),
            states: Ok(None),
            description: Err(AppFailure::Unreadable),
            level: LevelRead::NotAsked,
            position_in_set: Ok(None),
            set_size: Err(AppFailure::TimedOut),
            changed_by: Vec::new(),
            window: WindowHandle::of::<2>(),
            served_by: ServedBy::Plain,
            app: AppName::NotRead,
            window_read: Ok(Some(EntryWindow {
                class: None,
                control_id: 0,
            })),
            identity: ControlIdentity::Window,
        }],
    };
    let pinned_ancestry = r#"{"focus":{"role":{"Ok":"Button"},"name":{"Ok":"OK"},"value":{"Ok":"on"},"states":{"Ok":0},"description":{"Ok":"more"},"level":{"Read":{"Ok":2}},"position_in_set":{"Ok":1},"set_size":{"Ok":5},"changed_by":[{"module":"notepad","rule":"is-edit","change":{"Role":"EditableText"}}],"window":3,"served_by":{"Process":{"Run":{"pid":40,"created":133000000000000001}}},"app":{"Read":"notepad"},"window_read":{"Ok":{"class":{"seen":"Edit","real":"TEdit"},"control_id":-3}},"identity":{"Uia":{"automation_id":{"Ok":"15"},"class_name":{"Ok":""},"framework":{"Err":"TimedOut"},"control_type":{"Ok":50004}}}},"ancestors":[{"role":{"Err":"TimedOut"},"name":{"Ok":null},"value":{"Err":"Unreadable"},"states":{"Ok":null},"description":{"Err":"Unreadable"},"level":"NotAsked","position_in_set":{"Ok":null},"set_size":{"Err":"TimedOut"},"changed_by":[],"window":2,"served_by":"Plain","app":"NotRead","window_read":{"Ok":{"class":null,"control_id":0}},"identity":"Window"}]}"#;
    pinned!(CommittedFocus:
        CommittedFocus::None => [CommittedFocus::None => r#""None""#],
        CommittedFocus::Live { .. } => [
            CommittedFocus::Live { commit: 1, ancestry: ancestry() }
                => &format!(r#"{{"Live":{{"commit":1,"ancestry":{pinned_ancestry}}}}}"#),
        ],
        CommittedFocus::Detached { .. } => [
            CommittedFocus::Detached { commit: 1, ancestry: ancestry() }
                => &format!(r#"{{"Detached":{{"commit":1,"ancestry":{pinned_ancestry}}}}}"#),
        ],
    );
    let parts = Attribute::Parts([("a".to_owned(), "b".to_owned())].into());
    let attributes = Attributes(
        [
            ("formula".to_owned(), parts),
            ("tag".to_owned(), Attribute::Text("p".into())),
        ]
        .into(),
    );
    pinned!(ControlIdentity:
        ControlIdentity::Uia { .. } => [
            ControlIdentity::Uia {
                automation_id: Ok(None),
                class_name: Ok(None),
                framework: Ok(None),
                control_type: Ok(None),
            } => r#"{"Uia":{"automation_id":{"Ok":null},"class_name":{"Ok":null},"framework":{"Ok":null},"control_type":{"Ok":null}}}"#,
        ],
        ControlIdentity::Msaa => [ControlIdentity::Msaa => r#""Msaa""#],
        ControlIdentity::Ia2 { .. } => [
            ControlIdentity::Ia2 { attributes: Ok(Some(attributes)) }
                => r#"{"Ia2":{"attributes":{"Ok":{"formula":{"Parts":{"a":"b"}},"tag":{"Text":"p"}}}}}"#,
        ],
        ControlIdentity::Window => [ControlIdentity::Window => r#""Window""#],
    );
}

/// Each change that a rule can make.
#[test]
fn every_change_of_a_rule_is_pinned() {
    let made = NonZeroU32::new(3).expect("a level");
    pinned!(PropertyChange:
        PropertyChange::Name(_) => [
            PropertyChange::Name(TextMade::Cleared) => r#"{"Name":"Cleared"}"#,
        ],
        PropertyChange::Description(_) => [
            PropertyChange::Description(TextMade::Cleared) => r#"{"Description":"Cleared"}"#,
        ],
        PropertyChange::Value(_) => [
            PropertyChange::Value(TextMade::Cleared) => r#"{"Value":"Cleared"}"#,
        ],
        PropertyChange::Role(_) => [
            PropertyChange::Role(Role::Button) => r#"{"Role":"Button"}"#,
        ],
        PropertyChange::State(..) => [
            PropertyChange::State(State::Checked, Change::Add) => r#"{"State":["Checked","Add"]}"#,
            PropertyChange::State(State::Checked, Change::Remove)
                => r#"{"State":["Checked","Remove"]}"#,
        ],
        PropertyChange::Behaviour(..) => [
            PropertyChange::Behaviour(Behaviour::Dialog, Change::Remove)
                => r#"{"Behaviour":["Dialog","Remove"]}"#,
        ],
        PropertyChange::Level(_) => [
            PropertyChange::Level(made) => r#"{"Level":3}"#,
        ],
        PropertyChange::PositionCleared => [
            PropertyChange::PositionCleared => r#""PositionCleared""#,
        ],
        PropertyChange::Presentation(_) => [
            PropertyChange::Presentation(Presentation::Layout) => r#"{"Presentation":"Layout"}"#,
            PropertyChange::Presentation(Presentation::Content) => r#"{"Presentation":"Content"}"#,
        ],
        PropertyChange::AnnouncedAsContainer(_) => [
            PropertyChange::AnnouncedAsContainer(false) => r#"{"AnnouncedAsContainer":false}"#,
        ],
    );
    pinned!(TextMade:
        TextMade::Is(_) => [
            TextMade::Is("a".to_owned().try_into().expect("a text")) => r#"{"Is":"a"}"#,
        ],
        TextMade::Cleared => [TextMade::Cleared => r#""Cleared""#],
        TextMade::Tidied(_) => [
            TextMade::Tidied(Transform::StripAmpersand) => r#"{"Tidied":"StripAmpersand"}"#,
        ],
    );
}

#[test]
fn every_program_and_its_outposts_state_is_pinned() {
    pinned!(JobPlace:
        JobPlace::Window { .. } => [
            JobPlace::Window { served_by: ServedBy::Plain, window: WindowHandle::of::<9>() }
                => r#"{"Window":{"served_by":"Plain","window":9}}"#,
        ],
        JobPlace::Program(_) => [
            JobPlace::Program(ProcessKey::Unopenable(Pid::of::<4>()))
                => r#"{"Program":{"Unopenable":4}}"#,
        ],
        JobPlace::WindowUnread { .. } => [
            JobPlace::WindowUnread {
                program: ProcessKey::Run(run()),
                why: NoAnswer::Gone,
            } => r#"{"WindowUnread":{"program":{"Run":{"pid":40,"created":133000000000000001}},"why":"Gone"}}"#,
        ],
        JobPlace::Nowhere => [JobPlace::Nowhere => r#""Nowhere""#],
    );
    pinned!(NoAnswer:
        NoAnswer::Gone => [NoAnswer::Gone => r#""Gone""#],
        NoAnswer::Failed(_) => [
            NoAnswer::Failed(AppFailure::TimedOut) => r#"{"Failed":"TimedOut"}"#,
        ],
        NoAnswer::Defect => [NoAnswer::Defect => r#""Defect""#],
    );
    pinned!(ServedBy:
        ServedBy::Process(_) => [
            ServedBy::Process(ProcessKey::Unopenable(Pid::of::<5>()))
                => r#"{"Process":{"Unopenable":5}}"#,
        ],
        ServedBy::Unreadable => [ServedBy::Unreadable => r#""Unreadable""#],
        ServedBy::Plain => [ServedBy::Plain => r#""Plain""#],
    );
    pinned!(ProcessKey:
        ProcessKey::Run(_) => [
            ProcessKey::Run(run()) => r#"{"Run":{"pid":40,"created":133000000000000001}}"#,
        ],
        ProcessKey::Unopenable(_) => [
            ProcessKey::Unopenable(Pid::of::<5>()) => r#"{"Unopenable":5}"#,
        ],
    );
    pinned!(AppName:
        AppName::Read(_) => [AppName::of("Notepad") => r#"{"Read":"notepad"}"#],
        AppName::NotRead => [AppName::NotRead => r#""NotRead""#],
    );
    pinned!(OutpostState:
        OutpostState::Starting { .. } => [
            OutpostState::Starting { outpost: None } => r#"{"Starting":{"outpost":null}}"#,
            OutpostState::Starting { outpost: Some(Pid::of::<41>()) }
                => r#"{"Starting":{"outpost":41}}"#,
        ],
        OutpostState::Ready { .. } => [
            OutpostState::Ready { outpost: Pid::of::<41>() } => r#"{"Ready":{"outpost":41}}"#,
        ],
        OutpostState::Restarting => [OutpostState::Restarting => r#""Restarting""#],
    );
}

#[test]
fn every_end_is_pinned() {
    pinned!(ChildEnd:
        ChildEnd::Deliberate(_) => [
            ChildEnd::Deliberate(ReaderEnd::ProgramGone) => r#"{"Deliberate":"ProgramGone"}"#,
        ],
        ChildEnd::EndedByCore => [ChildEnd::EndedByCore => r#""EndedByCore""#],
        ChildEnd::Crashed(_) => [
            ChildEnd::Crashed(0xC000_0005) => r#"{"Crashed":3221225477}"#,
        ],
        ChildEnd::Unknown(_) => [ChildEnd::Unknown(1) => r#"{"Unknown":1}"#],
        ChildEnd::Unread => [ChildEnd::Unread => r#""Unread""#],
    );
    pinned!(ReaderEnd:
        ReaderEnd::PipeClosed => [ReaderEnd::PipeClosed => r#""PipeClosed""#],
        ReaderEnd::PipeBroke => [ReaderEnd::PipeBroke => r#""PipeBroke""#],
        ReaderEnd::Malformed => [ReaderEnd::Malformed => r#""Malformed""#],
        ReaderEnd::StartFailed => [ReaderEnd::StartFailed => r#""StartFailed""#],
        ReaderEnd::Panicked => [ReaderEnd::Panicked => r#""Panicked""#],
        ReaderEnd::Defect => [ReaderEnd::Defect => r#""Defect""#],
        ReaderEnd::ProgramGone => [ReaderEnd::ProgramGone => r#""ProgramGone""#],
    );
    pinned!(UtteranceEnding:
        UtteranceEnding::Completed => [UtteranceEnding::Completed => r#""Completed""#],
        UtteranceEnding::Cancelled => [UtteranceEnding::Cancelled => r#""Cancelled""#],
        UtteranceEnding::Failed(_) => [
            UtteranceEnding::Failed("why".into()) => r#"{"Failed":"why"}"#,
        ],
    );
}

#[test]
fn every_failed_read_and_every_keeper_of_an_id_is_pinned() {
    pinned!(AppFailure:
        AppFailure::TimedOut => [AppFailure::TimedOut => r#""TimedOut""#],
        AppFailure::Unreadable => [AppFailure::Unreadable => r#""Unreadable""#],
        AppFailure::Code(_) => [
            AppFailure::of_code(-2_147_467_259) => r#"{"Code":-2147467259}"#,
        ],
    );
    pinned!(Keeper:
        Keeper::Worker(_) => [Keeper::Worker(WorkerId::mint(2)) => r#"{"Worker":2}"#],
        Keeper::Root => [Keeper::Root => r#""Root""#],
        Keeper::Elsewhere => [Keeper::Elsewhere => r#""Elsewhere""#],
    );
}

#[test]
fn every_latency_stage_is_pinned() {
    use LatencyStageKind as Kind;
    pinned!(Kind:
        Kind::HookToCore => [Kind::HookToCore => r#""HookToCore""#],
        Kind::ListenerQueue => [Kind::ListenerQueue => r#""ListenerQueue""#],
        Kind::ListenerCheck { .. } => [
            Kind::ListenerCheck { calls: 2 } => r#"{"ListenerCheck":{"calls":2}}"#,
        ],
        Kind::ReaderToCore => [Kind::ReaderToCore => r#""ReaderToCore""#],
        Kind::MarkToCore => [Kind::MarkToCore => r#""MarkToCore""#],
        Kind::EarlierInTrace => [Kind::EarlierInTrace => r#""EarlierInTrace""#],
        Kind::CoreQueue => [Kind::CoreQueue => r#""CoreQueue""#],
        Kind::ReaderStarting => [Kind::ReaderStarting => r#""ReaderStarting""#],
        Kind::ToReaders { .. } => [
            Kind::ToReaders { asks: 2 } => r#"{"ToReaders":{"asks":2}}"#,
        ],
        Kind::Reads { .. } => [
            Kind::Reads { calls: 2 } => r#"{"Reads":{"calls":2}}"#,
        ],
        Kind::FromReaders => [Kind::FromReaders => r#""FromReaders""#],
        Kind::AsksNeverAnswered { .. } => [
            Kind::AsksNeverAnswered { asks: 2 } => r#"{"AsksNeverAnswered":{"asks":2}}"#,
        ],
        Kind::BlockingWork => [Kind::BlockingWork => r#""BlockingWork""#],
        Kind::Sleeping => [Kind::Sleeping => r#""Sleeping""#],
        Kind::RunningOtherJobs => [Kind::RunningOtherJobs => r#""RunningOtherJobs""#],
        Kind::Reducer => [Kind::Reducer => r#""Reducer""#],
        Kind::ToSpeech => [Kind::ToSpeech => r#""ToSpeech""#],
        Kind::Synthesis => [Kind::Synthesis => r#""Synthesis""#],
        Kind::ToHost => [Kind::ToHost => r#""ToHost""#],
        Kind::HostFirstChunk => [Kind::HostFirstChunk => r#""HostFirstChunk""#],
        Kind::HostReturn => [Kind::HostReturn => r#""HostReturn""#],
        Kind::LeadingSilence => [Kind::LeadingSilence => r#""LeadingSilence""#],
        Kind::MixerAndDevice => [Kind::MixerAndDevice => r#""MixerAndDevice""#],
        Kind::DeviceClock => [Kind::DeviceClock => r#""DeviceClock""#],
    );
}
