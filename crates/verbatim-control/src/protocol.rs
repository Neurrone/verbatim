//! Control-plane protocol v7 ([`PROTOCOL_VERSION`] gives each version's
//! change).
//!
//! Newline-delimited compact JSON over the named pipe
//! `\\.\pipe\verbatim-control`. Clients send [`RequestEnvelope`]s; the
//! server answers every request with a [`Frame::Reply`] or [`Frame::Error`]
//! carrying the request's id, and pushes [`Frame::Event`] frames, and
//! [`Frame::Speech`], [`Frame::SpeechStarted`], [`Frame::SpeechEnded`],
//! [`Frame::Sound`], and [`Frame::SpeechPaused`] frames, to connections
//! that subscribed.

use std::io::{self, BufRead, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use verbatim_model::{
    Backend, NodeDetails, NodeSnapshot, NormalizedEvent, Pid, Role, StateSet, TraceId, TreeNode,
    UtteranceEnding, UtteranceId, WindowFacts,
};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::{Id, ProcessRun};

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
pub const PROTOCOL_VERSION: u32 = 7;

/// A property's read as a report carries it: its value, none, or why the
/// application's call failed, so that a failed read shows apart from an
/// empty one (Dickson, 2026-12-10). Speech empties a failed read by NVDA's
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
    /// disk (`books/dev/src/reference/crates/verbatim-core.md`, "The flight recorder"): the same snapshot a panic writes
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

/// The old app's answer to [`Request::DumpFocus`], in version 5's shape,
/// which it keeps until it is deleted: its focus, ancestors and navigator
/// object as snapshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotFocus {
    /// The focused object, if Core knows one.
    pub focus: Option<NodeSnapshot>,
    /// The focus's ancestors, outermost first.
    pub ancestors: Vec<NodeSnapshot>,
    /// The navigator object, if there is one.
    pub navigator: Option<NodeSnapshot>,
}

/// Core's focus and what it is doing, for [`Request::DumpFocus`]. The
/// navigator is the committed focus until object navigation is built.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusReport {
    /// The committed focus.
    pub focus: CommittedFocus,
    /// The queue's entries, the front first, then its paused jobs, the
    /// first to resume first, then those waiting.
    pub pending: Vec<PendingEntry>,
    /// The request the front entry awaits, if any.
    pub asked: Option<AskedRequest>,
    /// How many ids Core holds of each reader's objects.
    pub held: Vec<HeldIds>,
}

/// The committed focus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CommittedFocus {
    /// None is committed yet.
    None,
    /// One is committed, and its reader runs.
    Live {
        /// The commit's number.
        commit: u64,
        /// The focus and its ancestors.
        line: FocusLine,
    },
    /// Its reader ended: what was known of it is kept.
    Detached {
        /// The commit's number.
        commit: u64,
        /// The focus and its ancestors.
        line: FocusLine,
    },
}

/// The focus and its ancestors.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusLine {
    /// The focus.
    pub focus: FocusEntry,
    /// Its ancestors, nearest first, as Core holds them.
    pub ancestors: Vec<FocusEntry>,
}

/// What Core read of one control of the focus line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusEntry {
    /// Its role's read.
    pub role: FieldRead<Role>,
    /// Its name's read.
    pub name: FieldRead<String>,
    /// Its value's read.
    pub value: FieldRead<String>,
    /// Its states' read.
    pub states: FieldRead<StateSet>,
    /// Its window's handle.
    pub window: u64,
    /// The process serving its window.
    pub served_by: ServedBy,
    /// Its program's name.
    pub app: App,
}

/// The process serving a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServedBy {
    /// This run of a process.
    Process {
        /// Its process id.
        pid: Pid,
        /// When it was created, as [`Program::created_ms`] gives it.
        created_ms: u64,
    },
    /// A process Windows lets no one open, so its creation time is not
    /// known.
    Unopenable(Pid),
    /// It cannot be read.
    Unreadable,
    /// No program serves it: it is read as NVDA's plain `Window`, as the
    /// desktop window and a ghost are (Dickson, 2026-12-10).
    Plain,
}

