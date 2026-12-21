//! What a replay finds that differs from its recording: misses, which fail
//! the scenario; departures from the recorded order or content, which are
//! listed; and what the recording lacks because its thread may have stopped
//! before it, which is excused, and listed with its reason
//! (`docs/design/replay-by-types.md`, "How a thread's last turn ended").
//!
//! One function judges everything the replay makes that the recording lacks,
//! [`Judge::lacks`], by how the turn ended and by what of it is still unused.
//! What the recording holds otherwise ([`Judge::differs`]), and what it could
//! never hold ([`Judge::wrong`]), no end of a turn's explains.

use std::fmt::Display;

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Typed};

use crate::recording::{TurnEnd, hand_of};

/// What the replay found so far, each one greppable line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Judge {
    /// Each call the recording does not answer, key decided otherwise, or
    /// callback with no registration: each fails the scenario.
    pub misses: Vec<String>,
    /// Each hand-off or message made otherwise than recorded.
    pub departures: Vec<String>,
    /// What the replay did past the last line of a turn that may have
    /// stopped there, which the recording cannot hold.
    pub excused: Vec<String>,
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
/// the one `match` over every kind of line. None is a line that no replayed
/// code makes.
#[must_use]
pub fn must_use(kind: &Kind) -> Option<As> {
    match kind {
        Kind::Take(_) | Kind::Delivered(_) | Kind::Unwritten(_) => Some(As::Miss),
        Kind::Typed(Typed(call)) if call.deed() => Some(As::Miss),
        // Posted on Core's own thread from outside its turns: by the log's
        // callback, a lost thread's notice, and an open pipe's drop.
        Kind::Send(_) if posted_from_outside(kind) => None,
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

/// Whether the hand-off `kind` holds is one that Core's own thread may post
/// from outside its turns.
fn posted_from_outside(kind: &Kind) -> bool {
    let outside = ["{\"ErrorLogged\"", "{\"ReleaseHeldKeys\"", "{\"Strayed\""];
    hand_of(kind).is_some_and(|text| outside.iter().any(|item| text.starts_with(item)))
}

impl Judge {
    /// Judges `what`, which the replay of process `of` made in a turn that
    /// ended as `end`, and which the recording lacks. It is excused only where
    /// the turn may have stopped before it, and only where the turn holds no
    /// line, `unused`, that the replay has yet to use: such a line proves
    /// that the live thread went on without it.
    pub fn lacks(
        &mut self,
        of: &LogId,
        (end, unused): (TurnEnd, Option<&str>),
        as_: As,
        what: impl Display,
    ) {
        let stopped = match (end, unused) {
            (TurnEnd::Finished, _) => {
                return self.list(of, as_, what);
            }
            (TurnEnd::Open { .. } | TurnEnd::Panicked { .. }, Some(unused)) => {
                return self.list(
                    of,
                    as_,
                    format_args!("{what}, with a recorded line still ahead: {unused}"),
                );
            }
            (TurnEnd::Open { in_call: None }, None) => "its thread's last line",
            (TurnEnd::Open { in_call: Some(_) }, None) => "a call its thread never left",
            (TurnEnd::Panicked { .. }, None) => "its thread's panic",
        };
        self.excused
            .push(format!("excused {of}, past {stopped}: {what}"));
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
