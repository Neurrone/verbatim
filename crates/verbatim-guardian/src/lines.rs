//! What the guardian records of its judging, for debugging: the facts of a
//! Core's end, and the four contents of its `guardian` lines. No replay runs its
//! judging, so nothing is held against them (Dickson, 2026-12-27). A run that does not
//! record keeps none of them, so there the guardian's text log explains an end.

use std::num::{NonZeroU32, NonZeroU64};

use serde::Serialize;
use verbatim_guardian_live::clock;
use verbatim_protocol::peer::end::CoreExit;
use verbatim_recording::line::{Recorded, placed};

use crate::logic::{Asked, Session, Then, Verdict};
use crate::run::Hung;

/// The facts a Core's end was judged by, and what follows: the content of
/// its `generation` line. The session and the count are in it because a
/// recording may begin after the lines that would tell them.
#[derive(Debug, Serialize)]
pub struct Judged {
    /// How it ended.
    pub ended: Ended,
    /// Whether a stop was asked, by whomever, and what was to follow it.
    pub asked: Asked,
    /// Whether the session might have been ending.
    pub session: Session,
    /// How many abnormal ends the breaker held with this one; none where it
    /// was not asked.
    pub counted: Option<usize>,
    /// What follows, unless a launch takes over.
    pub then: Then,
}

/// How a Core ended.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// Its process exited, by itself or by another program's hand.
    Exited(CoreExit),
    /// The guardian ended it as hung.
    Hung(Hung),
    /// The guardian ended it as a launch replaced it, before it had started.
    Replaced,
}

impl Ended {
    /// The exit it is judged as.
    pub const fn exit(self) -> CoreExit {
        match self {
            Self::Exited(exit) => exit,
            Self::Hung(_) | Self::Replaced => CoreExit::EndedByGuardian,
        }
    }
}

/// A `guardian` line's content.
#[derive(Debug)]
pub enum Observed {
    /// A read of the busy stamp found the turn the last one had.
    Turn(Turn),
    /// Windows told the guardian this.
    Windows(FromWindows),
    /// What became of another launch.
    Launch(OtherLaunch),
    /// Why the guardian leaves: once, after its loop.
    Leaves(Leaves),
}

impl Observed {
    /// The line's content, as its type writes it.
    ///
    /// # Errors
    ///
    /// It could not be written, which none of these is known to do.
    pub fn recorded(&self) -> Result<Recorded, serde_json::Error> {
        match self {
            Self::Turn(turn) => Recorded::of("turn", turn),
            Self::Windows(told) => Recorded::of("told", told),
            Self::Launch(launch) => Recorded::of("launch", launch),
            Self::Leaves(why) => Recorded::of("leaves", why),
        }
    }
}

/// A turn of Core's thread that two reads or more have seen.
#[derive(Debug, Serialize)]
pub struct Turn {
    /// Core's generation.
    n: NonZeroU32,
    /// When it began.
    since: Since,
    /// How many reads have seen it: 2, 3 or 4, the last the one Core is ended
    /// at, unless a debugger is attached to it.
    reads: u8,
}

impl Turn {
    /// The turn of generation `n` that `verdict`'s read saw again, if it did.
    pub fn seen_again(n: NonZeroU32, verdict: Verdict) -> Option<Self> {
        let (stamp, reads) = verdict.seen_again()?;
        let since = Since::of(stamp);
        Some(Self { n, since, reads })
    }
}

/// When a turn began.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Since {
    /// In microseconds on the run's clock.
    At(u64),
    /// Not on the run's clock: the busy stamp as it was read.
    Unplaced(NonZeroU64),
}

impl Since {
    /// The time of the busy stamp `stamp`, a reading of the performance counter.
    fn of(stamp: NonZeroU64) -> Self {
        i64::try_from(stamp.get())
            .ok()
            .and_then(|count| placed(count, clock::frequency(), clock::offset()))
            .map_or(Self::Unplaced(stamp), Self::At)
    }
}

/// What Windows told the guardian's window. The end of the session is not
/// among them: the guardian ends inside the window's procedure, and a
/// `stopped` line with no `leaves` before it means that.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FromWindows {
    /// The session may end.
    SessionMayEnd,
    /// The session's end was cancelled.
    SessionGoesOn,
    /// Restart Manager closes Verbatim.
    RestartManager,
    /// The system resumed from sleep, which starts the reads of a turn again.
    Resumed,
}

/// What became of a launch that asked to replace this Verbatim.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OtherLaunch {
    /// It was given this answer.
    Answered(Answer),
    /// It could not be given this answer.
    NotAnswered {
        /// The answer.
        answer: Answer,
        /// Why.
        error: String,
    },
    /// It connected and was let go with no answer, since its request did not come.
    LetGo(NoRequest),
    /// It was replacing Verbatim, and exited.
    Gone,
}

/// Why no request came of a launch that connected.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoRequest {
    /// It closed its end first.
    Closed,
    /// It wrote this byte, which asks for nothing.
    Unknown(u8),
    /// Its request could not be read, for this reason.
    Unread(String),
    /// It wrote nothing in time.
    OutOfTime,
    /// The guardian exited first.
    GuardianLeft,
}

/// The guardian's answer to a launch.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// It replaces this Verbatim.
    Replacing,
    /// It does not, for this reason.
    Declined(String),
}

/// Why the guardian leaves.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Leaves {
    /// A launch takes over.
    LaunchTakesOver,
    /// Core's end led to it, whose `generation` line says how.
    CoreEnded,
    /// Restart Manager asked while no Core ran.
    RestartManager,
    /// The next Core could not be started, with the error.
    CoreNotStarted(String),
    /// The count of Cores ran out.
    CoresRanOut,
    /// The guardian's loop failed, with the error.
    Failed(String),
}