/// A program's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum App {
    /// Its executable's name.
    Read(String),
    /// None was read.
    NotRead,
}

/// One entry of Core's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingEntry {
    /// Its job.
    pub job: String,
    /// Where its job waits, once it has started and waited.
    pub waits: Option<WaitsAt>,
}

/// The line of code where a job waits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitsAt {
    /// The source file.
    pub file: String,
    /// The line, counted from 1.
    pub line: u32,
    /// The column, counted from 1.
    pub column: u32,
}

/// The request the front entry awaits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedRequest {
    /// Its number.
    pub number: u64,
    /// The process it is about, if known.
    pub program: Option<Pid>,
    /// When Core stops waiting for it, in milliseconds on the run's clock;
    /// `None` for one that lasts.
    pub due_ms: Option<u64>,
}

/// The ids Core holds of one reader's objects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldIds {
    /// The reader's generation.
    pub reader: u64,
    /// The ids, in order.
    pub ids: Vec<Id>,
}

/// A status snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusInfo {
    /// Core's process id.
    pub pid: Pid,
    /// Verbatim's version string.
    pub version: String,
    /// Active synthesizer id, when speech is up.
    pub active_synth: Option<String>,
    /// One entry per live outpost.
    pub outposts: Vec<OutpostStatus>,
    /// Whether Verbatim is ready for input: its GUI can act on gestures,
    /// the focus listener is running, the outpost reading Verbatim's own
    /// windows and the spare outposts are ready, and Core knows the
    /// current focus, if any window
    /// has the foreground. A client that acts right after connecting
    /// waits for this rather than for a fixed time.
    pub ready: bool,
}

/// Status of one outpost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutpostStatus {
    /// The program the outpost reads.
    pub program: Program,
    /// Its state, with what is valid in it.
    pub state: OutpostState,
}

/// One run of a program: its process id, and its creation time, which
/// tells it from a later process Windows gives the same id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Program {
    /// Its process id.
    pub pid: Pid,
    /// When it was created, in milliseconds since 1 January 1601, Windows'
    /// own epoch, so that every creation time Windows gives has one.
    pub created_ms: u64,
}

impl Program {
    /// The run `run` names, its creation time turned from Windows' count of
    /// 100-nanosecond intervals to milliseconds.
    #[must_use]
    pub const fn of(run: ProcessRun) -> Self {
        Self {
            pid: run.pid,
            created_ms: run.created / 10_000,
        }
    }
}

/// The state of one outpost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutpostState {
    /// Started, not yet ready: its process, once launched.
    Starting {
        /// The outpost's process id, once launched.
        outpost: Option<Pid>,
    },
    /// Ready and reading.
    Ready {
        /// The outpost's process id.
        outpost: Pid,
    },
    /// It ended, and it is being replaced.
    Restarting,
}

/// What kept Core from being idle, for [`ReplyPayload::NotIdle`], each
/// read from Core's records when it answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outstanding {
    /// The numbered input the request waited for, if any.
    pub awaited_input: Option<u64>,
    /// The highest numbered input Core had handled, if any.
    pub handled_input: Option<u64>,
    /// The readers' processes asked whether they are idle that had not
    /// answered.
    pub unanswered: Vec<Pid>,
    /// The entries in the event queue: its front, its paused job and those
    /// waiting.
    pub queue: usize,
    /// The front entry's job, if any.
    pub front: Option<String>,
    /// The requests out to readers that are work, not a watch or a ping.
    pub requests: usize,
    /// The readers starting or ending.
    pub unsettled: usize,
    /// The utterances Core records that have not ended.
    pub utterances: usize,
    /// The timers of a job or a held key.
    pub dues: usize,
}

/// One node of a tree dump: a node's facts, with no reader's id, since a
/// dump's ids name nothing once it is answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DumpedNode {
    /// Its role's read.
    pub role: FieldRead<Role>,
    /// Its name's read.
    pub name: FieldRead<String>,
    /// Its value's read.
    pub value: FieldRead<String>,
    /// Its states' read.
    pub states: FieldRead<StateSet>,
    /// Its other facts.
    pub details: NodeDetails,
    /// Its children, in order.
    pub children: Vec<DumpedNode>,
}

