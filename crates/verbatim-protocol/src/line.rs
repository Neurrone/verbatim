//! The lines of a recording (`docs/design/recording.md`, section 6.2): one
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
//! numbers before its own (section 8.2).
//!
//! Every kind is decoded straight from the text, never through a buffered
//! value such as `serde_json::Value`, since a buffered string refuses the
//! unpaired surrogates a [`Utf16`] may hold; so no kind's content is an
//! internally tagged, untagged or flattened enum, and a hand-off's item is
//! kept as its JSON text ([`Json`]).

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::value::RawValue;

use crate::ids::{LogId, ObjectId, PipePlace, ThreadNo};
use crate::raw::Raw;
use crate::utf16::Utf16;

/// The format's version, which the header carries. A change to any line
/// kind changes it and ships a one-way converter (section 6.4).
pub const VERSION: u32 = 4;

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
    /// time t is at t minus it in the video (section 7.5).
    pub video: VideoStart,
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
/// finalizing of the log after the process ended (section 7.3).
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
    /// A step of a reducer's own timer, written by the stepping thread
    /// before it steps (section 3.5).
    Due(Due),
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
    /// decision read (section 3.4).
    Key(KeyRecord),
    /// An utterance's start, mark, end or cut, as the speech side reports
    /// it (section 3.6).
    Speech(Recorded),
    /// The synthesizer link: a command as written, or an answer as read.
    Synth(Synth),
    /// The audio device: an open with its format, or a device event.
    Device(Recorded),
    /// An audio pass that wrote frames or found an underrun.
    Pass(Pass),
    /// The guardian's: a Core generation's start or end (section 6.2).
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
    /// A counted call the worker's gate refused, since its worker was
    /// abandoned, written in place of the call (`docs/design/recording.md`,
    /// "The call gate and the call counts").
    Refused(Refused),
}

/// A typed API's call, before it is made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Typed(pub crate::api::Call);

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
    pub callback: crate::api::Callback,
}

/// A new reference to an object, with its own id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Copied {
    /// The new reference's id.
    pub object: ObjectId,
    /// The id of the reference it was cloned from.
    pub of: ObjectId,
}

/// A process's start, its files' bytes as `C`: their hash in its line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessStart<C = crate::blob::Hash> {
    /// Its process id, which the guardian's log's name does not hold.
    pub pid: NonZeroU32,
    /// Its image's path.
    pub image: Utf16,
    /// Its creation time, raw, as `GetProcessTimes` gives it of the
    /// process itself: with the process id in the log's name, what the
    /// recording process checks to know the process has ended, since
    /// Windows reuses a process id (section 7.3).
    pub created: u64,
    /// What it read of its surroundings at its start.
    pub start: crate::start::Start<C>,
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

/// A reference released.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// The object.
    pub object: ObjectId,
}

/// A hand-off's item as the JSON text its own `Serialize` wrote, kept as
/// text so that a [`Utf16`] in it, with its unpaired surrogates, is written
/// and read back as it was, which a `serde_json::Value` refuses.
///
/// `serde_json` writes a float that is not finite as `null`, so an item's
/// type holds a float that can be NaN or infinite as [`crate::raw::F64Bits`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Json(Box<RawValue>);

impl Json {
    /// `item`, written by its own `Serialize`.
    ///
    /// # Errors
    ///
    /// Its `Serialize` failed, such as a map whose keys are not strings.
    pub fn of<T: Serialize + ?Sized>(item: &T) -> Result<Self, serde_json::Error> {
        serde_json::value::to_raw_value(item).map(Self)
    }

    /// The JSON text `bytes`, such as a pipe message's frame body, checked
    /// as JSON but kept as it is.
    ///
    /// # Errors
    ///
    /// The bytes are not JSON.
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes).map(Self)
    }

    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        self.0.get()
    }
}

impl PartialEq for Json {
    fn eq(&self, other: &Self) -> bool {
        self.text() == other.text()
    }
}

