//! Control-plane protocol v8 ([`PROTOCOL_VERSION`] gives each version's
//! change).
//!
//! Newline-delimited compact JSON over the named pipe
//! `\\.\pipe\verbatim-control`. Clients send [`RequestEnvelope`]s; the
//! server answers every request with a [`Frame::Reply`] or [`Frame::Error`]
//! carrying the request's id, and pushes [`Frame::Event`] frames, and
//! [`Frame::Speech`], [`Frame::SpeechStarted`], [`Frame::SpeechEnded`],
//! [`Frame::Sound`], and [`Frame::SpeechPaused`] frames, to connections
//! that subscribed.

mod latency;
mod message;
mod state;

use serde::{Deserialize, Serialize};
use verbatim_model::{
    Backend, NormalizedEvent, Pid, TraceId, UtteranceEnding, UtteranceId, WindowFacts,
};
use verbatim_protocol::peer::end::ChildEnd;

pub use latency::{LatencyRecord, LatencyStage, LatencyStageKind};
pub use message::{MessageReader, read_message, write_message};
pub use state::{
    AncestryEntry, App, AskedRequest, CommittedFocus, DumpedNode, FocusAncestry, FocusEntry,
    FocusReport, HeldIds, OutpostState, OutpostStatus, Outstanding, PendingEntry, Program,
    ServedBy, SnapshotFocus, StatusInfo, WaitsAt,
};

/// The protocol version this vocabulary defines. Version 1 added
/// [`LatencyRecord::stages`].
/// Version 2 added [`Request::AwaitIdle`], [`Request::DumpFocus`], and
/// the handled-input frame. Version 3 removed the request that injected a
/// gesture into the keyboard hook's thread, and added
/// [`Request::OpenMenu`]. Version 4 added the status reply's count of live
/// re-reads. Version 5 removed that count, the latency stages no timeline
/// produced with their call counts, and the event stream's variants and
/// fields no event carried. Version 6 answers [`Request::AwaitIdle`] at
/// Core's own deadline with [`ReplyPayload::NotIdle`], answers
/// [`Request::Quit`] by the connection's end, names an outpost's program by
/// its run and gives its status and end typed by state, carries no reader
/// id in a tree dump's nodes, reports Core's focus with its queue, its
/// front's request and its held ids, a window no program serves reported
/// [`ServedBy::Plain`], and removes the handled-input frame. Version 7
/// requires every field an older peer could leave out, a none sent as
/// `null`, and gives a dumped node's and a focus entry's role, name, value
/// and states as a [`FieldRead`], a failed read apart from an empty one.
/// Version 8 gives a trace id as its text, such as `listener-1.2:481`, which
/// names the process that began it, and gives the focus report's focus and
/// ancestors under `ancestry`, not `line`, each ancestor without its value.
pub const PROTOCOL_VERSION: u32 = 8;

/// A property's read as a report carries it: its value, none, or why the
/// application's call failed, so that a failed read shows apart from an
/// empty one. Speech empties a failed read by NVDA's
/// rule; a report never does.
pub type FieldRead<T> = Result<Option<T>, verbatim_protocol::peer::AppFailure>;

/// The pipe name clients connect to.
pub const PIPE_NAME: &str = r"\\.\pipe\verbatim-control";

/// One client request with its correlation id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestEnvelope {
    /// Client-chosen id echoed in the matching reply or error.
    pub id: u64,
    /// The request.
    pub request: Request,
}