impl DumpedNode {
    /// `node`'s tree, its ids and backends left out.
    #[must_use]
    pub fn of(node: TreeNode) -> Self {
        let TreeNode { snapshot, children } = node;
        let NodeSnapshot {
            role,
            name,
            value,
            states,
            details,
            ..
        } = snapshot;
        // The old app's tree holds no failed read.
        Self {
            role: Ok(Some(role)),
            name: Ok(name),
            value: Ok(value),
            states: Ok(Some(states)),
            details,
            children: children.into_iter().map(Self::of).collect(),
        }
    }
}

/// One end-to-end latency timeline (`books/dev/src/reference/crates/verbatim-app.md`, the latency ledger): every
/// timestamp is milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatencyRecord {
    /// The trace the timeline belongs to.
    pub trace_id: TraceId,
    /// When the OS event or keypress was first observed.
    pub event_observed_at_ms: u64,
    /// When the resulting utterance entered the speech queue.
    pub speech_queued_at_ms: Option<u64>,
    /// When the first audio buffer reached the device.
    pub audio_started_at_ms: Option<u64>,
    /// How long each stage the timeline passed took, in pipeline order. A
    /// stage the timeline did not pass, or has not reached yet, is left
    /// out.
    pub stages: Vec<LatencyStage>,
}

/// One stage of a [`LatencyRecord`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatencyStage {
    /// Which stage.
    pub kind: LatencyStageKind,
    /// How long it took, in microseconds.
    pub duration_us: u64,
}

/// The stages of a latency timeline, in pipeline order (`books/dev/src/reference/crates/verbatim-app.md`, the latency ledger). Time spent waiting behind earlier speech is not a stage: it
/// is the queue doing its job, not latency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LatencyStageKind {
    /// From the keyboard hook seeing a caret key to the reducer having
    /// handled it and asked the outpost for the caret.
    HookToCore,
    /// The reducer.
    Reducer,
    /// From the reducer to the speech queue.
    ToSpeech,
    /// From synthesis starting to the synthesizer's first audio, for a
    /// synthesizer that does not tell its parts apart; one that does has
    /// [`SynthRequest`](Self::SynthRequest), [`ToHost`](Self::ToHost),
    /// [`HostFirstChunk`](Self::HostFirstChunk) and
    /// [`HostReturn`](Self::HostReturn) instead.
    Synthesis,
    /// From the synthesizer's driver asked to speak to its request's write
    /// to the synthesizer host beginning.
    SynthRequest,
    /// From the request's write beginning to the synthesizer host having
    /// read it: the encoding, the pipe, and the host's reader.
    ToHost,
    /// From the synthesizer host taking the request to its synthesizer's
    /// first chunk of audio.
    HostFirstChunk,
    /// From the synthesizer host beginning to write the first chunk to the
    /// synth thread handling it: the encoding, the pipe, the synth thread's
    /// wake and read, and any frames read with the chunk and handled first.
    HostReturn,
    /// The synthesizer's leading silence, skipped before the mixer.
    LeadingSilence,
    /// From the mixer to the audio device starting.
    MixerAndDevice,
    /// From the audio device taking the first frame to its own clock
    /// passing it: the device's buffer and the engine, read from the
    /// device's clock, for a device that has one.
    DeviceClock,
}

impl LatencyStageKind {
    /// The stage's developer-facing name, as the latency log line and
    /// `verbatim-inspect latency` print it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::HookToCore => "hook to Core",
            Self::Reducer => "reducer",
            Self::ToSpeech => "to speech",
            Self::Synthesis => "synthesis",
            Self::SynthRequest => "synthesizer request",
            Self::ToHost => "to the synthesizer host",
            Self::HostFirstChunk => "the host's first chunk",
            Self::HostReturn => "back from the synthesizer host",
            Self::LeadingSilence => "leading silence",
            Self::MixerAndDevice => "mixer and device",
            Self::DeviceClock => "device clock",
        }
    }

    /// Whether the stage is on the event side, before the speech queue;
    /// the others are on the speech side.
    #[must_use]
    pub fn is_event_side(self) -> bool {
        !matches!(
            self,
            Self::Synthesis
                | Self::SynthRequest
                | Self::ToHost
                | Self::HostFirstChunk
                | Self::HostReturn
                | Self::LeadingSilence
                | Self::MixerAndDevice
                | Self::DeviceClock
        )
    }
}

