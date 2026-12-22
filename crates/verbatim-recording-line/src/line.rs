//! The lines of a recording: one
//! JSON object a line, each carrying `p` (its process's log), `h` (its
//! thread, or the finalizing that wrote it), `t` (its time on the run's
//! shared clock, in microseconds) and one key naming its kind, whose value
//! is the kind's content:
//!
//! `{"p":"outpost-812-1","h":2,"t":1765300000123456,"c":["uia focused"]}`
//!
//! A log, and a sealed recording, begins with one header line,
//! `{"hd":{...}}`, which carries no envelope. Lines are numbered in
//! their process's log from 1, the header unnumbered; every line, written
//! or lost, takes the next number, and a `gap` line's lost lines took the
//! numbers before its own.
//!
//! Every kind is decoded straight from the text, never through a buffered
//! value such as `serde_json::Value`, since a buffered string refuses the
//! unpaired surrogates a [`Utf16`] may hold; so no kind's content is an
//! internally tagged, untagged or flattened enum, and a hand-off's item is
//! kept as its JSON text ([`Json`]).

mod spans;
mod text;

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize, Serializer};

use verbatim_windows_calls::api::route::Route;
pub use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::{as_text, from_text};
use verbatim_windows_calls::raw::Raw;
use verbatim_windows_calls::utf16::Utf16;

use crate::ids::{LogId, ObjectId, PipePlace, RefId, ThreadNo};

pub use spans::{CoreStop, Due, Ended, Halt, Over, Refusal};
pub use text::{assemble, header_text, key_of};

/// The format's version, which the header carries. A change to any line
/// kind, to what a hand-off, a message or a saved part in a line may hold,
/// or to the sealed database's tables, changes it, since a replay reads
/// each back; a recording of another version is not read.
pub const VERSION: u32 = 22;

/// The header: what made the recording, and the clock its times are on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// The format's version, [`VERSION`].
    pub version: u32,
    /// Verbatim's commit.
    pub commit: String,
    /// The build's profile.
    pub profile: Profile,
    /// The Windows it ran on.
    pub windows: Windows,
    /// The performance counter's frequency, in counts a second.
    pub frequency: NonZeroU64,
    /// The run's clock offset, in microseconds, from the performance
    /// counter's to the Unix epoch's (`verbatim_process::clock`).
    pub offset: u64,
    /// Where the video starts: in a sealed recording of the `video` level,
    /// the shared clock's reading at its first frame, so that a line at
    /// time t is at t minus it in the video.
    pub video: VideoStart,
}

/// A performance counter reading, `count` at `frequency`, on a clock whose
/// offset is `offset`: microseconds since the Unix epoch. The one rule by
/// which the run's clock (`verbatim_process::clock`), a frame's present time
/// and a recording's header place a counter reading; none for a negative
/// reading, which no counter gives, or one past the clock's range.
#[must_use]
pub fn placed(count: i64, frequency: NonZeroU64, offset: u64) -> Option<u64> {
    let count = u128::try_from(count).ok()?;
    let frequency = std::num::NonZeroU128::from(frequency);
    let us = u64::try_from(count.saturating_mul(1_000_000) / frequency).ok()?;
    offset.checked_add(us)
}

/// Where a recording's video starts, as its header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoStart {
    /// No video start is known: a process's log, which is written before
    /// any video is joined, or a sealed recording with no video.
    None,
    /// The video's first frame, in microseconds on the run's clock.
    At(u64),
}

/// The profile Verbatim was built with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Cargo's `dev` profile, into `target/debug`.
    Debug,
    /// Cargo's `release` profile.
    Release,
}

/// The Windows a recording was made on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Windows {
    /// The build number.
    pub build: u32,
    /// The update revision.
    pub revision: u32,
    /// The display version, such as `25H2`, as the registry holds it.
    pub display_version: Utf16,
    /// UI Automation core's file version, as its file holds it.
    pub uia_core: Utf16,
}

/// The header as its own line.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeaderLine {
    /// The header.
    #[serde(rename = "hd")]
    pub header: Header,
}

