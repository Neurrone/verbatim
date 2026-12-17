//! The protocol's serialized form, pinned: the exact JSON of every request,
//! frame and reply, and of every enum in them that is this protocol's or the
//! protocol crate's, each variant, with the model's [`UtteranceEnding`]. A
//! client may be of another build, so a change here is a change of the
//! protocol, which [`PROTOCOL_VERSION`] records. The model's other enums,
//! [`NormalizedEvent`], [`Backend`], [`Role`] and the states of a
//! [`StateSet`], are pinned only in the variants the values here hold.
//!
//! [`pinned!`] matches each enum by its rows' patterns, so a variant without
//! a row does not compile. Each struct and variant is built with every field
//! named, so neither does a field added. Only a [`NodeDetails`] that is all
//! empty is not, beside one that gives every field a value and so shows in
//! the JSON those an empty one leaves out. The fields a focus event leaves
//! out, its text and the earlier element, are named and not shown.
//!
//! [`pin`] also takes each `null` out in turn, which must be refused.

use std::num::NonZeroU64;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use verbatim_model::{
    CellPosition, NodeDetails, NodeId, NodeSnapshot, PropertyChange, Rect, Role, StateSet,
    TableCounts, TableId, WindowHandle,
};
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{
    AppFailure, AppName, Id, Keeper, PeerGeneration, ProcessKey, RequestNumber, ServedBy, WorkerId,
};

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

