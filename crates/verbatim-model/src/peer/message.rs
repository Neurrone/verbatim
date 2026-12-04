//! The messages between Core and its peers: three Core sends and one a peer
//! sends (`docs/design/rewrite/design.md`, "Messages").

use std::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};

use super::batch::{Batch, Malformed, Results};
use super::ids::{Id, Minted, NamesPlaces};
use super::position::Position;
use super::tell::Tell;
use crate::{Pid, UtteranceId};

/// A time on the run's shared clock, in microseconds.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Time(pub u64);

/// Core's number for a request, never used twice in a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RequestNumber(pub NonZeroU64);

/// An item's number within its standing request, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemSeq(pub NonZeroU32);

/// What Core sends a peer.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum ToPeer {
    /// A request.
    Ask(Ask),
    /// Requests Core no longer awaits.
    Cancel(Cancel),
    /// The held view alone, once Core has stepped a reader's whole window.
    Ack(HeldView),
}

/// A request.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// Its number.
    pub number: RequestNumber,
    /// Core's own bound; a peer never times out a request.
    pub due: Bound,
    /// What Core's records name of this peer's as the request is sent.
    pub held: HeldView,
    /// What is asked.
    pub ask: Asked,
}

/// How long Core awaits a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bound {
    /// Until this time.
    At(Time),
    /// Until its answer, Core's cancel or the peer's end.
    Open,
}

/// What a request asks.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Asked {
    /// Steps from the shared list, of any reader.
    Batch(Batch),
    /// Run a process in this role, of the supervisor.
    Serve(Role),
    /// Report what becomes of every utterance, of the speech process.
    Listen,
}

/// The role of a process the supervisor runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// The focus listener.
    Listener,
    /// The outpost of one application.
    Outpost(Pid),
}

/// Requests Core no longer awaits, a batch's naming every standing request
/// opened inside it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Cancel {
    /// Each, with its reason.
    pub cancelled: Vec<(RequestNumber, CancelReason)>,
    /// What Core's records name of this peer's.
    pub held: HeldView,
}

/// Why Core no longer awaits a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CancelReason {
    /// The foreground left its window: the reader abandons the worker.
    ForegroundStop,
    /// Any other reason, which abandons none.
    Withdrawn,
}

/// The ids of one reader's that Core's records name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldView {
    /// How far Core had stepped the reader's messages.
    pub handled: Handled,
    /// The ids.
    pub ids: Vec<Id>,
}

impl HeldView {
    /// Whether the reader keeps `id`, which it sent at `sent`: it releases
    /// one only when Core had stepped the message that brought it and names
    /// it nowhere.
    #[must_use]
    pub fn keeps(&self, id: Id, sent: Position) -> bool {
        match self.handled {
            Handled::NoneYet => true,
            Handled::Through(handled) => sent > handled || self.ids.contains(&id),
        }
    }
}

/// How far Core had stepped a reader's messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Handled {
    /// Core had stepped none.
    NoneYet,
    /// Every one up to this position.
    Through(Position),
}

/// What a peer sends Core.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// The request it answers.
    pub number: RequestNumber,
    /// Its part.
    pub part: Part,
}

/// A part of a request's answer.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Part {
    /// An item of a standing request.
    Item {
        /// Its number.
        seq: ItemSeq,
        /// The item.
        item: Item,
    },
    /// The request's one ending.
    Final(Outcome),
}

/// How a request ended.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    /// Its result.
    Result(Results),
    /// The peer does not do what it asks.
    Refused(Refusal),
    /// What it names is gone.
    NotThere,
    /// The application did not respond.
    NotResponding,
    /// It ended with no answer.
    Ended(EndReason),
}

/// Why a request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// The peer does not serve such a request.
    Unsupported,
    /// A message of the request's did not parse.
    Malformed,
}

/// Why a request ended with no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndReason {
    /// Its peer ended.
    PeerEnded,
    /// The process a `Serve` asked for has ended.
    ProcessExited,
    /// What a follow follows is gone, or could not be followed.
    FollowEnded,
    /// Core aborted the read, for this cause.
    Aborted(AbortedBy),
}

/// What aborts the front entry's read: a condition over Core's state, judged
/// when a stage asks and after every step while it waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AbortedBy {
    /// A queued command.
    Command,
    /// A queued focus.
    Focus,
    /// The foreground having left the window the request names.
    ForegroundLeft,
}

/// A process. Windows gives an ended one's id to a later one, which its
/// creation time tells apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessKey {
    /// Its id.
    pub pid: Pid,
    /// When Windows says it was created, in Windows' own count; `None` for
    /// one that Windows lets no one open, whose exit is never told.
    pub created: Option<u64>,
}

/// An item of a standing request.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Item {
    /// Of a follow: an event.
    Event(Box<Tell>),
    /// Of the desktop's follow: a process, before the first event naming
    /// it.
    Process {
        /// The process.
        process: ProcessKey,
        /// Its executable's name, such as `explorer`.
        identity: String,
    },
    /// Of the desktop's follow: a process exited, told before any item of a
    /// later one with its id.
    ProcessExited {
        /// The process.
        pid: Pid,
    },
    /// Of a `Serve`: the process started.
    Started {
        /// The process.
        pid: Pid,
    },
    /// Of a `Serve`: the process takes requests.
    Ready,
    /// Of `Listen`: speech reached a mark.
    Mark {
        /// The utterance.
        utterance: UtteranceId,
        /// The mark's number in it.
        mark: u32,
    },
    /// Of `Listen`: an utterance was spoken to its end or dropped, once for
    /// every utterance.
    Ended {
        /// The utterance.
        utterance: UtteranceId,
    },
}

impl Answer {
    /// This answer, parsed: every id its content names is one its table
    /// brings, of that kind.
    ///
    /// # Errors
    ///
    /// [`Malformed::IdNamed`] when one is not.
    pub fn parse(self) -> Result<Self, Malformed> {
        let (ids, content): (&[Minted], &dyn NamesPlaces) = match &self.part {
            Part::Item {
                item: Item::Event(tell),
                ..
            } => (&tell.ids, tell),
            Part::Final(Outcome::Result(results)) => (&results.ids, results),
            Part::Item { .. } | Part::Final(_) => return Ok(self),
        };
        let mut named = true;
        content.names_places(&mut |kind, place| {
            named &= place.of == self.number.0
                && ids
                    .get(usize::from(place.at))
                    .is_some_and(|minted| minted.id.kind() == kind);
        });
        if named {
            Ok(self)
        } else {
            Err(Malformed::IdNamed)
        }
    }
}