/// A hand-off given, or a pipe message about to be written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sent {
    /// An item handed to another thread of the process; its line number is
    /// its stamp (section 3.3).
    Hand(Json),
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
    /// order of a process's start rules out (section 3.10).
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

/// A step of a reducer's own timer: Core's `Input::Time` stepped because
/// its due has passed, or a reader's due step, so that a due step with no
/// effects is told from a wake that stepped nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Due {}

/// A counted call the gate refused: its worker was abandoned, so the call
/// was not made. The replay's gate answers "abandoned" exactly where its
/// turn holds one next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refused {}

/// A panic, written in the panic hook on the panicking thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panic {
    /// The panic's message.
    pub message: String,
    /// Where it panicked.
    pub location: String,
    /// Its backtrace.
    pub backtrace: Backtrace,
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
    /// A line named a blob whose store file is missing or not whole
    /// (section 6.6): that line and every one after it, cut off.
    Unstored(crate::blob::Hash),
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
/// holds it (section 7.3).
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

/// A key the keyboard hook received (section 3.4): its raw
/// `KBDLLHOOKSTRUCT`, the key number it minted, its decision and the
/// shared facts the decision read, written by Core's shell as it drains
/// the hook's own ring.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyRecord {
    /// The key number the hook minted, none for a transition no machine
    /// decided.
    pub seq: Option<u64>,
    /// When it arrived at the hook, on the run's clock.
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

/// The synthesizer link, recorded by Core's speech side (section 3.6).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Synth {
    /// A command as it was written to the host's pipe.
    Command(Json),
    /// An answer as it was read: a chunk's length and hash, never its
    /// audio; a mark; the end; a failure.
    Answer(Json),
}

/// An audio pass that wrote frames or found an underrun (section 3.6).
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

impl Kind {
    /// The kind's full name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Process(_) => "process",
            Self::Thread(_) => "thread",
            Self::Call(_) => "call",
            Self::Answer(_) => "answer",
            Self::Release(_) => "release",
            Self::Send(_) => "send",
            Self::Take(_) => "take",
            Self::Receive(_) => "receive",
            Self::Clock(_) => "clock",
            Self::Due(_) => "due",
            Self::Panic(_) => "panic",
            Self::Gap(_) => "gap",
            Self::Stopped(_) => "stopped",
            Self::Cut(_) => "cut",
            Self::End(_) => "end",
            Self::Key(_) => "key",
            Self::Speech(_) => "speech",
            Self::Synth(_) => "synth",
            Self::Device(_) => "device",
            Self::Pass(_) => "pass",
            Self::Generation(_) => "generation",
            Self::Exit(_) => "exit",
            Self::Typed(_) => "typed",
            Self::Returned(_) => "returned",
            Self::Copy(_) => "copy",
            Self::Delivered(_) => "delivered",
            Self::Refused(_) => "refused",
        }
    }

    /// The kind's key in its line: short, since every line names one
    /// (`docs/design/recording.md`, section 6.5); the kind keeps its full
    /// name, [`Kind::name`], in the code and in a sealed recording.
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self {
            Self::Process(_) => "pr",
            Self::Thread(_) => "th",
            Self::Call(_) => "call",
            Self::Answer(_) => "answer",
            Self::Release(_) => "rl",
            Self::Send(_) => "sd",
            Self::Take(_) => "tk",
            Self::Receive(_) => "rc",
            Self::Clock(_) => "ck",
            Self::Due(_) => "du",
            Self::Panic(_) => "pn",
            Self::Gap(_) => "gp",
            Self::Stopped(_) => "st",
            Self::Cut(_) => "ct",
            Self::End(_) => "en",
            Self::Key(_) => "ky",
            Self::Speech(_) => "sp",
            Self::Synth(_) => "sy",
            Self::Device(_) => "dv",
            Self::Pass(_) => "ps",
            Self::Generation(_) => "gn",
            Self::Exit(_) => "ex",
            Self::Typed(_) => "c",
            Self::Returned(_) => "a",
            Self::Copy(_) => "cp",
            Self::Delivered(_) => "cb",
            Self::Refused(_) => "rf",
        }
    }

    /// The kind's content as JSON.
    ///
    /// # Errors
    ///
    /// `serde_json` refused a value in it. No kind holds such a value: a
    /// float is written as its bits, a string from outside as its code
    /// units and a hand-off's item as the text it was given as, so this
    /// names a defect in a kind's `Serialize`.
    pub fn content(&self) -> Result<String, serde_json::Error> {
        match self {
            Self::Process(content) => serde_json::to_string(content),
            Self::Thread(content) => serde_json::to_string(content),
            Self::Call(content) => serde_json::to_string(content),
            Self::Answer(content) => serde_json::to_string(content),
            Self::Release(content) => serde_json::to_string(content),
            Self::Send(content) => serde_json::to_string(content),
            Self::Take(content) => serde_json::to_string(content),
            Self::Receive(content) => serde_json::to_string(content),
            Self::Clock(content) => serde_json::to_string(content),
            Self::Due(content) => serde_json::to_string(content),
            Self::Panic(content) => serde_json::to_string(content),
            Self::Gap(content) => serde_json::to_string(content),
            Self::Stopped(content) => serde_json::to_string(content),
            Self::Cut(content) => serde_json::to_string(content),
            Self::End(content) => serde_json::to_string(content),
            Self::Key(content) => serde_json::to_string(content),
            Self::Speech(content) | Self::Device(content) => serde_json::to_string(content),
            Self::Synth(content) => serde_json::to_string(content),
            Self::Pass(content) => serde_json::to_string(content),
            Self::Generation(content) => serde_json::to_string(content),
            Self::Exit(content) => serde_json::to_string(content),
            Self::Typed(content) => serde_json::to_string(content),
            Self::Returned(content) => serde_json::to_string(content),
            Self::Copy(content) => serde_json::to_string(content),
            Self::Delivered(content) => serde_json::to_string(content),
            Self::Refused(content) => serde_json::to_string(content),
        }
    }
}