/// A client request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Request {
    /// Must be the first request on a connection; agrees on a protocol
    /// version.
    Hello {
        /// The highest protocol version the client speaks.
        protocol_version: u32,
    },
    /// Asks for a status snapshot.
    Status,
    /// Starts streaming [`Frame::Event`] frames on this connection.
    SubscribeEvents,
    /// Starts streaming [`Frame::Speech`], [`Frame::SpeechStarted`],
    /// [`Frame::SpeechEnded`], [`Frame::Sound`], and [`Frame::SpeechPaused`]
    /// frames on this connection.
    SubscribeSpeech,
    /// Opens Verbatim's menu as a click on its tray icon does: no key is
    /// pressed, so no other screen reader sees one, and the menu carries
    /// no key number, as a mouse click carries none. Answered by
    /// [`Frame::Error`] before the GUI is up.
    OpenMenu,
    /// Synthesizes real OS keyboard input via `SendInput`, so unbound keys
    /// reach the focused application — `tab`, `shift+tab`, `enter`,
    /// `downarrow`. Uses the same key-name vocabulary as gesture
    /// identifiers. Also the seam remote control reuses later.
    SendKeys {
        /// Key strokes in order, each a plus-joined combination such as
        /// `shift+tab`.
        keys: Vec<String>,
    },
    /// Asks for recent latency timelines.
    Latency {
        /// At most this many timelines, newest first.
        last_n: u32,
    },
    /// Asks for a dump of the target application's accessibility tree from
    /// its top-level window.
    DumpTree {
        /// Whether each element's location and whether it is off the
        /// screen are read too. They are left out otherwise, since for
        /// some elements, a window's title bar among them, the
        /// application's UI thread is asked for them; the reply then shows
        /// them as not read.
        locations: bool,
    },
    /// Asks Verbatim to write its flight recorder's current contents to
    /// disk (legacy:books/dev/src/reference/crates/verbatim-core.md, "The flight recorder"): the same snapshot a panic writes
    /// automatically, taken on demand.
    DumpRecorder,
    /// Asks Verbatim to exit cleanly. It has no reply: its one answer is
    /// the end of every connection as the process exits, after every frame
    /// sent before it, and the exit code says how it went.
    Quit,
    /// Waits until Core is idle, and answers [`ReplyPayload::Idle`]: the
    /// harness's barrier, for asserting that nothing more was said. Idle
    /// means Core has handled the input numbered `after_input`, when given
    /// (the number the end-to-end agent puts on each key it injects, which
    /// the keyboard hook reads), and everything sent to it before this
    /// request, its queues are empty, no request to an outpost is
    /// outstanding, and the speech queue has taken in every utterance Core
    /// gave it. Every utterance queued before the reply is announced on
    /// this connection before it, when the connection is subscribed to
    /// speech. Answered by [`ReplyPayload::NotIdle`] when Core is not idle
    /// within `timeout_ms` on its own clock, or a reader did not answer
    /// whether it is idle in time, naming what was outstanding.
    AwaitIdle {
        /// The number of the last injected input to wait for, if any.
        after_input: Option<u64>,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Asks for Core's committed focus with its ancestors, the queue's
    /// entries, the front's request and the ids Core holds of each reader,
    /// read between two steps: what a failed test saves beside its
    /// timeline, and what a developer reads of a running Verbatim.
    /// Answered by [`ReplyPayload::Focus`].
    DumpFocus,
}