/// The pointer to each field of `json` that is `null`, but for those of a
/// [`NodeDetails`], a dumped node's `details`, and a [`WindowFacts`], an
/// event's `window`, which leave an empty field out by design.
fn nones(json: &Value) -> Vec<String> {
    let fields: Vec<(String, &Value)> = match json {
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, value)| {
                !(value.is_object() && matches!(key.as_str(), "details" | "window"))
            })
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
            Request::Hello { protocol_version: 8 } => r#"{"Hello":{"protocol_version":8}}"#,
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
        Request::Quit => [Request::Quit => r#""Quit""#],
        Request::AwaitIdle { .. } => [
            Request::AwaitIdle { after_input: Some(3), timeout_ms: 1_500 }
                => r#"{"AwaitIdle":{"after_input":3,"timeout_ms":1500}}"#,
            Request::AwaitIdle { after_input: None, timeout_ms: 0 }
                => r#"{"AwaitIdle":{"after_input":null,"timeout_ms":0}}"#,
        ],
        Request::DumpFocus => [Request::DumpFocus => r#""DumpFocus""#],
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
        Frame::Event { .. } => [
            Frame::Event {
                trace_id: trace(),
                source: Pid::of::<40>(),
                backend: Backend::Uia,
                window: None,
                event: NormalizedEvent::ValueChanged {
                    node_id: NodeId::new(5),
                    value: Some("on".into()),
                },
            } => r#"{"Event":{"trace_id":"listener-1.2:481","source":40,"backend":"Uia","window":null,"event":{"ValueChanged":{"node_id":{"outpost":0,"number":5},"value":"on"}}}}"#,
            Frame::Event {
                trace_id: trace(),
                source: Pid::of::<40>(),
                backend: Backend::Uia,
                window: None,
                event: NormalizedEvent::PropertyChanged {
                    node_id: NodeId::new(5),
                    change: PropertyChange::Suggestions(true),
                    child_count: None,
                },
            } => r#"{"Event":{"trace_id":"listener-1.2:481","source":40,"backend":"Uia","window":null,"event":{"PropertyChanged":{"node_id":{"outpost":0,"number":5},"change":{"Suggestions":true},"child_count":null}}}}"#,
            Frame::Event {
                trace_id: trace(),
                source: Pid::of::<40>(),
                backend: Backend::Uia,
                window: None,
                event: NormalizedEvent::FocusChanged {
                    node: NodeSnapshot {
                        id: NodeId::new(5),
                        backend: Backend::Uia,
                        role: Role::Button,
                        name: None,
                        value: None,
                        states: StateSet::default(),
                        details: NodeDetails::default(),
                    },
                    whole_window: false,
                    ancestors: Vec::new(),
                    text: None,
                    earlier: None,
                },
            } => r#"{"Event":{"trace_id":"listener-1.2:481","source":40,"backend":"Uia","window":null,"event":{"FocusChanged":{"node":{"id":{"outpost":0,"number":5},"backend":"Uia","role":"Button","name":null,"value":null,"states":0,"details":{"description":null,"keyboard_shortcut":null,"position_in_set":null,"set_size":null,"level":null,"rect":null,"top_level_client":false}},"whole_window":false,"ancestors":[]}}}}"#,
            Frame::Event {
                trace_id: trace(),
                source: Pid::of::<40>(),
                backend: Backend::Msaa,
                window: Some(WindowFacts {
                    top_level: WindowHandle::of::<2>(),
                    root_owner: WindowHandle::of::<1>(),
                    topmost: true,
                    under_active_window: Some(false),
                    in_foreground: true,
                    foreground_window: Some(WindowHandle::of::<3>()),
                    class: "Edit".into(),
                    application: "notepad".into(),
                    alt_held: true,
                    foreground_is_shell: true,
                }),
                event: NormalizedEvent::ValueChanged {
                    node_id: NodeId::new(5),
                    value: None,
                },
            } => r#"{"Event":{"trace_id":"listener-1.2:481","source":40,"backend":"Msaa","window":{"top_level":2,"root_owner":1,"topmost":true,"under_active_window":false,"in_foreground":true,"foreground_window":3,"class":"Edit","application":"notepad","alt_held":true,"foreground_is_shell":true},"event":{"ValueChanged":{"node_id":{"outpost":0,"number":5},"value":null}}}}"#,
        ],
        Frame::Speech { .. } => [
            Frame::Speech {
                utterance,
                trace_id: trace(),
                text: "OK".into(),
                event_observed_at: Some(Time(1_700_000_000_000_001)),
                queued_at: Time(1_700_000_000_005_002),
            } => r#"{"Speech":{"utterance":3,"trace_id":"listener-1.2:481","text":"OK","event_observed_at":1700000000000001,"queued_at":1700000000005002}}"#,
            Frame::Speech {
                utterance,
                trace_id: trace(),
                text: String::new(),
                event_observed_at: None,
                queued_at: Time(5),
            } => r#"{"Speech":{"utterance":3,"trace_id":"listener-1.2:481","text":"","event_observed_at":null,"queued_at":5}}"#,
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

#[test]
fn every_reply_is_pinned() {
    let node = DumpedNode {
        role: Err(AppFailure::TimedOut),
        name: Ok(None),
        value: Ok(Some("on".into())),
        states: Ok(Some(StateSet::default())),
        details: NodeDetails {
            description: Some("about".into()),
            keyboard_shortcut: Some("Alt+O".into()),
            position_in_set: Some(5),
            set_size: Some(6),
            level: Some(7),
            rect: Some(Rect {
                left: -1,
                top: 2,
                width: 3,
                height: 4,
            }),
            top_level_client: true,
            class_name: Some("Button".into()),
            cell: Some(CellPosition {
                row: 8,
                column: 9,
                table: Some(TableId(10)),
            }),
            table_counts: Some(TableCounts {
                rows: 11,
                columns: 12,
            }),
            parent_automation_id: Some("parent".into()),
            window: Some(WindowHandle::of::<13>()),
            above_boundary: true,
            desktop_window: true,
            uia_layout: true,
            described: true,
        },
        children: Vec::new(),
    };
    let root = DumpedNode {
        role: Ok(Some(Role::Button)),
        details: NodeDetails::default(),
        children: vec![node.clone()],
        ..node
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
                    event_observed_at: Time(1),
                    speech_queued_at: Some(Time(2)),
                    audio_started_at: Some(Time(3)),
                    stages: vec![LatencyStage {
                        kind: LatencyStageKind::Reducer,
                        duration_us: 4,
                    }],
                },
                LatencyRecord {
                    trace_id: trace(),
                    event_observed_at: Time(1),
                    speech_queued_at: None,
                    audio_started_at: None,
                    stages: Vec::new(),
                },
            ]) => r#"{"Latency":[{"trace_id":"listener-1.2:481","event_observed_at":1,"speech_queued_at":2,"audio_started_at":3,"stages":[{"kind":"Reducer","duration_us":4}]},{"trace_id":"listener-1.2:481","event_observed_at":1,"speech_queued_at":null,"audio_started_at":null,"stages":[]}]}"#,
        ],
        ReplyPayload::DumpTree { .. } => [
            ReplyPayload::DumpTree { root, truncated: true, locations: false } => r#"{"DumpTree":{"root":{"role":{"Ok":"Button"},"name":{"Ok":null},"value":{"Ok":"on"},"states":{"Ok":0},"details":{"description":null,"keyboard_shortcut":null,"position_in_set":null,"set_size":null,"level":null,"rect":null,"top_level_client":false},"children":[{"role":{"Err":"TimedOut"},"name":{"Ok":null},"value":{"Ok":"on"},"states":{"Ok":0},"details":{"description":"about","keyboard_shortcut":"Alt+O","position_in_set":5,"set_size":6,"level":7,"rect":{"left":-1,"top":2,"width":3,"height":4},"top_level_client":true,"class_name":"Button","cell":{"row":8,"column":9,"table":10},"table_counts":{"rows":11,"columns":12},"parent_automation_id":"parent","window":13,"above_boundary":true,"desktop_window":true,"uia_layout":true,"described":true},"children":[]}]},"truncated":true,"locations":false}}"#,
        ],
        ReplyPayload::DumpRecorder { .. } => [
            ReplyPayload::DumpRecorder { path: r"C:\dumps\1.jsonl".into() }
                => r#"{"DumpRecorder":{"path":"C:\\dumps\\1.jsonl"}}"#,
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
            ReplyPayload::Focus(FocusReport {
                focus: CommittedFocus::None,
                pending: vec![
                    PendingEntry {
                        job: "focus".into(),
                        waits: Some(WaitsAt { file: "a.rs".into(), line: 10, column: 11 }),
                    },
                    PendingEntry { job: "tell".into(), waits: None },
                ],
                asked: Some(AskedRequest {
                    number: number(12),
                    program: Some(Pid::of::<40>()),
                    due: Some(Time(13)),
                }),
                held: vec![HeldIds {
                    reader: PeerGeneration(number(14)),
                    ids: vec![Id::mint(Keeper::Root, 15)],
                }],
            }) => r#"{"Focus":{"focus":"None","pending":[{"job":"focus","waits":{"file":"a.rs","line":10,"column":11}},{"job":"tell","waits":null}],"asked":{"number":12,"program":40,"due":13},"held":[{"reader":14,"ids":[{"keeper":"Root","number":15}]}]}}"#,
            ReplyPayload::Focus(FocusReport {
                focus: CommittedFocus::None,
                pending: Vec::new(),
                asked: Some(AskedRequest { number: number(12), program: None, due: None }),
                held: Vec::new(),
            }) => r#"{"Focus":{"focus":"None","pending":[],"asked":{"number":12,"program":null,"due":null},"held":[]}}"#,
            ReplyPayload::Focus(FocusReport {
                focus: CommittedFocus::None,
                pending: Vec::new(),
                asked: None,
                held: Vec::new(),
            }) => r#"{"Focus":{"focus":"None","pending":[],"asked":null,"held":[]}}"#,
        ],
    );
}

