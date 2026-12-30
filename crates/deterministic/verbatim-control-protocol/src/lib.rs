//! The control protocol, which a client and Core's control plane speak
//! ([`PROTOCOL_VERSION`] gives each version's change).
//!
//! Newline-delimited compact JSON over the named pipe
//! `\\.\pipe\verbatim-control`. Clients send [`RequestEnvelope`]s; the
//! server answers every request with a [`Frame::Reply`] or [`Frame::Error`]
//! carrying the request's id, but for [`Request::Quit`] and
//! [`Request::InjectFault`] as their docs say, and pushes [`Frame::JobStarted`] frames, and
//! [`Frame::SpeechQueued`], [`Frame::SpeechStarted`], [`Frame::SpeechEnded`],
//! [`Frame::Sound`], and [`Frame::SpeechPaused`] frames, to connections
//! that subscribed.
//!
//! Tier: vocabulary. It holds the types alone; `verbatim-control` has the
//! pipe, the plane that serves it and the client, and gives this crate as its
//! module `protocol`. A crate that uses the pipe names the types through it;
//! one that does not, as Core and its shell's logic, names this crate, so that
//! nothing Windows-specific comes with them.
//!
//! - Core makes the reports of its state here itself, so a field added to one
//!   does not compile until Core fills it, and no copy of it is kept in step.
//!   Of [`StatusInfo`] Core makes the outposts and whether it is ready: its
//!   shell adds the process and version, and the plane the synthesizer.
//! - The form is public: a client may be of another build. `pinned.rs` holds
//!   the exact JSON of every message, and a change of it is a new version.
//! - Of this crate, Verbatim's recordings save only what `asked.rs` holds: a request
//!   as Core takes it, which is never on the wire, with the [`ReloadOf`] in it, which
//!   is. `pinned.rs` holds the text of each too: a change of `asked.rs` alone breaks
//!   older recordings but is no new version. So nothing else saved follows the public
//!   form.

#![forbid(unsafe_code)]
// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod asked;
mod dump;
mod job;
mod message;
mod reload;
mod state;