/// Who wrote a line: a thread of its process, or the recording process's
/// finalizing of the log after the process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// The process's thread.
    Thread(ThreadNo),
    /// The finalizing of the log.
    Finalizer,
}

/// One line of a process's log.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The process's log.
    pub p: LogId,
    /// Who wrote it.
    pub th: Origin,
    /// When, on the run's shared clock, in microseconds.
    pub t: u64,
    /// What it records.
    pub kind: Kind,
}

/// What a line records.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The process's start: its log's first line after the header.
    Process(ProcessStart),
    /// A thread's first line.
    Thread(ThreadStart),
    /// A call across Verbatim's boundary, written before it is made.
    Call(Call),
    /// A call's raw answer, written after it returned.
    Answer(Answer),
    /// A reference to an object released.
    Release(Release),
    /// A hand-off given, or a pipe message about to be written.
    Send(Sent),
    /// A hand-off taken by its receiver's reducer.
    Take(Take),
    /// A pipe message read.
    Receive(Receive),
    /// A clock read a reducer is given.
    Clock(Clock),
    /// A panic.
    Panic(Panic),
    /// Lines lost.
    Gap(Gap),
    /// Recording stopped.
    Stopped(Stopped),
    /// Where the log ended mid-line, written by finalizing.
    Cut(Cut),
    /// The process's exit code, written by finalizing.
    End(End),
    /// A key the keyboard hook received, with its decision and what the
    /// decision read.
    Key(KeyRecord),
    /// An utterance's start, mark, end or cut, as the speech side reports
    /// it.
    Speech(Recorded),
    /// The synthesizer link: a command as written, or an answer as read.
    Synth(Synth),
    /// The audio device: an open with its format, or a device event.
    Device(Recorded),
    /// An audio pass that wrote frames or found an underrun.
    Pass(Pass),
    /// The guardian's: a Core generation's start or end.
    Generation(GenerationLine),
    /// The guardian's: the exit code of a process it learnt of.
    Exit(ExitLine),
    /// A call of a typed API, written before it is made.
    Typed(Typed),
    /// A typed call's answer, written after it returned.
    Returned(Returned),
    /// A new reference to an object, cloned from another reference.
    Copy(Copied),
    /// A typed callback, as its registration's sink received it.
    Delivered(Delivered),
    /// A counted call the worker's gate refused, written in place of the
    /// call, or an event dropped with nothing read, written after its
    /// `delivered` line.
    Refused(Refused),
    /// A reader's write to Core that failed, written by its main thread
    /// where it learnt of the failure.
    Unwritten(Unwritten),
    /// A checkpoint's part, written by the thread whose state it holds at a
    /// quiet turn (`docs/design/trace.md`, "3. Checkpoints").
    Checkpoint(Checkpoint),
    /// What ended a thread's root with no message and no item.
    Halt(Halt),
    /// A thread's own timer, stepped before the input just opened.
    Due(Due),
    /// A callback on a thread Windows owns returned.
    Ended(Ended),
    /// A thread's loop is over.
    Over(Over),
}

/// A checkpoint's part: the state of the thread that wrote it, from which
/// a replay starts that thread at this line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    /// The object ids and reference numbers, one count, the writing thread
    /// gave before this line, which the
    /// recorder adds from the thread's own entry: its next id is one more.
    pub minted: u32,
    /// The part.
    pub part: Part,
}

/// Which part of a checkpoint a line holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Part {
    /// The process's root part, written by its reducer's thread.
    Root {
        /// Each numbered thread's `thread` line, the thread numbered `n` at
        /// `n - 1`, as the log held them when this line was written.
        threads: Vec<ThreadStart>,
        /// The parts of other threads its checkpoint holds, each written
        /// after this line: a reader's workers' and its registration
        /// thread's; none of Core's. The checkpoint is whole once each is
        /// written before the next root part, and the process's start
        /// point is the last of them, or this line if it names none.
        parts: Vec<PartName>,
        /// The root's state, as its process writes it.
        state: Json,
    },
    /// A reader's worker's part, written by the worker's thread at its
    /// `Checkpoint` item, between jobs.
    Worker {
        /// The worker's id.
        worker: u64,
        /// The number of the root part whose checkpoint it is of.
        root: NonZeroU64,
        /// Its state, as its process writes it.
        state: Json,
    },
    /// A reader's registrations, written by its registration thread at its
    /// `Checkpoint` item.
    Registrations {
        /// The number of the root part whose checkpoint it is of.
        root: NonZeroU64,
        /// Its state, as its process writes it.
        state: Json,
    },
}