/// Writes one frame or request as a single JSON line and flushes.
///
/// # Errors
///
/// Returns any I/O error from the underlying writer.
pub fn write_message<W: Write, T: Serialize>(writer: &mut W, message: &T) -> io::Result<()> {
    let line = serde_json::to_string(message).map_err(io::Error::other)?;
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Reads one JSON-line message; `Ok(None)` means the peer closed the
/// connection.
///
/// Only for readers whose reads never time out: a read that fails partway
/// through a line discards the part already consumed, so a retry would
/// start in the middle of a message. A reader with a timeout uses
/// [`MessageReader`] instead, which keeps that part.
///
/// # Errors
///
/// Returns an error for I/O failures and for lines that are not valid
/// messages.
pub fn read_message<R: BufRead, T: DeserializeOwned>(reader: &mut R) -> io::Result<Option<T>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    serde_json::from_str(line.trim_end())
        .map(Some)
        .map_err(io::Error::other)
}

/// Reads JSON-line messages from a connection whose reads may time out,
/// keeping the bytes of a message that is only partly received when a read
/// times out, so the next read continues it rather than starting in its
/// middle. Each complete message is decoded exactly once.
pub struct MessageReader<R> {
    reader: R,
    /// Bytes of the current message received so far, without its newline.
    partial: Vec<u8>,
}