use serde::{Deserialize, Serialize};
use verbatim_model::{TraceId, UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::recording::{ShortLog, VideoOf};
use verbatim_protocol::peer::{ProcessRun, Time};

pub use asked::*;
pub use dump::*;
pub use job::*;
pub use message::*;
pub use reload::*;
pub use state::*;
pub use verbatim_protocol::latency::{LatencyRecord, LatencyStage, LatencyStageKind};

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
/// [`Plain`](verbatim_protocol::peer::ServedBy::Plain), and removes the handled-input frame. Version 7
/// requires every field an older peer could leave out, a none sent as
/// `null`, and gives a dumped node's and a focus entry's role, name, value
/// and states as a [`FieldRead`], a failed read apart from an empty one.
/// Version 8 gives a trace id as its text, such as `listener-1.2:481`, which
/// names the process that began it, and gives the focus report's focus and
/// ancestors under `ancestry`, not `line`, each ancestor without its value. It
/// gives every moment as a [`Time`], microseconds on the run's clock, its field
/// named without `_ms`; a program by its [`ProcessRun`], its creation time in
/// Windows' own count; and the process serving a window and a program's name as
/// the protocol between Verbatim's processes has them. It removes the old app's
/// answer to [`Request::DumpFocus`]. It refuses every message that leaves out a
/// none, where version 7 read most as none. Its [`Frame::JobStarted`] says
/// which entry of Core's queue started running, where its `Event` frame
/// carried an application's event, and the frame of an utterance queued is
/// [`Frame::SpeechQueued`]. Its latency record is of the first utterance of a
/// trace, once its first frame has played, so it gives every moment, the
/// first as `began_at`, and the wait behind earlier speech as `waited_us`,
/// `null` when not known; its [`LatencyStageKind`] has fourteen more stages,
/// where the time before the reducer went, four of them with a count of asks
/// or calls. Its [`Request::Hello`] is refused for any other version. Its
/// [`Request::AwaitIdle`] gives its time in microseconds. Its
/// [`Request::DumpFocus`] reports the focus alone, each entry with its API,
/// and [`Request::DumpQueue`] the queue, its front's request and the ids
/// Core holds. Its tree dump gives each node by its API with that API's
/// reads, a failed read apart from none, says how its walk ended, and is
/// answered [`ReplyPayload::TreeNotDumped`] when it has no tree. A dumped
/// cell gives its row and column.
/// Version 9 adds [`Request::InjectFault`], which a release build refuses.
/// Version 10 adds [`Request::StartRecording`] and
/// [`Request::StopRecording`], and dumps a recorded run as any other.
/// Version 11 adds [`Request::ReloadRules`].
/// Version 12 gives each entry of the focus's ancestry what a rule can name of
/// it: its window's class and control id, and [`AncestryEntry::identity`].
/// Version 13 gives each entry its [`AncestryEntry::description`],
/// [`AncestryEntry::level`] and position, its [`AncestryEntry::value`], which the focus
/// alone had, and what the rules changed of it, [`AncestryEntry::changed_by`]; names its
/// API once, by
/// [`AncestryEntry::identity`], which tells an `IAccessible2` object from another of
/// MSAA; and gives what one read answers of its window as one,
/// [`AncestryEntry::window_read`].
pub const PROTOCOL_VERSION: u32 = 13;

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
    /// Must be the first request on a connection: names the protocol
    /// version the client speaks, which must be [`PROTOCOL_VERSION`]. Any
    /// other is answered [`Frame::Error`], and the connection closed.
    Hello {
        /// The protocol version the client speaks.
        protocol_version: u32,
    },
    /// Asks for a status snapshot.
    Status,
    /// Starts streaming [`Frame::JobStarted`] and [`Frame::OutpostEnded`]
    /// frames on this connection.
    SubscribeEvents,
    /// Starts streaming [`Frame::SpeechQueued`], [`Frame::SpeechStarted`],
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
    /// Asks for the latency records Verbatim keeps, the last 100: each of
    /// the first utterance of a trace, kept once its first frame has
    /// played, even if it is cut later. A trace's later utterances have
    /// none.
    Latency {
        /// At most this many, the newest; 0 asks for none.
        last_n: u32,
    },
    /// Asks for a dump of the committed focus's top-level window's tree, its
    /// nodes walked as Core's navigation walks them, each window through the
    /// API Core reads it with. Answered by [`ReplyPayload::DumpTree`], or
    /// [`ReplyPayload::TreeNotDumped`] when there is no tree.
    DumpTree {
        /// Whether each node's location and whether it is off the screen
        /// are read too. They are not otherwise, since for some elements, a
        /// window's title bar among them, the application's UI thread is
        /// asked for them; each node's location is then
        /// [`Location::NotAsked`].
        locations: bool,
    },
    /// Asks Verbatim to write a dump of its trace: the newest lines of
    /// Core's and every live reader's ring. Answered with
    /// [`ReplyPayload::DumpRecorder`] once the dump is written, naming its
    /// folder, while a recording runs too; with [`Frame::Error`] saying why when it
    /// cannot be written, or when no process is traced.
    DumpRecorder,
    /// Starts recording every process of Verbatim's into `folder`. Answered
    /// with [`ReplyPayload::RecordingStarted`] once Core records and every
    /// running reader has been told; with [`Frame::Error`] saying why where a
    /// recording runs, starts or stops already, or none can start.
    StartRecording {
        /// Its folder: an absolute path, absent or empty.
        folder: String,
        /// Whether to record a video of the screen and Verbatim's audio too.
        /// One that does not start leaves the recording without it, as the
        /// answer says; the answer can then take 35 seconds.
        video: bool,
    },
    /// Stops the recording that runs, however it began, and seals it. Answered
    /// with [`ReplyPayload::RecordingStopped`] once it is sealed, which takes as
    /// long as its length asks; with [`Frame::Error`] where none runs, or where
    /// it could not be sealed, saying why and what to do. The recording has
    /// ended either way, but for one that was still starting: that stop is
    /// refused, and the recording goes on.
    StopRecording,
    /// Asks Verbatim to exit cleanly. It has no reply: its one answer is
    /// the end of every connection as the process exits, after every frame
    /// sent before it, and the exit code says how it went. A recording that was
    /// asked for is saved first, for a bounded time; a second quit does not wait.
    Quit,
    /// Waits until Core is idle, and answers [`ReplyPayload::Idle`]: the
    /// harness's barrier, for asserting that nothing more was said. Idle
    /// means Core has handled the input numbered `after_input`, when given
    /// (the number the end-to-end agent puts on each key it injects, which
    /// the keyboard hook reads), and everything sent to it before this
    /// request, its queues are empty, and no request to an outpost is
    /// outstanding. Every utterance said before the reply is announced on
    /// this connection before it, when the connection is subscribed to
    /// speech. Answered by [`ReplyPayload::NotIdle`] when Core is not idle
    /// within `timeout_us` on its own clock, or a reader did not answer
    /// whether it is idle in time, naming what was outstanding.
    AwaitIdle {
        /// The number of the last injected input to wait for, if any.
        #[serde(deserialize_with = "verbatim_model::required::present")]
        after_input: Option<u64>,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Asks for Core's committed focus with its ancestors, read between two
    /// steps: what a failed test saves beside its timeline, and what a
    /// developer reads of a running Verbatim. Answered by
    /// [`ReplyPayload::Focus`].
    DumpFocus,
    /// Asks for Core's queue, the request its front awaits and the ids Core
    /// holds of each reader, read between two steps. Answered by
    /// [`ReplyPayload::Queue`].
    DumpQueue,
    /// Has Verbatim read the rules of its own modules again, which speaks what
    /// came of it. It carries no path and no rule, so a client can only have
    /// Verbatim's own folder read. Answered by [`ReplyPayload::RulesReloaded`]
    /// once a key pressed next meets the rules in force; by [`Frame::Error`],
    /// changing nothing, while another reload is under way, for a name that
    /// can be no module's, and where the folder cannot be read. Core has no
    /// limit on the read of its disk.
    ReloadRules {
        /// Which modules'.
        of: ReloadOf,
    },
    /// Raises `fault`, for the tests of how Verbatim contains each way a
    /// process can end. A release build refuses it with [`Frame::Error`],
    /// raising nothing. In a debug build it has no reply, as [`Request::Quit`]
    /// has none: every fault ends Core, so its one answer is the end of
    /// every connection as Core's process ends, and no later request on
    /// the connection is read. A reply sent before the fault could not be
    /// known to reach the client before the process ended.
    ///
    /// [`InjectedFault::PanicHook`] is answered [`Frame::Error`], raising
    /// nothing, when Core has no keyboard hook (a test's Core, under
    /// `VERBATIM_TEST_HOOK=none`), and when Windows refuses its key, as
    /// [`Request::SendKeys`] is. A key Windows drops in silence while
    /// reporting it sent, as for a window of higher integrity in front,
    /// raises nothing and gets no reply until the connection ends: a limit.
    ///
    /// The rules and their reasons:
    /// `books/dev/src/explanation/design/containment.md`, "Faults
    /// raised for the tests".
    InjectFault {
        /// The fault.
        fault: InjectedFault,
    },
}

/// A fault [`Request::InjectFault`] raises in a debug build's Core, in the
/// turn that takes it, or, for [`InjectedFault::PanicHook`], at the key the
/// control plane sends for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InjectedFault {
    /// A panic on Core's thread.
    PanicCore,
    /// A panic on a new thread of Core's, standing for each thread of
    /// Core's that does not catch.
    PanicThread,
    /// A panic in the keyboard hook's procedure, at a key the control
    /// plane sends with `SendInput`, which the hook passes on.
    PanicHook,
    /// An access violation on Core's thread.
    Crash,
    /// A fast fail on Core's thread, which runs no handler.
    FastFail,
    /// Core's thread parked for good in its turn, which its guardian
    /// judges hung.
    Hang,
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
    /// An entry of Core's queue whose job started running (subscription
    /// frame, sent to event subscribers): one for each entry Core runs,
    /// keys' and timers' among them, as its job starts, and none again when
    /// the job goes on after a wait. An event that was replaced, refused or
    /// dropped before its turn has none; the log says what became of it. It
    /// comes before every speech frame of its entry's.
    JobStarted {
        /// The entry's trace id.
        trace_id: TraceId,
        /// The step its job started in, so entries of one step share it.
        at: Time,
        /// Its job's name.
        job: String,
        /// The name of the kind of event it came from, `None` for an entry
        /// no event began, or whose job found its object itself.
        #[serde(deserialize_with = "verbatim_model::required::present")]
        event: Option<String>,
        /// What it is about.
        place: JobPlace,
    },
    /// One utterance queued to be spoken (subscription frame). Every
    /// utterance announced this way is followed, later, by exactly one
    /// [`Frame::SpeechEnded`] (decision D17).
    SpeechQueued {
        /// The utterance.
        utterance: UtteranceId,
        /// Trace ID of the event behind it.
        trace_id: TraceId,
        /// The rendered text handed to the synth.
        text: String,
        /// When the OS event behind this utterance was first observed;
        /// `None` for Core-originated speech with no triggering event, such
        /// as the startup announcement.
        #[serde(deserialize_with = "verbatim_model::required::present")]
        event_observed_at: Option<Time>,
        /// When Core said it, just before it handed it to speech; a latency
        /// record's `speech_queued_at` is when speech took it.
        queued_at: Time,
    },
    /// An utterance's first audio frame has played (subscription frame).
    SpeechStarted {
        /// The utterance.
        utterance: UtteranceId,
        /// When it started.
        at: Time,
    },
    /// An utterance has ended (subscription frame): completed when the
    /// device played its last frame, or cancelled, or failed. Carries no
    /// text, so it never competes with [`Frame::SpeechQueued`] as a matchable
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
        program: ProcessRun,
        /// Why it ended, from its exit code.
        end: ChildEnd,
    },
    /// A sound played at once for an event, outside any utterance
    /// (subscription frame, sent to speech subscribers): the exit sound,
    /// for instance. A sound in the speech stream is named in its
    /// utterance's [`Frame::SpeechQueued`] text instead.
    Sound {
        /// The id of the indication the sound reports, such as `exit`; it
        /// reads as `sound: exit`, as a sound in an utterance's text does.
        indication: String,
        /// When it started playing.
        at: Time,
    },
    /// Speech was paused where it was, or resumed (subscription frame,
    /// sent to speech subscribers): Shift pauses and resumes it, and a
    /// cancel ends a pause. Sent once the pause or resume is applied, once
    /// per change.
    SpeechPaused {
        /// `true` for a pause, `false` for a resume.
        paused: bool,
        /// When it was applied.
        at: Time,
    },
}