/// A part a root part names, which its checkpoint holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PartName {
    /// Worker `worker`'s.
    Worker {
        /// The worker's id.
        worker: u64,
    },
    /// The registration thread's.
    Registrations,
}

impl Part {
    /// The name a root part gives it; none for a root part.
    #[must_use]
    pub const fn name(&self) -> Option<PartName> {
        match self {
            Self::Root { .. } => None,
            Self::Worker { worker, .. } => Some(PartName::Worker { worker: *worker }),
            Self::Registrations { .. } => Some(PartName::Registrations),
        }
    }

    /// The number of the root part that named it; none for a root part.
    #[must_use]
    pub const fn root(&self) -> Option<NonZeroU64> {
        match self {
            Self::Root { .. } => None,
            Self::Worker { root, .. } | Self::Registrations { root, .. } => Some(*root),
        }
    }
}

/// A reader's write to Core that failed: the frames from the one that
/// failed on were never written, though their `send` lines stand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unwritten {
    /// The write of the frame at `at`, whose `send` line is the thread's
    /// line before this one, failed as it was made: the step that sent it
    /// made none of its later effects.
    Sending {
        /// The frame's place.
        at: PipePlace,
        /// Why.
        error: IoFailure,
    },
    /// A write in flight, or one queued behind it, failed as it completed,
    /// a wake of the main thread of its own: no frame from the one in
    /// flight on was written.
    Completing {
        /// Why.
        error: IoFailure,
    },
}

/// An I/O error as std gave it, so that a replay rebuilds the error the
/// live code decided by on any platform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IoFailure {
    /// Its kind, as std's `ErrorKind` names itself, such as `BrokenPipe`.
    pub kind: String,
    /// The Windows error code it came from, when it came from one.
    pub code: Option<i32>,
    /// Its text.
    pub text: String,
}

/// The kinds of I/O error a replay rebuilds by name: those a pipe's write
/// gives, and std's other common ones.
const IO_KINDS: [std::io::ErrorKind; 18] = {
    use std::io::ErrorKind::{
        AlreadyExists, BrokenPipe, ConnectionAborted, ConnectionRefused, ConnectionReset,
        Interrupted, InvalidData, InvalidInput, NotConnected, NotFound, Other, OutOfMemory,
        PermissionDenied, TimedOut, UnexpectedEof, Unsupported, WouldBlock, WriteZero,
    };
    [
        AlreadyExists,
        BrokenPipe,
        ConnectionAborted,
        ConnectionRefused,
        ConnectionReset,
        Interrupted,
        InvalidData,
        InvalidInput,
        NotConnected,
        NotFound,
        Other,
        OutOfMemory,
        PermissionDenied,
        TimedOut,
        UnexpectedEof,
        Unsupported,
        WouldBlock,
        WriteZero,
    ]
};

impl IoFailure {
    /// `error`, as it is written.
    #[must_use]
    pub fn of(error: &std::io::Error) -> Self {
        Self {
            kind: format!("{:?}", error.kind()),
            code: error.raw_os_error(),
            text: error.to_string(),
        }
    }

    /// The error rebuilt, of its kind, from which the code that met it
    /// decides; a kind this build does not name is rebuilt as `Other`, its
    /// name kept in the text, which no code decides by.
    #[must_use]
    pub fn error(&self) -> std::io::Error {
        let kind = IO_KINDS
            .into_iter()
            .find(|kind| format!("{kind:?}") == self.kind);
        match kind {
            Some(kind) => std::io::Error::new(kind, self.text.clone()),
            None => std::io::Error::other(format!("{}: {}", self.kind, self.text)),
        }
    }
}

/// A typed API's call, before it is made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Typed(pub verbatim_windows_calls::api::Call);