/// One server-to-client frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Frame {
    /// Successful answer to a request.
    Reply {
        /// The request id this answers.
        to: u64,
        /// The payload.
        payload: ReplyPayload,
    },
    /// Failed answer to a request.
    Error {
        /// The request id this answers.
        to: u64,
        /// Human-readable reason.
        message: String,
    },
    /// One normalized accessibility event (subscription frame).
    Event {
        /// Trace ID of the event.
        trace_id: TraceId,
        /// The application the event came from.
        source: Pid,
        /// Which backend sourced it.
        backend: Backend,
        /// Facts about the window the event concerns, when it had one.
        #[serde(deserialize_with = "verbatim_model::required::present")]
        window: Option<WindowFacts>,
        /// The event itself.
        event: NormalizedEvent,
    },
    /// One utterance queued to be spoken (subscription frame). Every
    /// utterance announced this way is followed, later, by exactly one
    /// [`Frame::SpeechEnded`] (decision D17).
    Speech {
        /// The utterance.
        utterance: UtteranceId,
        /// Trace ID of the event behind it.
        trace_id: TraceId,
        /// The rendered text handed to the synth.
        text: String,
        /// Milliseconds since the Unix epoch when the OS event behind this
        /// utterance was first observed; `None` for Core-originated speech
        /// with no triggering event, such as the startup announcement.
        #[serde(deserialize_with = "verbatim_model::required::present")]
        event_observed_at_ms: Option<u64>,
        /// Milliseconds since the Unix epoch when the utterance was queued.
        queued_at_ms: u64,
    },
    /// An utterance's first audio frame has played (subscription frame).
    SpeechStarted {
        /// The utterance.
        utterance: UtteranceId,
        /// Milliseconds since the Unix epoch when it started.
        at_ms: u64,
    },
    /// An utterance has ended (subscription frame): completed when the
    /// device played its last frame, or cancelled, or failed. Carries no
    /// text, so it never competes with [`Frame::Speech`] as a matchable
    /// utterance.
    SpeechEnded {
        /// The utterance.
        utterance: UtteranceId,
        /// How it ended.
        ending: UtteranceEnding,
    },
    /// An outpost ended and Core has handled its end (subscription frame,
    /// sent to event subscribers): the nodes held in it are gone, and an
    /// outpost that crashed or was killed while its application held
    /// attention is being replaced, which [`Request::AwaitIdle`] waits for.
    OutpostEnded {
        /// The program the outpost read.
        program: Program,
        /// Why it ended, from its exit code.
        end: ChildEnd,
    },
    /// A sound played at once for an event, outside any utterance
    /// (subscription frame, sent to speech subscribers): the exit sound,
    /// for instance. A sound in the speech stream is named in its
    /// utterance's [`Frame::Speech`] text instead.
    Sound {
        /// The id of the indication the sound reports, such as `exit`; it
        /// reads as `sound: exit`, as a sound in an utterance's text does.
        indication: String,
        /// Milliseconds since the Unix epoch when it started playing.
        at_ms: u64,
    },
    /// Speech was paused where it was, or resumed (subscription frame,
    /// sent to speech subscribers): Shift pauses and resumes it, and a
    /// cancel ends a pause. Sent once the pause or resume is applied, once
    /// per change.
    SpeechPaused {
        /// `true` for a pause, `false` for a resume.
        paused: bool,
        /// Milliseconds since the Unix epoch when it was applied.
        at_ms: u64,
    },
}

/// Payload of a [`Frame::Reply`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ReplyPayload {
    /// Answer to [`Request::Hello`]: the version the server will speak.
    Hello {
        /// Agreed protocol version.
        protocol_version: u32,
    },
    /// Plain acknowledgement.
    Ok,
    /// Answer to [`Request::Status`].
    Status(StatusInfo),
    /// Answer to [`Request::Latency`], newest first.
    Latency(Vec<LatencyRecord>),
    /// Answer to [`Request::DumpTree`]: the walked tree, and whether it is
    /// incomplete.
    DumpTree {
        /// The root of the walked tree.
        root: DumpedNode,
        /// Whether the tree is incomplete: the walk stopped early against
        /// the outpost's depth or node-count cap, or an element gone during
        /// the walk left the part of the tree under it unread.
        truncated: bool,
        /// Whether each node's location and whether it is off the screen
        /// were read, as the request asked. When not, every node's
        /// rectangle is absent and its states never hold `Offscreen`,
        /// which then say nothing of where it is.
        locations: bool,
    },
    /// Answer to [`Request::DumpRecorder`]: the path the dump was written
    /// to, in the `dumps` folder next to the executable.
    DumpRecorder {
        /// Absolute path of the written dump file.
        path: String,
    },
    /// Answer to [`Request::AwaitIdle`]: Core is idle.
    Idle,
    /// Answer to [`Request::AwaitIdle`]: Core was not idle by its deadline,
    /// or a reader did not answer whether it is idle in time.
    NotIdle(Outstanding),
    /// Answer to [`Request::DumpFocus`].
    Focus(FocusReport),
    /// The old app's answer to [`Request::DumpFocus`].
    FocusSnapshots(Box<SnapshotFocus>),
}