/// The focus's value is in the one JSON object its other fields are, and an
/// ancestor has none.
#[test]
fn every_committed_focus_is_pinned() {
    let ancestry = || FocusAncestry {
        focus: FocusEntry {
            entry: AncestryEntry {
                role: Ok(Some(Role::Button)),
                name: Ok(Some("OK".into())),
                states: Ok(Some(StateSet::default())),
                window: WindowHandle::of::<3>(),
                served_by: ServedBy::Process(ProcessKey::Run(run())),
                app: AppName::of("notepad"),
            },
            value: Ok(Some("on".into())),
        },
        ancestors: vec![AncestryEntry {
            role: Err(AppFailure::TimedOut),
            name: Ok(None),
            states: Ok(None),
            window: WindowHandle::of::<2>(),
            served_by: ServedBy::Plain,
            app: AppName::NotRead,
        }],
    };
    let pinned_ancestry = r#"{"focus":{"role":{"Ok":"Button"},"name":{"Ok":"OK"},"states":{"Ok":0},"window":3,"served_by":{"Process":{"Run":{"pid":40,"created":133000000000000001}}},"app":{"Read":"notepad"},"value":{"Ok":"on"}},"ancestors":[{"role":{"Err":"TimedOut"},"name":{"Ok":null},"states":{"Ok":null},"window":2,"served_by":"Plain","app":"NotRead"}]}"#;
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
}

#[test]
fn every_program_and_its_outposts_state_is_pinned() {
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
        Kind::Reducer => [Kind::Reducer => r#""Reducer""#],
        Kind::ToSpeech => [Kind::ToSpeech => r#""ToSpeech""#],
        Kind::Synthesis => [Kind::Synthesis => r#""Synthesis""#],
        Kind::SynthRequest => [Kind::SynthRequest => r#""SynthRequest""#],
        Kind::ToHost => [Kind::ToHost => r#""ToHost""#],
        Kind::HostFirstChunk => [Kind::HostFirstChunk => r#""HostFirstChunk""#],
        Kind::HostReturn => [Kind::HostReturn => r#""HostReturn""#],
        Kind::LeadingSilence => [Kind::LeadingSilence => r#""LeadingSilence""#],
        Kind::MixerAndDevice => [Kind::MixerAndDevice => r#""MixerAndDevice""#],
        Kind::DeviceClock => [Kind::DeviceClock => r#""DeviceClock""#],
    );
}