/// A typed call's answer, written `[call, answer]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Returned {
    /// The line number of its call.
    pub call: NonZeroU64,
    /// What came back, as the call's answer type wrote it.
    pub answer: Json,
}

impl Serialize for Returned {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (self.call, &self.answer).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Returned {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (call, answer) = <(NonZeroU64, Json)>::deserialize(deserializer)?;
        Ok(Self { call, answer })
    }
}

/// A typed callback, delivered to its registration's sink.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivered {
    /// The registration's recording id.
    pub to: ObjectId,
    /// The callback.
    pub callback: verbatim_windows_calls::api::Callback,
    /// The number of its thread's call it ran inside, whose answer had not
    /// come; none for one its thread's loop ran, or Windows' own.
    pub inside: Option<NonZeroU64>,
    /// The number of the trace its event begins, which the callback took
    /// as it was entered, before this line was written: the replay gives
    /// it to the callback it delivers.
    pub trace: NonZeroU64,
}

impl Delivered {
    /// Whether an `ended` line closes it: a UI Automation event's, inside no
    /// call, since only Windows' threads run one so and they write no other
    /// line. A hook's is closed by its thread's next line that begins an
    /// input, or by its loop's end, and one inside a call by that call's
    /// answer.
    #[must_use]
    pub const fn is_ended(&self) -> bool {
        use verbatim_windows_calls::api::Callback;
        matches!(self.callback, Callback::Uia(_)) && self.inside.is_none()
    }
}

/// A new reference to an object, a clone, with its own number. Every other
/// line names the object by its id, whichever reference it was held by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Copied {
    /// The new reference's number.
    #[serde(serialize_with = "as_text", deserialize_with = "from_text")]
    pub reference: RefId,
    /// The object.
    pub object: ObjectId,
}

/// A process's start, its files' bytes as `C`: their hash in its line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessStart<C = verbatim_windows_calls::blob::Hash> {
    /// Its process id, which the guardian's log's name does not hold.
    pub pid: NonZeroU32,
    /// Its image's path.
    pub image: Utf16,
    /// Its creation time, raw, as `GetProcessTimes` gives it of the
    /// process itself: with the process id in the log's name, what the
    /// recording process checks to know the process has ended, since
    /// Windows reuses a process id.
    pub created: u64,
    /// What it read of its surroundings at its start.
    pub start: verbatim_windows_calls::start::Start<C>,
}

/// The COM apartment a thread is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Apartment {
    /// COM is not initialized on it.
    None,
    /// A single-threaded apartment.
    Sta,
    /// The multithreaded apartment.
    Mta,
}

/// A thread's first line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThreadStart {
    /// Its name; none for a thread the system named nothing.
    pub name: Option<String>,
    /// Its role in its process: what it may do by the threads tables.
    pub role: ThreadRole,
    /// Its apartment.
    pub apartment: Apartment,
}

/// A thread's role, as the threads tables name it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadRole {
    /// A role the recording code named.
    Named(String),
    /// A thread that recorded without saying its role first: one Verbatim
    /// did not start, such as UI Automation's or COM's, releasing an
    /// object. Its name is the system's.
    Unnamed,
}

/// A call, before it is made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// What is called, such as `IUIAutomationElement::GetCurrentPropertyValue`.
    pub kind: String,
    /// Its arguments, raw; objects by recording id.
    pub args: Vec<Raw>,
}

/// A call's answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// The line number of its call.
    pub call: NonZeroU64,
    /// What came back, raw.
    pub result: Raw,
}

/// A reference released: which of its object's, and the object, so that
/// the line is read alone, its `copy` line overwritten or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// The reference's number: the object's own, or its `copy` line's.
    #[serde(serialize_with = "as_text", deserialize_with = "from_text")]
    pub reference: RefId,
    /// The object.
    pub object: ObjectId,
}

/// A hand-off given, or a pipe message about to be written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sent {
    /// An item handed to another thread of the process; its line number is
    /// its stamp.
    Hand {
        /// The route its type names
        /// ([`HandOff::route`](verbatim_windows_calls::api::HandOff::route)).
        route: Route,
        /// The item, as its own `Serialize` writes it.
        item: Json,
    },
    /// A message to be written on a pipe, named by its place; the receiver
    /// writes its content.
    Pipe(PipePlace),
}