/// A line's text, newline included, from its envelope and its kind's
/// `name` and `content`: the one function every writer uses, so a log and
/// a sealed recording write lines alike.
#[must_use]
pub fn assemble(p: LogId, th: Origin, t: u64, key: &str, content: &str) -> String {
    let th = match th {
        Origin::Thread(number) => number.0.to_string(),
        Origin::Finalizer => "\"finalizer\"".to_owned(),
    };
    format!("{{\"p\":\"{p}\",\"h\":{th},\"t\":{t},\"{key}\":{content}}}\n")
}

impl Line {
    /// The line's text, newline included.
    ///
    /// # Errors
    ///
    /// Its content cannot be written as JSON.
    pub fn text(&self) -> Result<String, serde_json::Error> {
        Ok(assemble(
            self.p,
            self.th,
            self.t,
            self.kind.key(),
            &self.kind.content()?,
        ))
    }
}

/// The key a line writes for the kind whose full name is `name`
/// ([`Kind::name`], [`Kind::key`]); none for a name no kind has.
#[must_use]
pub fn key_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "process" => "pr",
        "thread" => "th",
        "call" => "call",
        "answer" => "answer",
        "release" => "rl",
        "send" => "sd",
        "take" => "tk",
        "receive" => "rc",
        "clock" => "ck",
        "due" => "du",
        "panic" => "pn",
        "gap" => "gp",
        "stopped" => "st",
        "cut" => "ct",
        "end" => "en",
        "key" => "ky",
        "speech" => "sp",
        "synth" => "sy",
        "device" => "dv",
        "pass" => "ps",
        "generation" => "gn",
        "exit" => "ex",
        "typed" => "c",
        "returned" => "a",
        "copy" => "cp",
        "delivered" => "cb",
        "refused" => "rf",
        _ => return None,
    })
}

/// The header's text, newline included.
///
/// # Errors
///
/// It cannot be written as JSON.
pub fn header_text(header: &Header) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(&HeaderLine {
        header: header.clone(),
    })?;
    text.push('\n');
    Ok(text)
}

