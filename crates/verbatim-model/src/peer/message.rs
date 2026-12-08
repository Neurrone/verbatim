//! The messages between Core and its children: one set for each pair and,
//! for an outpost, for each of its states, so that a message a state cannot
//! take cannot be written to it (`docs/design/protocol.md`, change 3).

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Weak;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::batch::{Batch, Filters, ListenerBatch, Results, Vitals};
use super::ids::{Id, IdRef, NamesIds, Node, Object, PeerGeneration, SeenRef, names_no_ids};
use super::position::Position;
use super::program::{NonEmpty, ProcessKey, ProcessRun};
use super::tell::Tell;
use crate::request::FollowGroup;

/// A time on the run's shared clock, in microseconds.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Time(pub u64);

/// Core's number for a request, never used twice in a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RequestNumber(pub NonZeroU64);

/// A request of the pair's asks.
#[derive(Debug, Serialize, Deserialize)]
pub struct Ask<A> {
    /// Its number.
    pub number: RequestNumber,
    /// When Core stops awaiting it, `None` for no deadline: a step that acts
    /// does not run after it. A peer never times out a request.
    pub deadline: Option<Time>,
    /// What Core holds of this peer's as the request is sent.
    pub held: HeldView,
    /// What is asked.
    pub ask: A,
}

/// A request's one answer, of the pair's results.
#[derive(Debug, Serialize, Deserialize)]
pub struct Answer<R> {
    /// The request it answers.
    pub number: RequestNumber,
    /// How it ended.
    pub outcome: Outcome<R>,
}

/// How a request ended (ADR 0003).
#[derive(Debug, Serialize, Deserialize)]
pub enum Outcome<R> {
    /// Its result.
    Result(R),
    /// The peer does not do what it asks.
    Refused,
    /// What it names is gone.
    NotThere,
    /// The application did not respond.
    NotResponding,
    /// It ended with no answer: a follow whose object is gone or cannot be
    /// followed, or a request whose job panicked.
    Ended,
}

impl<R> Outcome<R> {
    /// The same ending, its result turned by `turn`.
    pub fn map<T>(self, turn: impl FnOnce(R) -> T) -> Outcome<T> {
        match self {
            Self::Result(result) => Outcome::Result(turn(result)),
            Self::Refused => Outcome::Refused,
            Self::NotThere => Outcome::NotThere,
            Self::NotResponding => Outcome::NotResponding,
            Self::Ended => Outcome::Ended,
        }
    }
}

impl<R: NamesIds> NamesIds for Answer<R> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        self.outcome.names_ids(seen);
    }
}

impl<R: NamesIds> NamesIds for Outcome<R> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        if let Self::Result(result) = self {
            result.names_ids(seen);
        }
    }
}

/// What Core writes the listener, which has one state: it is always
/// listening (`docs/design/protocol.md`, change 4).
#[derive(Debug, Serialize, Deserialize)]
pub enum ToListener {
    /// A request.
    Ask(Ask<ListenerAsk>),
    /// Requests Core no longer awaits.
    Cancel(Cancel),
    /// The held view alone, once Core has stepped a reader's whole window.
    HeldView(HeldView),
    /// Watch each of these runs for its exit, which is told as
    /// `ProcessExited`, at once for one already gone.
    Watch(NonEmpty<ProcessRun>),
}

/// What Core asks the listener.
#[derive(Debug, Serialize, Deserialize)]
pub enum ListenerAsk {
    /// Steps from the shared list that the listener takes.
    Steps(ListenerBatch),
    /// Tell these kinds of event from now on; answered once the start's
    /// registrations are made.
    SetFilters(Filters),
    /// Answer at once how it is.
    Ping,
    /// Answer once it has no work left.
    Barrier,
}

/// What the listener answers, by its ask.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ListenerResult {
    /// The steps' outcomes.
    Steps(Results),
    /// The filters are applied.
    FiltersSet,
    /// How it is.
    Pong(Vitals),
    /// It has no work left.
    Idle,
}

/// What the listener writes Core.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum FromListener {
    /// A request's answer.
    Answer(Answer<ListenerResult>),
    /// An event.
    Event(Box<Tell>),
    /// A program, before the first message naming it, as the listener's
    /// record of its process is made or changes to a later run.
    Process(ProcessKey),
    /// A watched run exited, told only from its wait or its watch's open.
    ProcessExited(ProcessRun),
}

