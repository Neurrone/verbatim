//! The messages between Core and its children: one set for each pair and,
//! for an outpost, for each of its states, so that a message a state cannot
//! take cannot be written to it.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::batch::{Batch, ListenerBatch, Results, Vitals};
use super::ids::{Id, NamesIds, SeenRef, names_no_ids};
use super::position::Position;
use super::program::{ProcessKey, ProcessRun, Program};
use super::recording::ToReader;
use super::reference::{Addressed, CoreRef, ReaderRef, UiaNode};
use super::tell::{ListenerTell, ReaderOutpostTell};
use verbatim_model::TraceId;
use verbatim_model::objects::FollowGroup;
use verbatim_rule_types::{ListenerRules, RulesGeneration, RulesInUse, WindowRules};

/// A time on the run's shared clock, in microseconds.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Time(pub u64);

impl Time {
    /// The microseconds from `earlier` to this time, or [`Backwards`] when
    /// `earlier` is later: two stamps on the run's one clock taken out of
    /// order, which breaks the clock's contract
    /// (ADR 0011, "Logging and latency"). Nothing is clamped
    /// to zero.
    ///
    /// # Errors
    ///
    /// [`Backwards`], when `earlier` is after this time.
    pub const fn since(self, earlier: Self) -> Result<u64, Backwards> {
        match self.0.checked_sub(earlier.0) {
            Some(us) => Ok(us),
            None => Err(Backwards {
                earlier,
                later: self,
            }),
        }
    }
}

/// Two stamps on the run's one clock taken out of order: `earlier`, which
/// should come first, is after `later`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backwards {
    /// The stamp that should be the earlier.
    pub earlier: Time,
    /// The stamp that should be the later.
    pub later: Time,
}

/// One worker job's account, as a reader's worker thread takes it around
/// the job: when it began, how long it ran and the calls into applications
/// it made (ADR 0011, "Logging and latency"). It carries a
/// length, not an end, so no end comes before its start; one whose end
/// would pass the clock's last value does not decode, a reader's defect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "WorkedParts")]
pub struct Worked {
    began: Time,
    took_us: u64,
    calls: u32,
}

/// A [`Worked`] as it decodes, before its end is checked.
#[derive(Deserialize)]
struct WorkedParts {
    began: Time,
    took_us: u64,
    calls: u32,
}

impl TryFrom<WorkedParts> for Worked {
    type Error = WorkedOverflows;

    fn try_from(parts: WorkedParts) -> Result<Self, Self::Error> {
        Self::new(parts.began, parts.took_us, parts.calls)
    }
}

/// A worker job's figures whose end passes the clock's last value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkedOverflows;

impl std::fmt::Display for WorkedOverflows {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a worker job's end passes the clock's last value")
    }
}

impl Worked {
    /// The job that began at `began`, ran `took_us` microseconds and made
    /// `calls` calls.
    ///
    /// # Errors
    ///
    /// [`WorkedOverflows`] when its end passes the clock's last value.
    pub const fn new(began: Time, took_us: u64, calls: u32) -> Result<Self, WorkedOverflows> {
        match began.0.checked_add(took_us) {
            Some(_) => Ok(Self {
                began,
                took_us,
                calls,
            }),
            None => Err(WorkedOverflows),
        }
    }

    /// The job that began at `began` and ended at `ended`, two readings of
    /// the run's clock on its worker's thread, with `calls` calls: its end
    /// is a reading, so it cannot pass the clock's last value.
    ///
    /// # Errors
    ///
    /// [`Backwards`] when `ended` is before `began`.
    pub const fn between(began: Time, ended: Time, calls: u32) -> Result<Self, Backwards> {
        match ended.since(began) {
            Ok(took_us) => Ok(Self {
                began,
                took_us,
                calls,
            }),
            Err(backwards) => Err(backwards),
        }
    }

    /// When it began.
    #[must_use]
    pub const fn began(&self) -> Time {
        self.began
    }