/// `th` as it is written: a thread's number, or `"finalizer"`.
#[derive(Deserialize)]
#[serde(untagged)]
enum OriginText {
    /// A thread's number.
    Thread(NonZeroU32),
    /// The finalizing's name.
    Name(String),
}

impl<'de> Deserialize<'de> for Line {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(LineVisitor)
    }
}

/// Reads a line's envelope and its one kind.
struct LineVisitor;

impl<'de> Visitor<'de> for LineVisitor {
    type Value = Line;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a recording's line")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Line, A::Error> {
        let mut p = None;
        let mut th = None;
        let mut t = None;
        let mut kind = None;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "p" => set(&mut p, map.next_value()?, "p")?,
                "h" => {
                    let origin = match map.next_value::<OriginText>()? {
                        OriginText::Thread(number) => Origin::Thread(ThreadNo(number)),
                        OriginText::Name(name) if name == "finalizer" => Origin::Finalizer,
                        OriginText::Name(name) => {
                            return Err(de::Error::custom(format!(
                                "`h` is {name:?}, neither a thread's number nor \"finalizer\""
                            )));
                        }
                    };
                    set(&mut th, origin, "h")?;
                }
                "t" => set(&mut t, map.next_value()?, "t")?,
                name => {
                    let read = read_kind(name, &mut map)?;
                    set(&mut kind, read, "a kind")?;
                }
            }
        }
        Ok(Line {
            p: p.ok_or_else(|| de::Error::missing_field("p"))?,
            th: th.ok_or_else(|| de::Error::missing_field("h"))?,
            t: t.ok_or_else(|| de::Error::missing_field("t"))?,
            kind: kind.ok_or_else(|| de::Error::custom("a line names no kind"))?,
        })
    }
}

/// Fills `slot` with `value` once; a second time is an error.
fn set<T, E: de::Error>(slot: &mut Option<T>, value: T, what: &str) -> Result<(), E> {
    if slot.replace(value).is_some() {
        return Err(E::custom(format!("a line holds {what} twice")));
    }
    Ok(())
}