/// A hand-off taken by its receiver's reducer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Take {
    /// An item stamped by the line number of its `send` or `receive`.
    Line(NonZeroU64),
    /// The thread's own timer, its due come: a step that no item brought.
    Timer {
        /// When it was due, in microseconds on the run's clock.
        due: u64,
    },
    /// An item the keyboard hook posted, which writes no line, with its
    /// content.
    Key {
        /// The key's number, minted by the hook.
        seq: u64,
        /// The item's place among that key's posts.
        place: u32,
        /// The item.
        item: Json,
    },
    /// An item the audio thread gave, which writes no line, with its
    /// content.
    Pass {
        /// The pass's number.
        n: u64,
        /// The item.
        item: Json,
    },
    /// An item stamped by a recorder that did not record, with its
    /// content, so that none is taken unrecorded: it can come only from a
    /// hand-off made before its process started recording, which the
    /// order of a process's start rules out.
    Off {
        /// The item.
        item: Json,
    },
}

/// A pipe message read, with its content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receive {
    /// Its place on its pipe.
    pub at: PipePlace,
    /// The message.
    pub item: Json,
}

/// A clock read given to a reducer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    /// The time read, in microseconds on the run's clock.
    pub us: u64,
}

/// A counted call the gate refused: its worker was abandoned, so the call
/// was not made. The replay's gate answers "abandoned" exactly where its
/// turn holds one next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refused {
    /// Why.
    pub why: Refusal,
}

/// A panic, written in the panic hook on the panicking thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panic {
    /// The panic's message.
    pub message: String,
    /// Where it panicked.
    pub location: String,
    /// Whether a catch contained it.
    pub catch: PanicCatch,
    /// Its backtrace.
    pub backtrace: Backtrace,
    /// The number of its thread's last input line (a `take`, `receive`
    /// or `delivered`), the one its unfinished turn began at; none
    /// when the thread had written none.
    pub input: Option<NonZeroU64>,
}

/// Whether a catch contained a panic: the replay takes a reader's main
/// thread as having contained one only on its catch's word, so that a
/// panic in the reader's clean end, after its last turn, is not taken for
/// that turn's (Claude, 2026-12-20).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanicCatch {
    /// It unwound to the catch of this edge.
    Caught {
        /// The edge's name.
        edge: String,
    },
    /// No catch ran on its thread: the process's policy ended it.
    Uncaught,
}

/// A panic's backtrace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backtrace {
    /// Captured.
    Captured(String),
    /// Not captured on this thread.
    NotCaptured,
}

/// Lines lost, the numbers before this line's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    /// How many.
    pub lost: NonZeroU64,
}

/// Recording stopped, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stopped {
    /// Why.
    pub why: StopWhy,
}

/// Why recording stopped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopWhy {
    /// The process quit normally.
    Quit,
    /// The log could not be written further, with the error.
    Failed(String),
}

/// Where finalizing cut a log short.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Cut {
    /// It ended mid-line: the bytes of the torn line, cut off.
    Torn(NonZeroU64),
    /// A line named a blob whose store file is missing or not whole:
    /// that line and every one after it, cut off.
    Unstored(verbatim_windows_calls::blob::Hash),
}

/// The process's end, written by finalizing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct End {
    /// Its exit code.
    pub exit: Exit,
}

/// A process's exit code as finalizing learnt it: from the guardian's log
/// or Core's, from the guardian's handle, or not at all where neither log
/// holds it.
/// Written as the number, or as `"unknown"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The exit code, raw.
    Code(u32),
    /// The guardian ended before it wrote the code.
    Unknown,
}

impl Serialize for Exit {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Code(code) => serializer.serialize_u32(*code),
            Self::Unknown => serializer.serialize_str("unknown"),
        }
    }
}

impl<'de> Deserialize<'de> for Exit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ExitVisitor)
    }
}

/// Reads an exit code, or `"unknown"`.
struct ExitVisitor;