#[cfg(test)]
mod tests {
    use verbatim_model::{NodeDetails, StateSet};

    use super::*;

    #[test]
    fn requests_and_frames_round_trip() {
        let request = RequestEnvelope {
            id: 7,
            request: Request::SendKeys {
                keys: vec!["shift+tab".into(), "enter".into()],
            },
        };
        let frame = Frame::Reply {
            to: 7,
            payload: ReplyPayload::Ok,
        };

        let mut buffer = Vec::new();
        write_message(&mut buffer, &request).expect("writes");
        write_message(&mut buffer, &frame).expect("writes");

        let mut reader = buffer.as_slice();
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(read_request, request);
        assert_eq!(read_frame, frame);
    }

    /// Every version since 7 requires a none to be sent: a frame that leaves out its
    /// observed time is refused, never read as speech with no event.
    #[test]
    fn a_frame_missing_a_required_none_is_refused() {
        let frame = Frame::Speech {
            utterance: verbatim_model::UtteranceId(3),
            trace_id: "core-1:1".parse().expect("a trace id"),
            text: "OK".to_owned(),
            event_observed_at_ms: None,
            queued_at_ms: 5,
        };
        let text = serde_json::to_string(&frame).unwrap();
        assert!(text.contains(r#""event_observed_at_ms":null,"#), "{text}");
        let missing = text.replace(r#""event_observed_at_ms":null,"#, "");
        let error = serde_json::from_str::<Frame>(&missing)
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("missing field `event_observed_at_ms`"),
            "{error}"
        );
    }

    /// Each shape version 6 changed reads back as written, and reads as
    /// its JSON says, so a client of another language reads the same.
    #[test]
    fn the_shapes_version_6_changed_round_trip() {
        let program = Program {
            pid: Pid::of::<40>(),
            created_ms: 1_700_000_000_000,
        };
        let frames = [
            (
                Frame::Reply {
                    to: 1,
                    payload: ReplyPayload::NotIdle(Outstanding {
                        awaited_input: Some(3),
                        handled_input: Some(2),
                        unanswered: vec![Pid::of::<9>()],
                        queue: 1,
                        front: Some("focus".into()),
                        requests: 2,
                        unsettled: 0,
                        utterances: 1,
                        dues: 0,
                    }),
                },
                r#"{"Reply":{"to":1,"payload":{"NotIdle":{"awaited_input":3,"handled_input":2,"unanswered":[9],"queue":1,"front":"focus","requests":2,"unsettled":0,"utterances":1,"dues":0}}}}"#,
            ),
            (
                Frame::OutpostEnded {
                    program,
                    end: ChildEnd::Deliberate(verbatim_protocol::peer::end::ReaderEnd::ProgramGone),
                },
                r#"{"OutpostEnded":{"program":{"pid":40,"created_ms":1700000000000},"end":{"Deliberate":"ProgramGone"}}}"#,
            ),
            (
                Frame::Reply {
                    to: 2,
                    payload: ReplyPayload::Status(StatusInfo {
                        pid: Pid::of::<1>(),
                        version: "v".into(),
                        active_synth: None,
                        outposts: vec![
                            OutpostStatus {
                                program,
                                state: OutpostState::Starting { outpost: None },
                            },
                            OutpostStatus {
                                program,
                                state: OutpostState::Ready {
                                    outpost: Pid::of::<41>(),
                                },
                            },
                            OutpostStatus {
                                program,
                                state: OutpostState::Restarting,
                            },
                        ],
                        ready: true,
                    }),
                },
                r#"{"Reply":{"to":2,"payload":{"Status":{"pid":1,"version":"v","active_synth":null,"outposts":[{"program":{"pid":40,"created_ms":1700000000000},"state":{"Starting":{"outpost":null}}},{"program":{"pid":40,"created_ms":1700000000000},"state":{"Ready":{"outpost":41}}},{"program":{"pid":40,"created_ms":1700000000000},"state":"Restarting"}],"ready":true}}}}"#,
            ),
        ];
        for (frame, json) in frames {
            assert_eq!(serde_json::to_string(&frame).unwrap(), json);
            assert_eq!(serde_json::from_str::<Frame>(json).unwrap(), frame);
        }
    }

    /// A focus report names its focus and ancestors `ancestry`, gives the
    /// focus's value and none for an ancestor, and reads back as written.
    #[test]
    fn a_focus_report_gives_the_focus_alone_a_value() {
        let ancestry = FocusAncestry {
            focus: FocusEntry {
                entry: AncestryEntry {
                    role: Ok(Some(verbatim_model::Role::Button)),
                    name: Ok(Some("OK".into())),
                    states: Ok(Some(StateSet::default())),
                    window: 3,
                    served_by: ServedBy::Process {
                        pid: Pid::of::<40>(),
                        created_ms: 1_700_000_000_000,
                    },
                    app: App::Read("notepad".into()),
                },
                value: Ok(Some("on".into())),
            },
            ancestors: vec![AncestryEntry {
                role: Err(verbatim_protocol::peer::AppFailure::TimedOut),
                name: Ok(None),
                states: Ok(None),
                window: 2,
                served_by: ServedBy::Plain,
                app: App::NotRead,
            }],
        };
        let ancestry_json = r#"{"focus":{"role":{"Ok":"Button"},"name":{"Ok":"OK"},"states":{"Ok":0},"window":3,"served_by":{"Process":{"pid":40,"created_ms":1700000000000}},"app":{"Read":"notepad"},"value":{"Ok":"on"}},"ancestors":[{"role":{"Err":"TimedOut"},"name":{"Ok":null},"states":{"Ok":null},"window":2,"served_by":"Plain","app":"NotRead"}]}"#;
        let live = CommittedFocus::Live {
            commit: 1,
            ancestry: ancestry.clone(),
        };
        let detached = CommittedFocus::Detached {
            commit: 1,
            ancestry,
        };
        for (focus, state) in [(live, "Live"), (detached, "Detached")] {
            let frame = Frame::Reply {
                to: 1,
                payload: ReplyPayload::Focus(FocusReport {
                    focus,
                    pending: Vec::new(),
                    asked: None,
                    held: Vec::new(),
                }),
            };
            let json = format!(
                r#"{{"Reply":{{"to":1,"payload":{{"Focus":{{"focus":{{"{state}":{{"commit":1,"ancestry":{ancestry_json}}}}},"pending":[],"asked":null,"held":[]}}}}}}}}"#
            );
            assert_eq!(serde_json::to_string(&frame).unwrap(), json);
            assert_eq!(serde_json::from_str::<Frame>(&json).unwrap(), frame);
        }
    }

    /// A dumped node's failed read crosses the wire apart from an empty
    /// one, and reads back as written.
    #[test]
    fn a_failed_read_crosses_the_wire_apart_from_an_empty_one() {
        let node = DumpedNode {
            role: Err(verbatim_protocol::peer::AppFailure::TimedOut),
            name: Ok(None),
            value: Err(verbatim_protocol::peer::AppFailure::Unreadable),
            states: Ok(Some(StateSet::default())),
            details: NodeDetails::default(),
            children: Vec::new(),
        };
        let json = serde_json::to_string(&node).unwrap();
        assert!(
            json.starts_with(
                r#"{"role":{"Err":"TimedOut"},"name":{"Ok":null},"value":{"Err":"Unreadable"},"states":{"Ok":"#
            ),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<DumpedNode>(&json).unwrap(), node);
    }
}