impl<R: BufRead> MessageReader<R> {
    /// Wraps `reader`.
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            partial: Vec::new(),
        }
    }

    /// The wrapped reader, for setting options on the transport it reads,
    /// such as a socket's read timeout.
    pub fn get_ref(&self) -> &R {
        &self.reader
    }

    /// Reads the next message; `Ok(None)` means the peer closed the
    /// connection between messages.
    ///
    /// # Errors
    ///
    /// Returns an error for I/O failures, including a read timeout, after
    /// which calling this again resumes the same message. Also returns an
    /// error if the peer closed the connection partway through a message,
    /// or a line is not a valid message.
    pub fn read<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        // On an error, `read_until` has already appended every byte it
        // consumed to `partial`, which is what preserves them.
        self.reader.read_until(b'\n', &mut self.partial)?;
        if self.partial.is_empty() {
            return Ok(None);
        }
        if self.partial.last() != Some(&b'\n') {
            self.partial.clear();
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the connection closed partway through a message",
            ));
        }
        let line = std::mem::take(&mut self.partial);
        let text = std::str::from_utf8(&line).map_err(io::Error::other)?;
        serde_json::from_str(text.trim_end())
            .map(Some)
            .map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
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

    /// Version 7 requires a none to be sent: a frame that leaves out its
    /// observed time is refused, never read as speech with no event.
    #[test]
    fn a_frame_missing_a_required_none_is_refused() {
        let frame = Frame::Speech {
            utterance: verbatim_model::UtteranceId(3),
            trace_id: verbatim_model::TraceId::mint(),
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
            pid: Pid(40),
            created_ms: 1_700_000_000_000,
        };
        let frames = [
            (
                Frame::Reply {
                    to: 1,
                    payload: ReplyPayload::NotIdle(Outstanding {
                        awaited_input: Some(3),
                        handled_input: Some(2),
                        unanswered: vec![Pid(9)],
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
                        pid: Pid(1),
                        version: "v".into(),
                        active_synth: None,
                        outposts: vec![
                            OutpostStatus {
                                program,
                                state: OutpostState::Starting { outpost: None },
                            },
                            OutpostStatus {
                                program,
                                state: OutpostState::Ready { outpost: Pid(41) },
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

    /// A dumped node's failed read crosses the wire apart from an empty
    /// one, and reads back as written (Dickson, 2026-12-10).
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

    /// A run's creation time in Windows' count reads as whole milliseconds,
    /// the part of a millisecond left out.
    #[test]
    fn a_programs_creation_time_is_read_from_windows_count() {
        let run = ProcessRun {
            pid: Pid(7),
            created: 12_345 * 10_000 + 9_999,
        };
        assert_eq!(
            Program::of(run),
            Program {
                pid: Pid(7),
                created_ms: 12_345
            }
        );
    }

    /// A dump's node keeps every fact but its id and backend, and its
    /// children in order.
    #[test]
    fn a_dumped_node_keeps_the_facts_and_drops_the_ids() {
        let snapshot = |name: &str| NodeSnapshot {
            id: verbatim_model::NodeId::new(5),
            backend: Backend::Uia,
            role: Role::Button,
            name: Some(name.into()),
            value: Some("v".into()),
            states: StateSet::default(),
            details: NodeDetails::default(),
        };
        let tree = TreeNode {
            snapshot: snapshot("root"),
            children: vec![
                TreeNode {
                    snapshot: snapshot("first"),
                    children: Vec::new(),
                },
                TreeNode {
                    snapshot: snapshot("second"),
                    children: Vec::new(),
                },
            ],
        };
        let leaf = |name: &str| DumpedNode {
            role: Ok(Some(Role::Button)),
            name: Ok(Some(name.into())),
            value: Ok(Some("v".into())),
            states: Ok(Some(StateSet::default())),
            details: NodeDetails::default(),
            children: Vec::new(),
        };
        assert_eq!(
            DumpedNode::of(tree),
            DumpedNode {
                children: vec![leaf("first"), leaf("second")],
                ..leaf("root")
            }
        );
    }

    /// A reader that hands out scripted chunks, one per read, with a
    /// timeout wherever the script says so, then end of stream.
    struct ScriptedReader(std::collections::VecDeque<Option<Vec<u8>>>);

    impl io::Read for ScriptedReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.0.pop_front() {
                None => Ok(0),
                Some(None) => Err(io::ErrorKind::TimedOut.into()),
                Some(Some(chunk)) => {
                    assert!(chunk.len() <= buf.len(), "test chunks fit one read");
                    buf[..chunk.len()].copy_from_slice(&chunk);
                    Ok(chunk.len())
                }
            }
        }
    }

    fn frame_line(frame: &Frame) -> Vec<u8> {
        let mut line = Vec::new();
        write_message(&mut line, frame).expect("writes");
        line
    }

    #[test]
    fn a_timeout_partway_through_a_message_loses_nothing() {
        let first = Frame::Reply {
            to: 1,
            payload: ReplyPayload::Ok,
        };
        let second = Frame::Error {
            to: 2,
            message: "second".to_owned(),
        };
        let first_line = frame_line(&first);
        let third = first_line.len() / 3;
        let (head, tail) = first_line.split_at(third);
        let (middle, tail) = tail.split_at(third);
        let mut rest = tail.to_vec();
        rest.extend(frame_line(&second));
        let script = [
            Some(head.to_vec()),
            None,
            Some(middle.to_vec()),
            None,
            Some(rest),
        ]
        .into_iter()
        .collect();
        let mut reader = MessageReader::new(io::BufReader::new(ScriptedReader(script)));

        for _ in 0..2 {
            let timed_out = reader.read::<Frame>().expect_err("the read times out");
            assert_eq!(timed_out.kind(), io::ErrorKind::TimedOut);
        }
        assert_eq!(reader.read::<Frame>().expect("reads"), Some(first));
        assert_eq!(reader.read::<Frame>().expect("reads"), Some(second));
        assert_eq!(reader.read::<Frame>().expect("reads"), None);
    }

    #[test]
    fn a_close_partway_through_a_message_is_an_error_not_a_clean_end() {
        let line = frame_line(&Frame::Reply {
            to: 1,
            payload: ReplyPayload::Ok,
        });
        let script = [Some(line[..line.len() - 3].to_vec())]
            .into_iter()
            .collect();
        let mut reader = MessageReader::new(io::BufReader::new(ScriptedReader(script)));

        let error = reader
            .read::<Frame>()
            .expect_err("a cut-off message is an error");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }
}
