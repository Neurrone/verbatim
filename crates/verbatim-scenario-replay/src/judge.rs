//! What a replay finds that differs from its recording: misses, which fail
//! the scenario; departures from the recorded order or content, which are
//! listed; and notes, each where the replay of a thread stopped at its last
//! recorded line (`docs/design/replay-by-types.md`, "Where a thread's log
//! ends").
//!
//! One function judges everything the replay makes that the recording lacks,
//! [`Judge::lacks`], by its thread's position in its own log. What the
//! recording holds otherwise ([`Judge::differs`]), and what it could never hold
//! ([`Judge::wrong`]), is listed wherever the thread is.

use std::fmt::{self, Display};

use verbatim_recording::ids::{LogId, PipePlace};
use verbatim_recording::line::{Kind, Typed};
use verbatim_windows_calls::api::{Asked, Call};

use crate::core::posted_from_outside;
use crate::recording::hand_of;

/// What the replay found so far, each one greppable line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Judge {
    /// Each call the recording does not answer, key decided otherwise, or
    /// callback with no registration: each fails the scenario.
    pub misses: Vec<String>,
    /// Each hand-off or message made otherwise than recorded.
    pub departures: Vec<String>,
    /// Each thing a thread's replay asked for or made past its last recorded
    /// line, where it stopped.
    pub notes: Vec<Note>,
}

/// That the replay of a thread stopped where its log does: at its last recorded
/// line, or at the panic that ended its turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// The log that ends there.
    pub log: LogId,
    /// What it stopped past.
    pub past: Past,
    /// What the replay asked for or made next.
    pub lack: Lack,
}

/// What a thread's replay stopped past, with a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Past {
    /// The thread's last line, in a process that ended cleanly
    /// ([`crate::recording::Process::quit`]) or not.
    LastLine {
        /// Whether it ended cleanly.
        clean: bool,
    },
    /// The panic that ended its turn, as the turn's own `panic` line says.
    Panic,
}

impl Note {
    /// Whether it fails a recording, whose logs run to their processes' ends:
    /// a process that ended cleanly had finished its threads' work, but for a
    /// call that the log holds with no answer, since a reader that quits ends
    /// its other threads in whatever call they are in, which reads from the
    /// log where the thread stopped (Claude, 2026-12-22). A process that
    /// crashed or was killed stopped its threads anywhere. A turn that
    /// panicked stopped at its panic, however its process ended: a reader that
    /// contains a worker's goes on, and may quit cleanly later.
    #[must_use]
    pub const fn fails(&self) -> bool {
        matches!(self.past, Past::LastLine { clean: true }) && !matches!(self.lack, Lack::Answer(_))
    }
}

/// Where a thread is in its log as its replay makes something the log lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Position {
    /// In a turn, or a callback inside a call, that others follow.
    WentOn,
    /// Before this line of its last turn's, which the replay has yet to use.
    Before(String),
    /// Past its last line, or the panic that ended its turn.
    Past(Past),
}

impl Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { log, lack, .. } = self;
        write!(
            f,
            "note {log}: a thread's replay stopped where its log does, before {lack}"
        )
    }
}

/// Something the replay made that its recording lacks.
#[derive(Clone, Debug, PartialEq)]
pub enum Lack {
    /// A call its turn holds none of.
    Call(Call),
    /// The registration of a sink so asked for, its turn holding none.
    Registration(Asked),
    /// The answer of a call that never returned.
    Answer(Call),
    /// A read of the clock.
    Clock,
    /// A hand-off of this content.
    HandOff(serde_json::Value),
    /// A message of Core's to a reader, at this place.
    ToReader(PipePlace),
    /// A message of a reader's to Core.
    ToCore,
    /// A hand-off to speech, as its content writes it.
    ToSpeech(serde_json::Value),
    /// An utterance Core said, as its hand-off writes it.
    Said(serde_json::Value),
    /// A panic, by its message and where it was.
    Panic(Option<String>, Option<String>),
    /// The end of a reader of this kind, for this reason of its own, written
    /// as text since what it holds, such as an I/O error, cannot be compared.
    ReaderEnd(&'static str, String),
}

impl Lack {
    /// What it is where its thread went on without it.
    #[must_use]
    pub const fn found(&self) -> As {
        match self {
            Self::Call(_)
            | Self::Registration(_)
            | Self::Answer(_)
            | Self::Clock
            | Self::Said(_)
            | Self::Panic(..) => As::Miss,
            Self::HandOff(_)
            | Self::ToReader(_)
            | Self::ToCore
            | Self::ToSpeech(_)
            | Self::ReaderEnd(..) => As::Departure,
        }
    }
}

impl Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Call(call) => write!(f, "{call:?}: none in its turn"),
            Self::Registration(asked) => {
                write!(f, "a registration, {asked:?}: none in its turn")
            }
            Self::Answer(call) => write!(f, "{call:?}: its recorded call never returned"),
            Self::Clock => f.write_str("a clock read its turn has no clock line for"),
            Self::HandOff(content) => write!(f, "{content} has no recorded send"),
            Self::ToReader(at) => write!(
                f,
                "a message at place {} on {} has no recorded send",
                at.place, at.pipe.child
            ),
            Self::ToCore => f.write_str("a message to Core with no recorded send"),
            Self::ToSpeech(content) => {
                write!(f, "a hand-off to speech, {content}, has no recorded send")
            }
            Self::Said(content) => write!(f, "Core said {content}"),
            Self::Panic(message, location) => write!(
                f,
                "a panic, {}, at {}",
                message.as_deref().unwrap_or("with no text"),
                location.as_deref().unwrap_or("no known place")
            ),
            Self::ReaderEnd(reader, why) => write!(f, "{reader} ended: {why}"),
        }
    }
}