    /// How long it ran, in microseconds.
    #[must_use]
    pub const fn took_us(&self) -> u64 {
        self.took_us
    }

    /// The calls into applications it made.
    #[must_use]
    pub const fn calls(&self) -> u32 {
        self.calls
    }

    /// When it ended, which its making keeps within the clock's range.
    #[must_use]
    pub const fn ended(&self) -> Time {
        Time(self.began.0.saturating_add(self.took_us))
    }
}

/// What a reader spent on one answer: the one worker job behind it, or none
/// (ADR 0011, "Logging and latency").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spent {
    /// The worker job that answered it.
    Worker(Worked),
    /// No worker job: a `Ping`, a `Barrier`, the filters, an ask refused
    /// before a step ran, or a request whose job panicked.
    NoWorker,
}

/// Core's number for a request, never used twice in a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RequestNumber(pub NonZeroU64);

/// What every request carries, whatever it asks: Core's reducer makes it as it
/// sends the request, the reader's code that uses a part of it reads it, and all
/// between pass it on whole. A message holds its fields among its own, in the
/// order its text has always had, so this file names them all as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestHead {
    /// Its number.
    pub number: RequestNumber,
    /// When Core stops awaiting it, `None` for no deadline.
    pub deadline: Option<Time>,
    /// The trace it is asked for.
    pub trace: TraceId,
}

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
    /// The trace it is asked for.
    pub trace: TraceId,
}

impl<A> Ask<A> {
    /// The request of `head` that asks `ask`, Core holding `held` as it is sent.
    #[must_use]
    pub fn new(head: RequestHead, held: HeldView, ask: A) -> Self {
        let RequestHead {
            number,
            deadline,
            trace,
        } = head;
        Self {
            number,
            deadline,
            held,
            ask,
            trace,
        }
    }

    /// What it carries as every request does.
    #[must_use]
    pub const fn head(&self) -> RequestHead {
        RequestHead {
            number: self.number,
            deadline: self.deadline,
            trace: self.trace,
        }
    }
}

/// A request's one answer, of the pair's results.
#[derive(Debug, Serialize, Deserialize)]
pub struct Answer<R> {
    /// The request it answers.
    pub number: RequestNumber,
    /// How it ended.
    pub outcome: Outcome<R>,
    /// What the reader spent on it.
    pub spent: Spent,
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

/// What Core writes the listener before it has its rules, without which it
/// hears nothing: only then is a request, or anything else of
/// [`ToListener`]'s, a message it takes.
#[derive(Debug, Serialize, Deserialize)]
pub enum ToUnstartedListener {
    /// The rules it judges by, with which it starts to listen: Core's first
    /// message, but for a recording's.
    Rules(ListenerRules),
    /// To start or stop recording.
    Recording(ToReader),
}

/// What Core writes the listener once it has its rules, from when on it is
/// always listening.
#[derive(Debug, Serialize, Deserialize)]
pub enum ToListener {
    /// A request.
    Ask(Ask<ListenerAsk>),
    /// Requests Core no longer awaits.
    Cancel(Cancel),
    /// The held view alone, once Core has stepped a reader's whole window.
    HeldView(HeldView),
    /// A run Core's shell saw exit: the listener drops its record of the
    /// run's id if the record is that run, with its workers, what they keep
    /// and the requests waiting on them, each answered `NotThere`.
    Exited(ProcessRun),
    /// The rules it judges each later event by, whole. An event it has taken
    /// keeps those it was taken under.
    Rules(ListenerRules),
    /// To start or stop recording.
    Recording(ToReader),
}

/// What Core asks the listener.
#[derive(Debug, Serialize, Deserialize)]
pub enum ListenerAsk {
    /// Steps from the shared list that the listener takes.
    Steps(ListenerBatch),
    /// Answer at once how it is.
    Ping,
    /// Answer once it has no work left: never before its start's hooks are
    /// set and its desktop registration is made.
    Barrier,
}

/// What the listener answers, by its ask.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum ListenerResult {
    /// The steps' outcomes.
    Steps(Results),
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
    Event {
        /// The rules the listener judged it by, whatever rules it has been given
        /// since: for a UI Automation event those it had as it took the event, for a
        /// `WinEvent` those whose refusals its hook thread held.
        rules: RulesGeneration,
        /// What it tells.
        tell: Box<ListenerTell>,
    },
    /// A program's run, before the first message naming it, as the
    /// listener's record of its process is made or changes to a later run.
    Process(ProcessKey),
    /// Which rules it uses, told as that changes and behind every event judged
    /// by any it uses no more; never of its first rules, which Core chose.
    RulesInUse(RulesInUse),
}

