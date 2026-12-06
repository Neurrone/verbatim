//! The messages between Core and its peers: three Core sends and one a peer
//! sends (`docs/design/rewrite/design.md`, "Messages").

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Weak;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::batch::{Batch, Results};
use super::ids::{Id, NamesIds, Object, PeerGeneration, names_no_ids};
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
#[derive(Debug, Serialize, Deserialize)]
pub enum ToPeer {
    /// A request.
    Ask(Ask),
    /// Requests Core no longer awaits.
    Cancel(Cancel),
    /// The held view alone, once Core has stepped a reader's whole window.
    Ack(HeldView),
}

/// A request.
#[derive(Debug, Serialize, Deserialize)]
pub struct Ask {
    /// Its number.
    pub number: RequestNumber,
    /// Core's own bound; a peer never times out a request.
    pub due: Bound,
    /// What Core holds of this peer's as the request is sent.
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
#[derive(Debug, Serialize, Deserialize)]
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

impl Role {
    /// The program it reads; `None` for the listener, which reads them all.
    #[must_use]
    pub const fn program(self) -> Option<Program> {
        match self {
            Self::Listener => None,
            Self::Outpost(pid) => Some(Program(pid)),
        }
    }
}

/// The program whose objects a reader reads, each in its turn. It is not its
/// window's process, which differs for a console, so only a reader's role and
/// an event give one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program(pub(super) Pid);

impl Program {
    /// The process whose reader reads it, which a question asks.
    #[must_use]
    pub const fn process(self) -> Pid {
        self.0
    }
}

/// Requests Core no longer awaits, a batch's naming every standing request
/// opened inside it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Cancel {
    /// Each, with its reason.
    pub cancelled: Vec<(RequestNumber, CancelReason)>,
    /// What Core holds of this peer's.
    pub held: HeldView,
}

/// Why Core no longer awaits a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CancelReason {
    /// It is in the way of a newer request, and the user has left its window:
    /// the reader abandons the worker.
    ForegroundStop,
    /// Any other reason, which abandons none.
    Withdrawn,
}

/// The objects of one reader's that Core has references to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldView {
    /// How far Core had stepped the reader's messages.
    pub handled: Handled,
    /// The ids.
    pub ids: BTreeSet<Id>,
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
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Answer {
    /// The request it answers.
    pub number: RequestNumber,
    /// Its part.
    pub part: Part,
}

/// A part of a request's answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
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
#[derive(Debug, Serialize, Deserialize, NamesIds)]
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

/// What ends the running job's caret watch: a waiting job, judged as it asks
/// and while it waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AbortedBy {
    /// A queued command.
    Command,
    /// A queued focus.
    Focus,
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

impl ProcessKey {
    /// The process `pid`, as Windows says of it.
    #[must_use]
    pub const fn of(pid: Pid, running: &Running) -> Self {
        let created = match running {
            Running::Opened { created, .. } => Some(*created),
            Running::Unopenable => None,
        };
        Self { pid, created }
    }
}

/// What Windows says of a process that had not ended as a reader met it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Running {
    /// It opened.
    Opened {
        /// When Windows says it was created, in Windows' own count.
        created: u64,
        /// Its executable's name, such as `explorer`.
        identity: String,
    },
    /// Windows lets no one open it, or a read of it failed while it may
    /// run, so its exit is never told and its name is not read.
    Unopenable,
}

/// An item of a standing request.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Item {
    /// Of a follow: an event.
    Event(Box<Tell>),
    /// Of the desktop's follow: a process, before the first event naming
    /// it.
    Process {
        /// The process.
        pid: Pid,
        /// What Windows says of it.
        running: Running,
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
    /// This answer, its references turned into Core's own, of objects of the
    /// reader `of` that sent it, and of the program that the request is about.
    /// An event under the desktop's follow, which is about none, says its own.
    /// Adds each one's record to `brought`.
    #[must_use]
    pub fn parse(
        mut self,
        of: PeerGeneration,
        about: Option<Program>,
        brought: &mut Vec<Weak<Object>>,
    ) -> Self {
        let program = match &self.part {
            Part::Item {
                item: Item::Event(tell),
                ..
            } => about.or(Some(tell.program())),
            _ => about,
        };
        self.names_ids(&mut |reference| brought.push(reference.hold(of, program)));
        self
    }
}

names_no_ids!(
    EndReason,
    ItemSeq,
    ProcessKey,
    Refusal,
    Running,
    UtteranceId
);