/// Payload of a [`Frame::Reply`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ReplyPayload {
    /// Answer to [`Request::Hello`]: the version the server speaks, the one
    /// the client named.
    Hello {
        /// The protocol version.
        protocol_version: u32,
    },
    /// Plain acknowledgement.
    Ok,
    /// Answer to [`Request::Status`].
    Status(StatusInfo),
    /// Answer to [`Request::Latency`], newest first; empty when no trace's
    /// first utterance has played.
    Latency(Vec<LatencyRecord>),
    /// Answer to [`Request::DumpTree`]: the walked tree, and how its walk
    /// ended.
    DumpTree(TreeDump),
    /// Answer to [`Request::DumpTree`] that has no tree, and why.
    TreeNotDumped(TreeNotDumped),
    /// Answer to [`Request::DumpRecorder`]: the folder the dump was
    /// written to, in Verbatim's dumps folder.
    DumpRecorder {
        /// Absolute path of the dump's folder.
        path: String,
    },
    /// Answer to [`Request::StartRecording`].
    RecordingStarted {
        /// The recording's folder.
        folder: String,
        /// What came of its video.
        video: VideoOf,
    },
    /// Answer to [`Request::StopRecording`].
    RecordingStopped {
        /// Absolute path of the sealed recording.
        path: String,
        /// Each log of it that ends early, was not recorded or cannot be
        /// replayed, and its video or a sound file of that which is missing or
        /// not whole.
        short: Vec<ShortLog>,
    },
    /// Answer to [`Request::AwaitIdle`]: Core is idle.
    Idle,
    /// Answer to [`Request::AwaitIdle`]: Core was not idle by its deadline,
    /// or a reader did not answer whether it is idle in time.
    NotIdle(Outstanding),
    /// Answer to [`Request::DumpFocus`].
    Focus(CommittedFocus),
    /// Answer to [`Request::DumpQueue`].
    Queue(QueueReport),
    /// Answer to [`Request::ReloadRules`] that was carried out, whether or not
    /// anything changed.
    RulesReloaded {
        /// The number of the rules in force, whether or not this reload began
        /// them.
        generation: u64,
        /// What came of each module the reload was of.
        modules: Vec<ModuleReload>,
    },
}

#[cfg(test)]
mod pinned;