/// What Core writes an outpost with no program, which may only be asked how
/// it is and given one.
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
        /// The trace it is asked for.
        trace: TraceId,
    },
    /// How far Core has stepped its messages, once it has stepped its whole
    /// window. It holds no ids, so it is told none.
    Handled(Handled),
    /// To start or stop recording.
    Recording(ToReader),
}

impl ToUnassignedOutpost {
    /// The `Ping` of `head`, Core having stepped the outpost's messages as far as
    /// `handled` says.
    #[must_use]
    pub const fn ping(head: RequestHead, handled: Handled) -> Self {
        let RequestHead {
            number,
            deadline,
            trace,
        } = head;
        Self::Ping {
            number,
            deadline,
            handled,
            trace,
        }
    }

    /// What it carries as every request does, `None` for one that asks nothing.
    #[must_use]
    pub const fn head(&self) -> Option<RequestHead> {
        match *self {
            Self::Ping {
                number,
                deadline,
                handled: _,
                trace,
            } => Some(RequestHead {
                number,
                deadline,
                trace,
            }),
            Self::Assign(_) | Self::Handled(_) | Self::Recording(_) => None,
        }
    }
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
    /// The rules on windows, whole, by which it reads each request
    /// written after this. It answers nothing, since the pipe keeps that order.
    Rules(WindowRules),
    /// To start or stop recording.
    Recording(ToReader),
}

/// What Core asks an outpost with its program.
#[derive(Debug, Serialize, Deserialize)]
pub enum OutpostAsk {
    /// Steps from the shared list.
    Steps(Addressed<Batch>),
    /// Follow a node: a standing ask, whose events are told naming it and
    /// whose one answer is its ending.
    Follow(Addressed<Follow>),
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
        tell: Box<ReaderOutpostTell>,
    },
}

/// A UI Automation element to follow, as the reader keeps it, so that the
/// follow's events and a caret watch name one node by one reference. Only
/// an element registers anything: an MSAA object's events are the
/// listener's, so a follow cannot name one.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Follow {
    /// The element.
    pub node: ReaderRef<UiaNode>,
    /// Its event group.
    pub group: FollowGroup,
    /// Another element whose value changes are followed with it: the parent
    /// of a slider's thumb.
    pub extra: Option<ReaderRef<UiaNode>>,
}

impl Follow {
    /// The follow of `node`'s events of `group`.
    #[must_use]
    pub fn of(node: &CoreRef<UiaNode>, group: FollowGroup) -> Self {
        Self {
            node: node.into(),
            group,
            extra: None,
        }
    }

    /// The same of `node`, a reader's own reference, for a test.
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub fn fixture(node: &ReaderRef<UiaNode>, group: FollowGroup) -> Self {
        Self {
            node: node.clone(),
            group,
            extra: None,
        }
    }
}

/// An outpost's program, the run it reads, and what it judges by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    /// The run, which the outpost opens and checks.
    pub program: ProcessRun,
    /// The rules on windows, those in force as Core writes this.
    pub rules: WindowRules,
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

names_no_ids!(ProcessKey, ProcessRun, Program, RulesGeneration, RulesInUse);