/// What Core writes an outpost with no program, which may only be asked how
/// it is and given one (`docs/design/protocol.md`, change 2).
#[derive(Debug, Serialize, Deserialize)]
pub enum ToUnassignedOutpost {
    /// Its program, which it takes before any request.
    Assign(Assignment),
    /// Answer at once how it is.
    Ping {
        /// The request's number.
        number: RequestNumber,
        /// When Core stops awaiting it.
        deadline: Option<Time>,
        /// How far Core has stepped its messages.
        handled: Handled,
    },
    /// How far Core has stepped its messages, once it has stepped its whole
    /// window. It holds no ids, so it is told none.
    Handled(Handled),
}

/// What Core writes an outpost with its program.
#[derive(Debug, Serialize, Deserialize)]
pub enum ToAssignedOutpost {
    /// A request.
    Ask(Ask<OutpostAsk>),
    /// Requests Core no longer awaits.
    Cancel(Cancel),
    /// The held view alone, once Core has stepped a reader's whole window.
    HeldView(HeldView),
}

/// What Core asks an outpost with its program.
#[derive(Debug, Serialize, Deserialize)]
pub enum OutpostAsk {
    /// Steps from the shared list.
    Steps(Batch),
    /// Follow a node: a standing ask, whose events are told naming it and
    /// whose one answer is its ending.
    Follow(Follow),
    /// Answer at once how it is.
    Ping,
    /// Answer once it has no work left.
    Barrier,
}

/// What an outpost answers, by its ask.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum OutpostResult {
    /// The steps' outcomes.
    Steps(Results),
    /// How it is.
    Pong(Vitals),
    /// It has no work left.
    Idle,
}

/// What an outpost writes Core, in either of its states: a `Ping`'s answer
/// written before its program came decodes once Core has written it.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum FromOutpost {
    /// A request's answer; a follow's is its ending.
    Answer(Answer<OutpostResult>),
    /// An event of a follow.
    Event {
        /// The follow.
        follow: RequestNumber,
        /// The event.
        tell: Box<Tell>,
    },
}

/// A node to follow, as the reader keeps it, so that the follow's events and
/// a caret watch name one node by one reference.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Follow {
    /// The node.
    pub node: IdRef<Node>,
    /// Its event group.
    pub group: FollowGroup,
    /// Another object whose value changes are followed with it: the parent
    /// of a slider's thumb.
    pub extra: Option<IdRef<Node>>,
}

impl Follow {
    /// The follow of `node`'s events of `group`.
    #[must_use]
    pub fn of(node: &IdRef<Node>, group: FollowGroup) -> Self {
        Self {
            node: node.clone(),
            group,
            extra: None,
        }
    }
}

/// An outpost's program, the run it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    /// The run, which the outpost opens and checks.
    pub program: ProcessRun,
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

/// What ends the running job's caret watch: a waiting job, judged as it asks
/// and while it waits. Core's own, never on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AbortedBy {
    /// A queued command.
    Command,
    /// A queued focus.
    Focus,
}

impl FromListener {
    /// This message, its references turned into Core's own, of objects of
    /// the listener `of` that sent it, and of the program that the request
    /// it answers is about, `about`. An event, which is about none, says its
    /// own. Adds each one's record to `brought`.
    #[must_use]
    pub fn parse(
        mut self,
        of: PeerGeneration,
        about: Option<ProcessKey>,
        brought: &mut Vec<Weak<Object>>,
    ) -> Self {
        let program = match &self {
            Self::Event(tell) => Some(tell.program()),
            Self::Answer(_) | Self::Process(_) | Self::ProcessExited(_) => about,
        };
        self.names_ids(&mut |reference| brought.push(reference.hold(of, program)));
        self
    }
}

impl FromOutpost {
    /// This message, its references turned into Core's own, of objects of
    /// the outpost `of` that sent it, and of the program its request is
    /// about, `about`, or else its event's own. Adds each one's record to
    /// `brought`.
    #[must_use]
    pub fn parse(
        mut self,
        of: PeerGeneration,
        about: Option<ProcessKey>,
        brought: &mut Vec<Weak<Object>>,
    ) -> Self {
        let program = match &self {
            Self::Event { tell, .. } => about.or(Some(tell.program())),
            Self::Answer(_) => about,
        };
        self.names_ids(&mut |reference| brought.push(reference.hold(of, program)));
        self
    }
}

names_no_ids!(ProcessKey, ProcessRun);