/// What a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum As {
    /// It fails the scenario.
    Miss,
    /// It is listed.
    Departure,
}

/// What a line of a turn that was run again is, which the replay did not use:
/// the one `match` over every kind of line that says so. None is a line that no
/// replayed code makes.
#[must_use]
pub fn must_use(kind: &Kind) -> Option<As> {
    match kind {
        Kind::Take(_) | Kind::Delivered(_) | Kind::Unwritten(_) => Some(As::Miss),
        Kind::Typed(Typed(call)) if call.acts() => Some(As::Miss),
        // Posted on Core's own thread from outside its turns: by the log's
        // callback, a lost thread's notice, and an open pipe's drop. The
        // replay posts none of them, so it uses none of their lines.
        Kind::Send(_) if hand_of(kind).is_some_and(posted_from_outside) => None,
        Kind::Send(_) | Kind::Clock(_) | Kind::Refused(_) | Kind::Typed(_) | Kind::Call(_) => {
            Some(As::Departure)
        }
        // An answer goes with its call, and a key's record is held against
        // its own decision.
        Kind::Returned(_)
        | Kind::Answer(_)
        | Kind::Key(_)
        | Kind::Receive(_)
        | Kind::Process(_)
        | Kind::Thread(_)
        | Kind::Release(_)
        | Kind::Copy(_)
        | Kind::Panic(_)
        | Kind::Gap(_)
        | Kind::Stopped(_)
        | Kind::Cut(_)
        | Kind::End(_)
        | Kind::Checkpoint(_)
        // Speech's, audio's and the guardian's, none of whose threads is run
        // again.
        | Kind::Speech(_)
        | Kind::Synth(_)
        | Kind::Device(_)
        | Kind::Pass(_)
        | Kind::Generation(_)
        | Kind::Exit(_) => None,
    }
}

impl Judge {
    /// Judges `lack`, which the replay of process `of` made at `position` of its thread's log, and which the log lacks:
    /// a note past the thread's last line, and otherwise what it is
    /// ([`Lack::found`]).
    pub fn lacks(&mut self, of: &LogId, position: Position, lack: Lack) {
        let as_ = lack.found();
        match position {
            Position::WentOn => self.list(of, as_, lack),
            Position::Before(ahead) => self.list(
                of,
                as_,
                format_args!("{lack}, with a recorded line still ahead: {ahead}"),
            ),
            Position::Past(past) => self.notes.push(Note {
                log: *of,
                past,
                lack,
            }),
        }
    }

    /// Lists `what`, which the replay of process `of` made otherwise than its
    /// recording holds it.
    pub fn differs(&mut self, of: &LogId, what: impl Display) {
        self.departure(of, what);
    }

    /// Lists `what`, which no recording of a sound process `of` holds, or
    /// whose recorded line the replay cannot follow.
    pub fn wrong(&mut self, of: &LogId, what: impl Display) {
        self.miss(of, what);
    }

    fn list(&mut self, of: &LogId, as_: As, what: impl Display) {
        match as_ {
            As::Miss => self.miss(of, what),
            As::Departure => self.departure(of, what),
        }
    }

    fn miss(&mut self, of: &LogId, what: impl Display) {
        self.misses.push(format!("miss {of}: {what}"));
    }

    fn departure(&mut self, of: &LogId, what: impl Display) {
        self.departures.push(format!("departure {of}: {what}"));
    }
}