impl Visitor<'_> for ExitVisitor {
    type Value = Exit;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an exit code or \"unknown\"")
    }

    fn visit_u64<E: de::Error>(self, code: u64) -> Result<Exit, E> {
        u32::try_from(code)
            .map(Exit::Code)
            .map_err(|_too_large| E::custom(format!("{code} is no 32-bit exit code")))
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Exit, E> {
        match text {
            "unknown" => Ok(Exit::Unknown),
            other => Err(E::custom(format!(
                "{other:?} is neither an exit code nor \"unknown\""
            ))),
        }
    }
}

/// A key the keyboard hook received: its raw
/// `KBDLLHOOKSTRUCT`, the key number it minted, its decision and the
/// shared facts the decision read, written by Core's shell as it drains
/// the hook's own ring.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyRecord {
    /// The key number the hook minted, none for a transition no machine
    /// decided.
    pub seq: Option<u64>,
    /// When it arrived at the hook, on the run's clock: for a key the
    /// machine decided, the time it was decided by.
    pub arrived: u64,
    /// The virtual key.
    pub vk: u32,
    /// The scan code.
    pub scan: u32,
    /// The flags, the injected and lower-integrity bits among them.
    pub flags: u32,
    /// Windows' time for it, in milliseconds.
    pub time: u32,
    /// Its extra information, pointer-sized.
    pub extra: usize,
    /// The hook's decision.
    pub decision: Json,
    /// The shared facts the decision read.
    pub read: Json,
}

/// A record of the speech side or the audio device, as its own type
/// writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recorded {
    /// What happened, such as `start`, `mark`, `end`, `cut`, `open` or
    /// `invalidated`.
    pub what: String,
    /// Its content.
    pub item: Json,
}

impl Recorded {
    /// `what`, with `item` written by its own `Serialize`.
    ///
    /// # Errors
    ///
    /// `item`'s `Serialize` failed.
    pub fn of<T: Serialize + ?Sized>(what: &str, item: &T) -> Result<Self, serde_json::Error> {
        Json::of(item).map(|item| Self {
            what: what.to_owned(),
            item,
        })
    }
}

/// The synthesizer link, recorded by Core's speech side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Synth {
    /// A command as it was written to the host's pipe.
    Command(Json),
    /// An answer as it was read: a chunk's length and hash, never its
    /// audio; a mark; the end; a failure.
    Answer(Json),
}

/// An audio pass that wrote frames or found an underrun.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pass {
    /// The pass's number.
    pub n: u64,
    /// When it ran, on the run's clock.
    pub at: u64,
    /// The device's padding it read.
    pub padding: u64,
    /// The frames it wrote.
    pub frames: u64,
    /// A hash of the frames.
    pub hash: u64,
    /// Whether the padding read was 0 with sound waiting.
    pub underrun: bool,
    /// The inputs it decided on.
    pub inputs: Json,
}

/// A Core generation's start or end, in the guardian's log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GenerationLine {
    /// A generation started.
    Start {
        /// Its number.
        n: NonZeroU32,
        /// Core's process id.
        pid: NonZeroU32,
        /// Core's creation time, raw.
        created: u64,
    },
    /// A generation ended, and why.
    End {
        /// Its number.
        n: NonZeroU32,
        /// Why: a quit, a crash, a hang or a restart.
        why: String,
    },
}

/// The exit code of a process the guardian or Core learnt of, keyed by
/// its id and creation time, so that a reused id is never taken for it;
/// a read that failed is written as such.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitLine {
    /// Its process id.
    pub pid: NonZeroU32,
    /// Its creation time, raw.
    pub created: Got<u64>,
    /// Its exit code, raw.
    pub code: Got<u32>,
}

/// A value read from Windows, or the read's failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Got<T> {
    /// The value, raw.
    Read(T),
    /// The read failed, with the Windows error code it gave, when it gave
    /// one.
    Failed {
        /// The Win32 error code.
        os_error: Option<i32>,
    },
}

impl<T> Got<T> {
    /// What `read` gave.
    pub fn of(read: &std::io::Result<T>) -> Self
    where
        T: Copy,
    {
        match read {
            Ok(value) => Self::Read(*value),
            Err(error) => Self::Failed {
                os_error: error.raw_os_error(),
            },
        }
    }
}

#[cfg(test)]
mod tests;
