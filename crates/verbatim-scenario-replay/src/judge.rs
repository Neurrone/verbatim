//! What a replay finds that differs from its recording: misses, which fail
//! the scenario; departures from the recorded order or content, which are
//! listed; and notes, each where the replay of a thread stopped at its last
//! recorded line (`docs/design/replay-by-types.md`, "Where a thread's log
//! ends").
//!
//! A thread's cursor (`world::cursor`) judges what the replay makes against the
//! thread's next line: a miss where that is another ([`Judge::wrong`]), and a
//! note where the thread's log ends ([`Judge::ends`]). Content that a line holds
//! otherwise is a departure ([`Judge::differs`]).

use std::fmt::{self, Display};

use verbatim_recording::ids::{LogId, PipePlace};
use verbatim_recording::line::Over;
use verbatim_windows_calls::api::{Asked, Call};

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

/// That the replay of a thread stopped where its live run did: at its last
/// recorded line, or at the panic that ended its turn. It fails nothing: a
/// thread that ran to its loop's end has an `over` line there, which is no end
/// of its log.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// The log that ends there.
    pub log: LogId,
    /// What the replay asked for or made next.
    pub lack: Lack,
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
    /// A call.
    Call(Call),
    /// The registration of a sink so asked for.
    Registration(Asked),
    /// The answer of a call.
    Answer(Call),
    /// A read of the clock.
    Clock,
    /// The step of a due that had come.
    Due(u64),
    /// A hand-off of this content.
    HandOff(serde_json::Value),
    /// A message at this place on its pipe.
    Message(PipePlace),
    /// An utterance Core said, as its hand-off writes it.
    Said(serde_json::Value),
    /// A panic, by its message and where it was.
    Panic(Option<String>, Option<String>),
    /// The end of a reader of this kind, for this reason of its own, written
    /// as text since what it holds, such as an I/O error, cannot be compared.
    ReaderEnd(&'static str, String),
    /// The end of Core's loop.
    CoreEnd(Over),
}

impl Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Call(call) => write!(f, "{call:?}"),
            Self::Registration(asked) => write!(f, "a registration, {asked:?}"),
            Self::Answer(call) => write!(f, "the answer of {call:?}"),
            Self::Clock => f.write_str("a clock read"),
            Self::Due(due) => write!(f, "the step of a due at {due}"),
            Self::HandOff(content) => write!(f, "a hand-off, {content}"),
            Self::Message(at) => write!(
                f,
                "a message at place {} on {}'s pipe",
                at.place, at.pipe.child
            ),
            Self::Said(content) => write!(f, "Core said {content}"),
            Self::Panic(message, location) => write!(
                f,
                "a panic, {}, at {}",
                message.as_deref().unwrap_or("with no text"),
                location.as_deref().unwrap_or("no known place")
            ),
            Self::ReaderEnd(reader, why) => write!(f, "{reader} ended: {why}"),
            Self::CoreEnd(over) => write!(f, "Core's loop ended: {over:?}"),
        }
    }
}

impl Judge {
    /// Notes that a thread's replay of process `of` stopped where its live run
    /// did, before `lack`.
    pub fn ends(&mut self, of: &LogId, lack: Lack) {
        self.notes.push(Note { log: *of, lack });
    }

    /// Lists `what`, which the replay of process `of` made otherwise than its
    /// recording holds it.
    pub fn differs(&mut self, of: &LogId, what: impl Display) {
        self.departures.push(format!("departure {of}: {what}"));
    }

    /// Lists `what`, which the recording of `of` lacks, no recording of a sound
    /// process holds, or the replay cannot follow.
    pub fn wrong(&mut self, of: &LogId, what: impl Display) {
        self.misses.push(format!("miss {of}: {what}"));
    }
}