/// The kind `name` names, read from the map's next value.
fn read_kind<'de, A: MapAccess<'de>>(name: &str, map: &mut A) -> Result<Kind, A::Error> {
    Ok(match name {
        "pr" => Kind::Process(map.next_value()?),
        "th" => Kind::Thread(map.next_value()?),
        "call" => Kind::Call(map.next_value()?),
        "answer" => Kind::Answer(map.next_value()?),
        "rl" => Kind::Release(map.next_value()?),
        "sd" => Kind::Send(map.next_value()?),
        "tk" => Kind::Take(map.next_value()?),
        "rc" => Kind::Receive(map.next_value()?),
        "ck" => Kind::Clock(map.next_value()?),
        "du" => Kind::Due(map.next_value()?),
        "pn" => Kind::Panic(map.next_value()?),
        "gp" => Kind::Gap(map.next_value()?),
        "st" => Kind::Stopped(map.next_value()?),
        "ct" => Kind::Cut(map.next_value()?),
        "en" => Kind::End(map.next_value()?),
        "ky" => Kind::Key(map.next_value()?),
        "sp" => Kind::Speech(map.next_value()?),
        "sy" => Kind::Synth(map.next_value()?),
        "dv" => Kind::Device(map.next_value()?),
        "ps" => Kind::Pass(map.next_value()?),
        "gn" => Kind::Generation(map.next_value()?),
        "ex" => Kind::Exit(map.next_value()?),
        "c" => Kind::Typed(map.next_value()?),
        "a" => Kind::Returned(map.next_value()?),
        "cp" => Kind::Copy(map.next_value()?),
        "cb" => Kind::Delivered(map.next_value()?),
        "rf" => Kind::Refused(map.next_value()?),
        unknown => {
            return Err(de::Error::custom(format!(
                "{unknown:?} is no line kind of format version {VERSION}"
            )));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{Dir, PipeId, ReaderRole};

    fn core() -> LogId {
        "core-100-1".parse().unwrap()
    }

    fn thread(n: u32) -> Origin {
        Origin::Thread(ThreadNo(NonZeroU32::new(n).unwrap()))
    }

    fn json<T: Serialize>(item: &T) -> Json {
        Json::of(item).unwrap()
    }

    /// A hand-off's item holding a string from outside with an unpaired
    /// surrogate is written as its own escape and read back as it was.
    #[test]
    fn a_hand_off_item_keeps_an_unpaired_surrogate() {
        let item = (7_u32, Utf16::new(vec![0x41, 0xD800]));
        let line = Line {
            p: core(),
            th: thread(1),
            t: 1,
            kind: Kind::Send(Sent::Hand(json(&item))),
        };
        let text = line.text().unwrap();
        assert!(text.contains(r#"[7,"A\uD800"]"#), "{text}");
        let read: Line = serde_json::from_str(&text).unwrap();
        assert_eq!(read, line);
        let Kind::Send(Sent::Hand(back)) = read.kind else {
            panic!("{read:?}");
        };
        let back: (u32, Utf16) = serde_json::from_str(back.text()).unwrap();
        assert_eq!(back, item);
    }

    #[test]
    fn an_exit_is_a_code_or_unknown_and_nothing_else() {
        for text in [
            r#"{"p":"core-100-1","h":"finalizer","t":5,"en":{"exit":"none"}}"#,
            r#"{"p":"core-100-1","h":"finalizer","t":5,"en":{"exit":4294967296}}"#,
            r#"{"p":"core-100-1","h":"finalizer","t":5,"en":{"exit":-1}}"#,
        ] {
            assert!(serde_json::from_str::<Line>(text).is_err(), "{text}");
        }
    }

    /// Every kind, written and read back equal.
    #[test]
    fn every_kind_reads_back_as_written() {
        let pipe = PipePlace {
            pipe: PipeId {
                child: LogId::Reader {
                    role: ReaderRole::Outpost,
                    pid: NonZeroU32::new(7).unwrap(),
                    generation: NonZeroU32::new(1).unwrap(),
                    peer: std::num::NonZeroU64::new(2).unwrap(),
                },
                dir: Dir::ToChild,
            },
            place: NonZeroU32::new(3).unwrap(),
        };
        let kinds = vec![
            Kind::Process(ProcessStart {
                pid: NonZeroU32::new(812).unwrap(),
                image: Utf16::from(r"C:\v\core.exe"),
                created: 133_800_000_000_000_000,
                start: crate::start::Start::Unreplayed,
            }),
            Kind::Thread(ThreadStart {
                name: Some("core".to_owned()),
                role: ThreadRole::Named("reducer".to_owned()),
                apartment: Apartment::Sta,
            }),
            Kind::Thread(ThreadStart {
                name: None,
                role: ThreadRole::Unnamed,
                apartment: Apartment::None,
            }),
            Kind::Call(Call {
                kind: "IUIAutomationElement::GetCurrentPropertyValue".to_owned(),
                args: vec![Raw::Object("o1.1".parse().unwrap()), Raw::Int(30005)],
            }),
            Kind::Answer(Answer {
                call: NonZeroU64::new(4).unwrap(),
                result: Raw::Hresult(-2_147_220_991),
            }),
            Kind::Release(Release {
                object: "o1.1".parse().unwrap(),
            }),
            Kind::Send(Sent::Hand(json(&serde_json::json!({"focus": [1, "a"]})))),
            Kind::Send(Sent::Pipe(pipe)),
            Kind::Take(Take::Line(NonZeroU64::new(9).unwrap())),
            Kind::Take(Take::Key {
                seq: 12,
                place: 1,
                item: json(&serde_json::json!("down")),
            }),
            Kind::Take(Take::Pass {
                n: 3,
                item: json(&serde_json::json!(null)),
            }),
            Kind::Receive(Receive {
                at: pipe,
                item: json(&serde_json::json!({"ask": 1})),
            }),
            Kind::Clock(Clock { us: 99 }),
            Kind::Due(Due {}),
            Kind::Refused(Refused {}),
            Kind::Panic(Panic {
                message: "boom".to_owned(),
                location: "a.rs:1:1".to_owned(),
                backtrace: Backtrace::NotCaptured,
            }),
            Kind::Gap(Gap {
                lost: NonZeroU64::new(2).unwrap(),
            }),
            Kind::Stopped(Stopped { why: StopWhy::Quit }),
            Kind::Cut(Cut::Torn(NonZeroU64::new(5).unwrap())),
            Kind::Cut(Cut::Unstored(crate::blob::Hash::new([7; 32]))),
            Kind::End(End {
                exit: Exit::Code(0xC000_0005),
            }),
            Kind::End(End {
                exit: Exit::Unknown,
            }),
            Kind::Key(KeyRecord {
                seq: Some(4),
                arrived: 10,
                vk: 0x41,
                scan: 30,
                flags: 0x10,
                time: 99,
                extra: 0,
                decision: json(&serde_json::json!("pass")),
                read: json(&serde_json::json!({"composing": false})),
            }),
            Kind::Speech(Recorded {
                what: "start".to_owned(),
                item: json(&serde_json::json!({"utterance": 3})),
            }),
            Kind::Device(Recorded {
                what: "open".to_owned(),
                item: json(&serde_json::json!({"rate": 48000})),
            }),
            Kind::Synth(Synth::Command(json(&serde_json::json!({"say": "a"})))),
            Kind::Synth(Synth::Answer(json(&serde_json::json!({"samples": 480})))),
            Kind::Pass(Pass {
                n: 7,
                at: 11,
                padding: 0,
                frames: 480,
                hash: 0xABCD,
                underrun: true,
                inputs: json(&serde_json::json!([])),
            }),
            Kind::Generation(GenerationLine::Start {
                n: NonZeroU32::new(1).unwrap(),
                pid: NonZeroU32::new(812).unwrap(),
                created: 5,
            }),
            Kind::Generation(GenerationLine::End {
                n: NonZeroU32::new(1).unwrap(),
                why: "quit".to_owned(),
            }),
            Kind::Exit(ExitLine {
                pid: NonZeroU32::new(812).unwrap(),
                created: Got::Read(5),
                code: Got::Read(0),
            }),
            Kind::Exit(ExitLine {
                pid: NonZeroU32::new(812).unwrap(),
                created: Got::Read(5),
                code: Got::Failed { os_error: Some(6) },
            }),
        ];
        for kind in kinds {
            assert_eq!(key_of(kind.name()), Some(kind.key()), "{kind:?}");
            let line = Line {
                p: core(),
                th: thread(2),
                t: 1_765_300_000_000_000,
                kind,
            };
            let text = line.text().unwrap();
            assert!(text.ends_with('\n'), "{text}");
            let read: Line = serde_json::from_str(&text).unwrap();
            assert_eq!(read, line, "{text}");
        }
    }

    #[test]
    fn a_line_is_written_with_its_envelope_first() {
        let line = Line {
            p: core(),
            th: Origin::Finalizer,
            t: 5,
            kind: Kind::End(End {
                exit: Exit::Code(1),
            }),
        };
        assert_eq!(
            line.text().unwrap(),
            "{\"p\":\"core-100-1\",\"h\":\"finalizer\",\"t\":5,\"en\":{\"exit\":1}}\n"
        );
    }

    #[test]
    fn a_line_with_two_kinds_or_none_is_refused() {
        for text in [
            r#"{"p":"core-100-1","h":1,"t":5,"en":{"exit":1},"ck":{"us":1}}"#,
            r#"{"p":"core-100-1","h":1,"t":5}"#,
            r#"{"p":"core-100-1","h":"main","t":5,"en":{"exit":1}}"#,
            r#"{"p":"core-100-1","h":1,"t":5,"wave":{}}"#,
            r#"{"p":"core-100-1","h":1,"t":5,"en":{"exit":1,"extra":2}}"#,
        ] {
            assert!(serde_json::from_str::<Line>(text).is_err(), "{text}");
        }
    }
}
