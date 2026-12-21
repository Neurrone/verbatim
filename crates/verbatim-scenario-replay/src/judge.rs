//! What a replay finds that differs from its recording: misses, which fail
//! the scenario; departures from the recorded order or content, which are
//! listed; and what the recording lacks because its thread may have stopped
//! before it, which is excused, and listed with its reason
//! (`docs/design/replay-by-types.md`, "How a thread's last turn ended").
//!
//! One function judges everything the replay makes that the recording lacks,
//! [`Judge::lacks`], by how the turn ended and by what of it comes later.
//! What the recording holds otherwise ([`Judge::differs`]), and what it could
//! never hold ([`Judge::wrong`]), no end of a turn's explains.

use std::fmt::{self, Display};

use verbatim_recording::ids::{LogId, PipePlace};
use verbatim_recording::line::{Kind, Typed};
use verbatim_windows_calls::api::Call;

use crate::core::posted_from_outside;
use crate::recording::{Role, TurnEnd, hand_of};

/// What the replay found so far, each one greppable line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Judge {
    /// Each call the recording does not answer, key decided otherwise, or
    /// callback with no registration: each fails the scenario.
    pub misses: Vec<String>,
    /// Each hand-off or message made otherwise than recorded.
    pub departures: Vec<String>,
    /// What the replay did past the last line of a turn that may have
    /// stopped there, which the recording cannot hold.
    pub excused: Vec<Excuse>,
}

/// Something the replay made that its recording lacks, excused, since the
/// live thread may have stopped before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Excuse {
    /// The log that lacks it.
    pub log: LogId,
    /// What its thread is to the replay.
    pub role: Role,
    /// What it came past.
    pub past: Past,
    /// What was lacking.
    pub lack: Lack,
}

/// How a turn ended that may have stopped before what the replay did there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Past {
    /// At any point past its thread's last line.
    LastLine,
    /// Inside a call that never returned.
    Call,
    /// At its thread's panic.
    Panic,
}

impl Display for Excuse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            log, past, lack, ..
        } = self;
        let past = match past {
            Past::LastLine => "its thread's last line",
            Past::Call => "a call its thread never left",
            Past::Panic => "its thread's panic",
        };
        write!(f, "excused {log}, past {past}: {lack}")
    }
}

/// Something the replay made that its recording lacks.
#[derive(Clone, Debug, PartialEq)]
pub enum Lack {
    /// A call its turn holds none of.
    Call(Call),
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
    /// What it is where nothing excuses it.
    #[must_use]
    pub const fn found(&self) -> As {
        match self {
            Self::Call(_) | Self::Answer(_) | Self::Clock | Self::Said(_) | Self::Panic(..) => {
                As::Miss
            }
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
/// replayed code makes. What a line proves is asked apart
/// ([`crate::proof`]).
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
    /// Judges `lack`, which the replay of process `of` made in a turn of a
    /// thread of `role`'s that ended as `end`, and which the recording lacks. It is excused only where
    /// the turn may have stopped before it, and only where the turn holds no
    /// line past it, `later`: such a line proves that the live thread went on
    /// without it.
    pub fn lacks(
        &mut self,
        of: &LogId,
        role: Role,
        (end, later): (TurnEnd, Option<&str>),
        lack: Lack,
    ) {
        let as_ = lack.found();
        let past = match (end, later) {
            (TurnEnd::Finished, _) => {
                return self.list(of, as_, lack);
            }
            (TurnEnd::Open { .. } | TurnEnd::Panicked { .. }, Some(later)) => {
                return self.list(
                    of,
                    as_,
                    format_args!("{lack}, with a recorded line still ahead: {later}"),
                );
            }
            (TurnEnd::Open { in_call: None }, None) => Past::LastLine,
            (TurnEnd::Open { in_call: Some(_) }, None) => Past::Call,
            (TurnEnd::Panicked { .. }, None) => Past::Panic,
        };
        self.excused.push(Excuse {
            log: *of,
            role,
            past,
            lack,
        });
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
