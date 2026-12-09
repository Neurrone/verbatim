//! The peers Core asks: the reducer's link to each, with the requests out to
//! it, and Core's own view of which are served
//! (`docs/design/rewrite/design.md`, "Core").

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Weak};
use std::time::Duration;

use verbatim_model::peer::batch::{
    Batch, Filters, ListenerBatch, MAX_NODES, Malformed, Results, Vitals,
};
use verbatim_model::peer::plan::Prepared;
use verbatim_model::peer::{
    AbortedBy, Ask, Assignment, Cancel, CancelReason, Counted, Follow, Handled, HeldView, Id,
    ListenerAsk, ListenerResult, NamesIds, NodeWindow, Object, OutpostAsk, OutpostResult,
    PeerGeneration, ProcessKey, ProcessRun, RequestNumber, SeenRef, Tell, Time, ToAssignedOutpost,
    ToListener, ToUnassignedOutpost, Unanswered,
};

use super::harness::Answer;
use super::queue::SharedTurn;
use super::reducer::Effect;
use super::tickets::{Due, Notice, Ticket, after};
use crate::core::NotSend;
use verbatim_model::Pid;

use crate::features::Job;

/// A process Core asks, one of the children its shell launches
/// (`docs/design/protocol.md`, changes 1 and 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Peer {
    /// The focus listener.
    Listener,
    /// The outpost of one run of an application.
    Outpost(ProcessRun),
    /// An outpost kept ready with no program, to be given the next program
    /// opened (ADR 0001, "Spare outposts").
    UnassignedOutpost,
}

impl Peer {
    /// The program whose objects it reads, each in its turn; `None` for the
    /// listener, which reads them all, and for an outpost with no program.
    /// It is not its window's process, which differs for a console, so only
    /// a reader's peer and an event give one.
    pub(super) const fn program(self) -> Option<ProcessKey> {
        match self {
            Self::Listener | Self::UnassignedOutpost => None,
            Self::Outpost(run) => Some(ProcessKey::Run(run)),
        }
    }
}

/// An outpost with a program, by its program's run: the one address of
/// [`Peer`] that follows, steps about an application's objects and events of
/// a follow go to and come from. Core's rig in `src/tests.rs` addresses an
/// application's outpost by it, so that a test's follow sent by the listener
/// or by an outpost with no program does not compile.
#[cfg(any(test, feature = "sim"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppOutpost(ProcessRun);

#[cfg(any(test, feature = "sim"))]
impl AppOutpost {
    /// The outpost of `run`'s program.
    #[must_use]
    pub const fn of(run: ProcessRun) -> Self {
        Self(run)
    }

    /// Its program's run.
    #[must_use]
    pub const fn run(self) -> ProcessRun {
        self.0
    }

    /// It, as one of the peers Core asks.
    #[must_use]
    pub const fn peer(self) -> Peer {
        Peer::Outpost(self.0)
    }

    /// The message its outpost writes to tell `tell`, an event of its
    /// follow `follow`, with the generation that writes it, the one
    /// `reducer` has serving it now; `None` while none does.
    #[must_use]
    pub fn follow_event(
        self,
        reducer: &super::reducer::Reducer,
        follow: RequestNumber,
        tell: Tell,
    ) -> Option<(PeerGeneration, verbatim_model::peer::FromOutpost)> {
        let event = verbatim_model::peer::FromOutpost::Event {
            follow,
            tell: Box::new(tell),
        };
        Some((reducer.serving(self.peer())?, event))
    }
}

#[cfg(any(test, feature = "sim"))]
impl From<AppOutpost> for Peer {
    fn from(outpost: AppOutpost) -> Self {
        outpost.peer()
    }
}

/// What kind of process a launch starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildKind {
    /// The focus listener.
    Listener,
    /// An outpost, which is told its program once it runs.
    Outpost,
}

/// A launch's one answer, given in [`Effect::Launch`] and handed back
/// once: as the [`Open`] pipe of its child, or in its failure. Only the
/// reducer makes one, for a generation it has just minted, so no
/// generation is launched twice.
#[derive(Debug, PartialEq, Eq)]
pub struct LaunchTicket(PeerGeneration);

impl LaunchTicket {
    /// The launch of `generation`, which the reducer has just minted.
    pub(super) const fn new(generation: PeerGeneration) -> Self {
        Self(generation)
    }

    /// The generation it launches.
    #[must_use]
    pub const fn generation(&self) -> PeerGeneration {
        self.0
    }

    /// Its child runs: its pipe is open, until [`Effect::ClosePipe`]
    /// takes it. `stray` is what a drop of the pipe undischarged does
    /// ([`Open`]).
    #[must_use]
    pub fn launched(self, stray: impl FnOnce(PeerGeneration) + Send + 'static) -> Open {
        Open {
            generation: self.0,
            stray: Some(Box::new(stray)),
        }
    }
}

/// Only a test of a shell, which runs no reducer, launches by itself.
#[cfg(feature = "sim")]
impl LaunchTicket {
    /// The launch of `generation`, which no reducer asked for.
    #[must_use]
    pub const fn fixture(generation: PeerGeneration) -> Self {
        Self(generation)
    }
}

/// A launched child's open pipe, made only from its launch's ticket and
/// taken by the one [`Effect::ClosePipe`] that closes it, so that no pipe
/// is closed twice or before its child runs.
///
/// Its one way out is [`Open::close`], as its pipe is closed. Dropped
/// anywhere else, it would leave its child running with nothing to end it:
/// that is a defect, and the drop hands its generation to the `stray` its
/// maker gave ([`LaunchTicket::launched`]), which in Core's shell logs the
/// defect and ends the child, and in a test fails the test.
pub struct Open {
    generation: PeerGeneration,
    /// What its drop does, until [`Open::close`] discharges it.
    stray: Option<Stray>,
}

/// What a drop of an [`Open`] undischarged does, given its generation.
type Stray = Box<dyn FnOnce(PeerGeneration) + Send>;

impl Open {
    /// The generation of the child.
    #[must_use]
    pub const fn generation(&self) -> PeerGeneration {
        self.generation
    }

    /// Discharges it, as its pipe is closed, and gives its generation.
    #[must_use]
    pub fn close(mut self) -> PeerGeneration {
        self.stray = None;
        self.generation
    }

    /// Has Core's shell send its child `message`, unless `window`, the
    /// window of the request it asks, is hung: the one way an
    /// [`Effect::Send`] is made, pushed onto `effects` in the same call, its
    /// [`Sending`] made by nothing else and copied by nothing. So a send is
    /// made only while the pipe is open: once [`Effect::ClosePipe`] has
    /// taken the `Open`, nothing can make one for its child. What the types
    /// leave open is a reorder: a send already made, moved behind the close
    /// in the list, which Core never does, as it only appends to its
    /// effects.
    ///
    /// ```
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, LaunchTicket, ToChild};
    /// # use verbatim_model::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_model::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// let open = LaunchTicket::fixture(generation).launched(|_| {});
    /// let mut effects = Vec::new();
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled };
    /// let ping = ToChild::Unassigned(ping);
    /// open.send(&mut effects, ping, None);
    /// effects.push(Effect::ClosePipe(open));
    /// ```
    ///
    /// A send after the close does not compile:
    ///
    /// ```compile_fail,E0382
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, LaunchTicket, ToChild};
    /// # use verbatim_model::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_model::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// let open = LaunchTicket::fixture(generation).launched(|_| {});
    /// let mut effects = Vec::new();
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled };
    /// let ping = ToChild::Unassigned(ping);
    /// effects.push(Effect::ClosePipe(open));
    /// open.send(&mut effects, ping, None);
    /// ```
    ///
    /// Nor does a copy of an earlier send, made again after the close:
    ///
    /// ```compile_fail,E0507
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, LaunchTicket, ToChild};
    /// # use verbatim_model::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_model::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// let open = LaunchTicket::fixture(generation).launched(|_| {});
    /// let mut effects = Vec::new();
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled };
    /// let ping = ToChild::Unassigned(ping);
    /// open.send(&mut effects, ping, None);
    /// let Some(Effect::Send(sending)) = effects.first() else {
    ///     return;
    /// };
    /// let copy = *sending;
    /// effects.push(Effect::ClosePipe(open));
    /// effects.push(Effect::Send(copy));
    /// ```
    ///
    /// Nor does a send made without its `Open`:
    ///
    /// ```compile_fail,E0451
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, Sending, ToChild};
    /// # use verbatim_model::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_model::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled };
    /// let message = ToChild::Unassigned(ping);
    /// let send = Effect::Send(Sending { generation, message, window: None });
    /// ```
    pub fn send(
        &self,
        effects: &mut Vec<Effect>,
        message: ToChild,
        window: Option<verbatim_model::WindowHandle>,
    ) {
        let sending = Sending {
            generation: self.generation,
            message,
            window,
        };
        effects.push(Effect::Send(sending));
    }
}

/// What an [`Effect::Send`] sends, which only [`Open::send`] makes: the
/// child, its message, and the window of the request it asks, if any.
pub struct Sending {
    generation: PeerGeneration,
    message: ToChild,
    window: Option<verbatim_model::WindowHandle>,
}

impl Sending {
    /// The child's generation, whose pipe Core's shell writes to.
    #[must_use]
    pub const fn generation(&self) -> PeerGeneration {
        self.generation
    }

    /// The message.
    #[must_use]
    pub const fn message(&self) -> &ToChild {
        &self.message
    }

    /// The window of the request it asks, which is not written if hung.
    #[must_use]
    pub const fn window(&self) -> Option<verbatim_model::WindowHandle> {
        self.window
    }

    /// Its child's generation, its message and its window, for the shell
    /// that sends it.
    #[must_use]
    pub fn into_parts(
        self,
    ) -> (
        PeerGeneration,
        ToChild,
        Option<verbatim_model::WindowHandle>,
    ) {
        (self.generation, self.message, self.window)
    }
}

impl std::fmt::Debug for Sending {
    /// As the three fields of the tuple variant it replaced, so that a log
    /// of `Effect::Send` reads `Send(generation, message, window)`.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{:?}, {:?}, {:?}",
            self.generation, self.message, self.window
        )
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Some(stray) = self.stray.take() {
            stray(self.generation);
        }
    }
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

impl Eq for Open {}

impl std::fmt::Debug for Open {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("Open")
            .field(&self.generation)
            .finish()
    }
}

/// A program's integrity level, as Core's shell read it from its token as
/// it opened the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integrity {
    /// The level, a mandatory label's relative identifier.
    Level(u32),
    /// Its token could not be read.
    Unreadable,
}

/// A child's facts, its typestate: what Core may write to it, and what it
/// has written (`docs/design/protocol.md`, change 2).
#[derive(Debug)]
pub(crate) enum ChildFacts {
    /// The listener, with what it was last told.
    Listener(ListenerTold),
    /// An outpost with no program.
    Unassigned(UnassignedOutpost),
    /// An outpost Core writes its program to at its launch, or has written
    /// it to: the assignment is owed while it starts, and written as it runs.
    Assigned(AssignedOutpost),
}

/// What a listener was last told of what to tell Core.
#[derive(Debug, Default)]
pub(crate) struct ListenerTold {
    /// Its filters, `None` until its first are sent.
    pub(super) filters: Option<Filters>,
}

/// What a job asks a reader: one plan for every pair, turned into its
/// pair's message as its reader is found, by the pair the reader's address
/// names (`docs/design/protocol.md`, change 3). Core's own asks, a `Ping`
/// and the listener's filters, are made as their pair's message from the
/// start, so that none can name a pair that does not take it.
#[derive(Debug)]
pub(crate) enum Asking {
    /// Steps from the shared list.
    Steps(Batch),
    /// Follow a node, an outpost's standing ask.
    Follow(Follow),
}

impl NamesIds for Asking {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        match self {
            Self::Steps(batch) => batch.names_ids(seen),
            Self::Follow(follow) => follow.names_ids(seen),
        }
    }
}

/// Which pair a child's messages are of, by its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pair {
    /// The listener's.
    Listener,
    /// An outpost's with no program, which may be asked only how it is.
    Unassigned,
    /// An outpost's with its program.
    Assigned,
}

impl Pair {
    /// The pair of `peer`'s child: an address holds children of one pair,
    /// and an outpost of the pool takes its program's address as it is
    /// given it.
    pub(super) const fn of(peer: Peer) -> Self {
        match peer {
            Peer::Listener => Self::Listener,
            Peer::Outpost(_) => Self::Assigned,
            Peer::UnassignedOutpost => Self::Unassigned,
        }
    }

    /// A job's `asking` as the pair takes it; given back for one the pair
    /// does not take, which is answered `Refused` unsent: steps or a follow
    /// of an object kept by a reader that does not take them.
    pub(super) fn ask(self, asking: Asking) -> Result<Paired, Asking> {
        Ok(match (self, asking) {
            (Self::Listener, Asking::Steps(batch)) => match ListenerBatch::try_from(batch) {
                Ok(batch) => Paired::Listener(ListenerAsk::Steps(batch)),
                Err(alone) => return Err(Asking::Steps(alone.0)),
            },
            (Self::Assigned, Asking::Steps(batch)) => Paired::Assigned(OutpostAsk::Steps(batch)),
            (Self::Assigned, Asking::Follow(follow)) => {
                Paired::Assigned(OutpostAsk::Follow(follow))
            }
            (Self::Listener, asking @ Asking::Follow(_))
            | (Self::Unassigned, asking @ (Asking::Steps(_) | Asking::Follow(_))) => {
                return Err(asking);
            }
        })
    }

    /// Its `Ping`, which every pair takes.
    pub(super) const fn ping(self) -> Paired {
        match self {
            Self::Listener => Paired::Listener(ListenerAsk::Ping),
            Self::Unassigned => Paired::UnassignedPing,
            Self::Assigned => Paired::Assigned(OutpostAsk::Ping),
        }
    }

    /// The message that tells it Core no longer awaits `cancel`'s requests;
    /// `None` for an outpost with no program, which is asked only its
    /// `Ping`s, each ended with it.
    pub(super) fn cancel(self, cancel: Cancel) -> Option<ToChild> {
        match self {
            Self::Listener => Some(ToChild::Listener(ToListener::Cancel(cancel))),
            Self::Assigned => Some(ToChild::Assigned(ToAssignedOutpost::Cancel(cancel))),
            Self::Unassigned => None,
        }
    }

    /// The message that tells it what Core holds of its, `held`; an
    /// outpost with no program holds no ids, so it is told how far Core has
    /// stepped alone.
    pub(super) fn held_view(self, held: HeldView) -> ToChild {
        match self {
            Self::Listener => ToChild::Listener(ToListener::HeldView(held)),
            Self::Unassigned => ToChild::Unassigned(ToUnassignedOutpost::Handled(held.handled)),
            Self::Assigned => ToChild::Assigned(ToAssignedOutpost::HeldView(held)),
        }
    }
}

/// An ask as its pair takes it, before its number and held view.
#[derive(Debug)]
pub(super) enum Paired {
    /// The listener's.
    Listener(ListenerAsk),
    /// An outpost's with no program: a `Ping`, the one ask it takes.
    UnassignedPing,
    /// An outpost's with its program.
    Assigned(OutpostAsk),
}

impl Paired {
    /// The request `number`, with its deadline and what Core holds of the
    /// child's.
    pub(super) fn message(
        self,
        number: RequestNumber,
        deadline: Option<Time>,
        held: HeldView,
    ) -> ToChild {
        match self {
            Self::Listener(ask) => ToChild::Listener(ToListener::Ask(Ask {
                number,
                deadline,
                held,
                ask,
            })),
            Self::UnassignedPing => ToChild::Unassigned(ToUnassignedOutpost::Ping {
                number,
                deadline,
                handled: held.handled,
            }),
            Self::Assigned(ask) => ToChild::Assigned(ToAssignedOutpost::Ask(Ask {
                number,
                deadline,
                held,
                ask,
            })),
        }
    }
}

/// A message of Core's to a child, of the pair its typestate names
/// (`docs/design/protocol.md`, change 3).
#[derive(Debug)]
pub enum ToChild {
    /// To the listener.
    Listener(ToListener),
    /// To an outpost with no program.
    Unassigned(ToUnassignedOutpost),
    /// To an outpost with its program.
    Assigned(ToAssignedOutpost),
}

impl ToChild {
    /// The request it asks, if it asks one.
    #[must_use]
    pub const fn asks(&self) -> Option<RequestNumber> {
        match self {
            Self::Listener(ToListener::Ask(Ask { number, .. }))
            | Self::Unassigned(ToUnassignedOutpost::Ping { number, .. })
            | Self::Assigned(ToAssignedOutpost::Ask(Ask { number, .. })) => Some(*number),
            Self::Listener(_) | Self::Unassigned(_) | Self::Assigned(_) => None,
        }
    }

    /// The assignment of `program` to an outpost, which it takes in its
    /// unassigned state, before any request.
    pub(super) const fn assignment(program: ProcessRun) -> Self {
        Self::Unassigned(ToUnassignedOutpost::Assign(Assignment { program }))
    }
}

/// What a child's request ended with, of any pair, as Core reads it.
#[derive(Debug)]
pub(crate) enum Replied {
    /// Steps' outcomes.
    Steps(Results),
    /// The listener's filters are applied.
    FiltersSet,
    /// How the child is.
    Pong(Vitals),
    /// The child has no work left, which Core never asks.
    Idle,
}

impl From<ListenerResult> for Replied {
    fn from(result: ListenerResult) -> Self {
        match result {
            ListenerResult::Steps(results) => Self::Steps(results),
            ListenerResult::FiltersSet => Self::FiltersSet,
            ListenerResult::Pong(vitals) => Self::Pong(vitals),
            ListenerResult::Idle => Self::Idle,
        }
    }
}

impl From<OutpostResult> for Replied {
    fn from(result: OutpostResult) -> Self {
        match result {
            OutpostResult::Steps(results) => Self::Steps(results),
            OutpostResult::Pong(vitals) => Self::Pong(vitals),
            OutpostResult::Idle => Self::Idle,
        }
    }
}

/// An outpost with no program, in the pool: Core may ask it only whether it
/// lives, and give it a program.
#[derive(Debug, Default)]
pub(crate) struct UnassignedOutpost {}

impl UnassignedOutpost {
    /// Gives the outpost whose pipe is `open` the program `program`, opened
    /// with `integrity`: the assignment is written now, before any request.
    #[expect(
        clippy::unused_self,
        reason = "taking the unassigned state is what makes the outpost assigned once"
    )]
    pub(super) fn assign(
        self,
        open: &Open,
        program: ProcessRun,
        integrity: Integrity,
        effects: &mut Vec<Effect>,
    ) -> AssignedOutpost {
        open.send(effects, ToChild::assignment(program), None);
        AssignedOutpost { integrity }
    }
}

/// An outpost with its program, whose run is its address.
#[derive(Debug)]
pub(crate) struct AssignedOutpost {
    /// Its program's integrity level, read as the program was opened.
    integrity: Integrity,
}

impl AssignedOutpost {
    /// The outpost of a program opened with `integrity`, its assignment
    /// owed until it runs.
    pub(super) const fn owed(integrity: Integrity) -> Self {
        Self { integrity }
    }

    /// Its program's integrity level.
    pub(super) const fn integrity(&self) -> Integrity {
        self.integrity
    }
}
/// How a request ended without a result, as the reducer alone knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    /// It had none, for this reason.
    Unanswered(Unanswered),
    /// Its peer refused it, or Core did, unsent, as one its peer does not
    /// take.
    Refused,
    /// Its peer ended it with no answer: a follow, as what it follows is
    /// gone, or a request whose work failed.
    Ended,
    /// A waiting command or focus ended its caret watch.
    Aborted(AbortedBy),
}

impl From<Unanswered> for Halt {
    fn from(why: Unanswered) -> Self {
        Self::Unanswered(why)
    }
}

/// How a request ended, with its result not yet parsed.
pub(crate) type Ending = Result<Replied, Halt>;

/// What a request's ending gave.
pub(crate) struct Delivered<T> {
    /// The job that takes the outcome; nothing for the front entry, which has
    /// taken its own.
    pub(super) outcome: T,
    /// Why its result did not parse.
    pub(super) malformed: Option<Malformed>,
}

/// Parses a request's result and hands its outcome on.
pub(crate) type Deliver<T> = Box<dyn FnOnce(Ending) -> Delivered<T> + Send>;

/// Makes the job of each event of a watch; `None` for one no feature takes.
pub(crate) type Each = Box<dyn Fn(Tell) -> Option<Job> + Send>;

/// The objects a request's steps name; `None` for a reference that is not
/// Core's own, which only a defect could give a job.
pub(super) type Names = Vec<Option<Arc<Object>>>;

/// How many objects of one reader Core holds before it is logged: one full
/// read, the one it replaces, and everything else.
pub(super) const MOST_HELD: u32 = 3 * MAX_NODES;

/// A request made and not yet sent, and what takes its results.
pub(crate) struct Posed<T> {
    pub(super) number: RequestNumber,
    pub(super) asked: Result<Asking, Malformed>,
    pub(super) names: Names,
    /// The window of the thing it is about.
    pub(super) window: Option<NodeWindow>,
    pub(super) deliver: T,
}

impl<T> Posed<Deliver<T>> {
    /// The request `number` that asks `asked` about a thing in `window`, whose
    /// outcome `deliver` hands on. A caret watch's ending by a waiting job is
    /// what `aborted` gives; for any other request, which none ends so, it
    /// breaks the protocol.
    pub(super) fn new<A: 'static, F: From<Unanswered> + 'static>(
        asked: Prepared<A, F>,
        window: Option<NodeWindow>,
        number: RequestNumber,
        notices: Sender<Notice>,
        aborted: fn(AbortedBy) -> Option<F>,
        deliver: impl FnOnce(Result<A, F>) -> T + Send + 'static,
    ) -> Self {
        let (mut asked, parse) = asked.into_batch();
        let deliver: Deliver<T> = Box::new(move |ending| {
            let mut malformed = None;
            let misread = Box::new(move || {
                // With the reducer gone there is no one to notice.
                let _ = notices.send(Notice::Misread(number));
            });
            let mut broke = |why| {
                malformed = Some(why);
                Err(Unanswered::Malformed.into())
            };
            let outcome = match ending {
                Ok(Replied::Steps(results)) => parse(results, misread).unwrap_or_else(&mut broke),
                Ok(Replied::FiltersSet | Replied::Pong(_) | Replied::Idle) => {
                    broke(Malformed::Kind)
                }
                Err(Halt::Unanswered(why)) => Err(why.into()),
                // A request whose work failed in its reader is answered as
                // its reader's end is (Claude, 2026-12-08).
                Err(Halt::Ended) => Err(Unanswered::ReaderEnded.into()),
                Err(Halt::Aborted(by)) => aborted(by).map_or_else(|| broke(Malformed::Kind), Err),
                Err(Halt::Refused) => broke(Malformed::Kind),
            };
            Delivered {
                outcome: deliver(outcome),
                malformed,
            }
        });
        // A batch refused unsent names nothing that travels.
        let names = asked.as_mut().map_or_else(|_| Names::new(), released);
        Self {
            number,
            asked: asked.map(Asking::Steps),
            names,
            window,
            deliver,
        }
    }
}

impl Posed<Each> {
    /// The watch `number` that `follow` opens on a thing in `window`.
    pub(super) fn watch(
        mut follow: Follow,
        window: Option<NodeWindow>,
        number: RequestNumber,
        each: Each,
    ) -> Self {
        let names = released(&mut follow);
        Self {
            number,
            asked: Ok(Asking::Follow(follow)),
            names,
            window,
            deliver: each,
        }
    }
}

/// The objects `asked` names, which then travel in it.
fn released(asked: &mut impl NamesIds) -> Names {
    let mut names = Names::new();
    asked.names_ids(&mut |named| names.push(named.release()));
    names
}

/// What is `asked` of `generation`, to which the objects of any other run are
/// ids that name nothing.
///
/// # Errors
///
/// Malformed for a batch that breaks a rule of the protocol.
pub(super) fn batch(
    asked: Result<Asking, Malformed>,
    names: &Names,
    generation: PeerGeneration,
) -> Result<Asking, Unanswered> {
    let mut batch = asked.map_err(|_malformed| Unanswered::Malformed)?;
    // The batch gives its references in the order their objects were taken.
    let mut objects = names.iter();
    batch.names_ids(&mut |named| {
        let object = objects.next().and_then(Option::as_ref);
        if object.is_none_or(|object| object.of() != generation) {
            named.disown();
        }
    });
    Ok(batch)
}

/// Who awaits a request.
pub(crate) enum Owner {
    /// The running job, whose turn its answer ends.
    Front(Deliver<()>, SharedTurn),
    /// The record with its ticket.
    Call(Deliver<Job>),
    /// The same, of a watch.
    Watch(Each),
    /// The reducer, of a peer it probes.
    Ping(PeerGeneration),
    /// The reducer, of the listener's filters.
    Filters(PeerGeneration),
    /// The reducer, of a reader asked whether it is idle.
    Barrier(PeerGeneration),
    /// A control request, answered as its ending arrives.
    Control(Deliver<Answer>),
}

/// A request out to a peer.
pub(crate) struct Out {
    pub(super) owner: Owner,
    /// The objects it names, which its reader keeps while it is out.
    pub(super) _names: Names,
    /// The program it is about.
    pub(super) program: Option<ProcessKey>,
    pub(super) window: Option<NodeWindow>,
    /// When it was sent, which one waiting for its peer has yet to be.
    pub(super) sent: Time,
    /// When Core stops waiting for it; `None` for one that lasts.
    pub(super) due: Option<Due>,
}

/// What a request's call is about, by which one is in another's way.
#[derive(Clone, Debug)]
pub(super) struct About {
    pub(super) program: ProcessKey,
    pub(super) window: NodeWindow,
}

impl Out {
    /// Whether it is work Core waits on: not a watch, which lasts, nor a
    /// ping, which is liveness, nor a barrier, which asks for idleness.
    pub(super) const fn is_work(&self) -> bool {
        match self.owner {
            Owner::Front(..) | Owner::Call(_) | Owner::Filters(_) => true,
            Owner::Watch(_) | Owner::Ping(_) | Owner::Barrier(_) | Owner::Control(_) => false,
        }
    }

    /// When Core stops waiting for it, `None` for one that lasts.
    pub(super) const fn due(&self) -> Option<&Due> {
        self.due.as_ref()
    }

    /// The program it is about, if known.
    pub(super) const fn program(&self) -> Option<ProcessKey> {
        self.program
    }

    /// What its call is about.
    pub(super) fn about(&self) -> Option<About> {
        Some(About {
            program: self.program?,
            window: self.window.clone()?,
        })
    }

    /// Its window, unless it has no due time, as a watch has none: its
    /// worker absorbs the wait.
    pub(super) fn judged_by(&self) -> Option<&NodeWindow> {
        self.window.as_ref().filter(|_| self.due.is_some())
    }
}

impl fmt::Debug for Out {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.owner {
            Owner::Front(..) => "Out(front)",
            Owner::Call(_) => "Out(call)",
            Owner::Watch(_) => "Out(watch)",
            Owner::Ping(_) => "Out(ping)",
            Owner::Filters(_) => "Out(filters)",
            Owner::Barrier(_) => "Out(barrier)",
            Owner::Control(_) => "Out(control)",
        })
    }
}

/// How the reducer judges that a peer lives.
#[derive(Debug)]
pub(super) enum Life {
    /// It was heard from; it is probed once this comes.
    Heard(Due),
    /// It was probed, by this request.
    Probed(RequestNumber),
}

/// A request waiting for its peer to be ready.
#[derive(Debug)]
pub(super) struct Unsent {
    pub(super) number: RequestNumber,
    pub(super) deadline: Option<Time>,
    /// The ask, as the pair of the address it waits at takes it.
    pub(super) ask: Paired,
    pub(super) out: Out,
}

/// One generation of a peer, with everything out to it.
#[derive(Debug)]
pub(crate) struct Generation {
    pub(super) out: BTreeMap<RequestNumber, Out>,
    pub(super) counted: Counted,
    /// The `handled` of the last message sent to it.
    pub(super) told: Handled,
    pub(super) life: Life,
    /// The requests withdrawn whose calls may not have returned.
    pub(super) withdrawn: Vec<(RequestNumber, About)>,
    /// The requests it is to be told, at the end of the step, that Core no
    /// longer awaits.
    pub(super) cancels: Vec<(RequestNumber, CancelReason)>,
    /// The record of each object it brought, while a reference to it lives.
    pub(super) brought: Vec<Weak<Object>>,
    /// Whether it was logged that Core holds too many.
    pub(super) crowded: bool,
}

impl Generation {
    /// The ids of its objects that Core holds a reference to. One that
    /// arrived twice is held while either of its records lives.
    pub(super) fn held(&self) -> BTreeSet<Id> {
        let live = self.brought.iter().filter_map(Weak::upgrade);
        live.map(|object| object.id()).collect()
    }

    /// It answered the request `number` about `about`. A program's calls are
    /// made one at a time, in order, so those before it have returned.
    pub(super) fn returned(&mut self, number: RequestNumber, about: &About) {
        self.withdrawn
            .retain(|(older, of)| *older > number || of.program != about.program);
    }
}

/// Where a child lives: one address has at most one child.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Address {
    /// The listener's.
    Listener,
    /// The outpost's of one run of a program.
    Outpost(ProcessRun),
}

impl Address {
    /// The address of `peer`; `None` for an outpost of the pool, which has
    /// none.
    const fn of(peer: Peer) -> Option<Self> {
        match peer {
            Peer::Listener => Some(Self::Listener),
            Peer::Outpost(run) => Some(Self::Outpost(run)),
            Peer::UnassignedOutpost => None,
        }
    }

    const fn peer(self) -> Peer {
        match self {
            Self::Listener => Peer::Listener,
            Self::Outpost(run) => Peer::Outpost(run),
        }
    }
}

/// A child of Core's, of one generation in every state.
#[derive(Debug)]
pub(super) struct Child {
    pub(super) generation: PeerGeneration,
    pub(super) state: ChildState,
}

/// Where a child stands.
#[derive(Debug)]
pub(super) enum ChildState {
    /// It is being started: what it is asked waits for it to be up.
    Starting {
        requests: Vec<Unsent>,
        /// When it is given up if it is not up.
        deadline: Deadline,
        launch: Launch,
    },
    /// It takes requests.
    Up {
        link: Generation,
        /// Its own process.
        child: Pid,
        /// Its pipe.
        open: Open,
        facts: ChildFacts,
    },
    /// Its pipe is closed, and its exit awaited.
    Ending(Closing),
}

/// A time Core gives something up at, with the timer that fires then.
#[derive(Debug)]
pub(super) struct Deadline {
    pub(super) at: Time,
    pub(super) _timer: Due,
}

/// How far a starting child's launch has come.
#[derive(Debug)]
pub(super) enum Launch {
    /// Its program is being opened, the shell's next input.
    Opening,
    /// Its process is being started.
    Pending(ChildFacts),
    /// Its process runs, and is asked whether it is up.
    Launched(Box<Launched>),
}

/// A child whose process runs, before its first `Ping` is answered: its
/// link holds that `Ping`, the request its life is probed by.
#[derive(Debug)]
pub(super) struct Launched {
    pub(super) child: Pid,
    /// Its pipe.
    pub(super) open: Open,
    pub(super) facts: ChildFacts,
    /// Its messages, counted from its first.
    pub(super) link: Generation,
}

/// An ending child.
#[derive(Debug)]
pub(super) struct Closing {
    /// When its pipe ended, the time its failure is counted at.
    pub(super) ended: Time,
    pub(super) bound: Bound,
}

/// What an ending child waits for.
#[derive(Debug)]
pub(super) enum Bound {
    /// Its exit, until the shutdown limit, when it is ended.
    Closed { _until: Due },
    /// Its exit after Core's shell ended it, until a bound past which no
    /// thread of it runs.
    Terminated { _until: Due },
}

impl Child {
    /// Its link and its open pipe, from its launch until its pipe's end.
    pub(super) fn sending(&mut self) -> Option<(&mut Generation, &Open)> {
        match &mut self.state {
            ChildState::Up { link, open, .. } => Some((link, open)),
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => {
                let Launched { link, open, .. } = &mut **launched;
                Some((link, open))
            }
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// Its link, from its launch until its pipe's end.
    pub(super) fn linked(&mut self) -> Option<&mut Generation> {
        self.sending().map(|(link, _)| link)
    }

    pub(super) const fn ending(&self) -> bool {
        matches!(self.state, ChildState::Ending(_))
    }
}

/// The reducer's children: the listener and each program's outpost, by
/// address, so that an address has at most one child by construction, and
/// the outposts with no program, the pool, by generation.
#[derive(Debug, Default)]
pub(crate) struct Links {
    children: BTreeMap<Address, Child>,
    pool: BTreeMap<PeerGeneration, Child>,
    _not_send: NotSend,
}

impl Links {
    /// Starts `child` at `peer`'s address, which the caller has found empty,
    /// or in the pool.
    pub(super) fn start(&mut self, peer: Peer, child: Child) {
        match Address::of(peer) {
            Some(address) => {
                self.children.insert(address, child);
            }
            None => {
                self.pool.insert(child.generation, child);
            }
        }
    }

    /// Whether `peer`'s address holds a child, in any state.
    pub(super) fn holds(&self, peer: Peer) -> bool {
        Address::of(peer).is_some_and(|address| self.children.contains_key(&address))
    }

    /// The child of `generation`, with its peer.
    pub(super) fn child(&mut self, generation: PeerGeneration) -> Option<(Peer, &mut Child)> {
        if let Some(child) = self.pool.get_mut(&generation) {
            return Some((Peer::UnassignedOutpost, child));
        }
        let children = self.children.iter_mut();
        let mut found = children.filter(|(_, child)| child.generation == generation);
        found.next().map(|(address, child)| (address.peer(), child))
    }

    /// Takes the child of `generation` out, with its peer.
    pub(super) fn remove(&mut self, generation: PeerGeneration) -> Option<(Peer, Child)> {
        if let Some(child) = self.pool.remove(&generation) {
            return Some((Peer::UnassignedOutpost, child));
        }
        let (peer, _) = self.child(generation)?;
        let child = self.children.remove(&Address::of(peer)?)?;
        Some((peer, child))
    }

    /// Takes the child of `generation` out if it is ending, with its peer
    /// and the time its pipe ended; `None` when no ending child is of that
    /// generation. The child is found and taken in one, so no later step can
    /// find it in another state.
    pub(super) fn remove_ending(&mut self, generation: PeerGeneration) -> Option<(Peer, Time)> {
        let ended = |child: &Child| {
            if let ChildState::Ending(Closing { ended, .. }) = &child.state {
                (child.generation == generation).then_some(*ended)
            } else {
                None
            }
        };
        if let Some(at) = self.pool.get(&generation).and_then(ended) {
            self.pool.remove(&generation);
            return Some((Peer::UnassignedOutpost, at));
        }
        let mut children = self.children.iter();
        let (address, at) =
            children.find_map(|(address, child)| Some((*address, ended(child)?)))?;
        self.children.remove(&address);
        Some((address.peer(), at))
    }

    /// Takes the oldest outpost of the pool that is up out of it, to be
    /// given a program.
    pub(super) fn take_unassigned(&mut self) -> Option<Child> {
        let pool = self.pool.iter();
        let mut up = pool.filter(|(_, child)| matches!(child.state, ChildState::Up { .. }));
        let oldest = up.next().map(|(generation, _)| *generation)?;
        self.pool.remove(&oldest)
    }

    /// Whether the child of `generation` is an outpost of the pool.
    #[cfg(test)]
    pub(super) fn pooled(&self, generation: PeerGeneration) -> bool {
        self.pool.contains_key(&generation)
    }

    /// How many outposts the pool holds, in any state, and how many of them
    /// are up.
    pub(super) fn pool(&self) -> (usize, usize) {
        let pool = self.pool.values();
        let up = pool.filter(|child| matches!(child.state, ChildState::Up { .. }));
        (self.pool.len(), up.count())
    }

    /// Whether `peer`'s child is up.
    pub(super) fn is_up(&self, peer: Peer) -> bool {
        let child = Address::of(peer).and_then(|address| self.children.get(&address));
        child.is_some_and(|child| matches!(child.state, ChildState::Up { .. }))
    }

    fn all(&self) -> impl Iterator<Item = &Child> {
        self.children.values().chain(self.pool.values())
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Child> {
        self.children.values_mut().chain(self.pool.values_mut())
    }

    /// Each program's outpost child, by its program's run, with its state.
    pub(super) fn programs(&self) -> impl Iterator<Item = (ProcessRun, &ChildState)> {
        let children = self.children.iter();
        children.filter_map(|(address, child)| match address {
            Address::Outpost(run) => Some((*run, &child.state)),
            Address::Listener => None,
        })
    }

    /// The generation of `peer` that is starting or up, not one ending.
    pub(super) fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        let child = self.children.get(&Address::of(peer)?)?;
        (!child.ending()).then_some(child.generation)
    }

    /// Whether `peer`'s child is ending.
    pub(super) fn ends(&self, peer: Peer) -> bool {
        let child = Address::of(peer).and_then(|address| self.children.get(&address));
        child.is_some_and(Child::ending)
    }

    /// The process of `peer`'s child, once launched and until it ends.
    pub(super) fn pid(&self, peer: Peer) -> Option<Pid> {
        match &self.children.get(&Address::of(peer)?)?.state {
            ChildState::Up { child, .. } => Some(*child),
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => Some(launched.child),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// The facts of `peer`'s child, once it has them and until it ends.
    pub(super) fn facts(&self, peer: Peer) -> Option<&ChildFacts> {
        match &self.children.get(&Address::of(peer)?)?.state {
            ChildState::Up { facts, .. }
            | ChildState::Starting {
                launch: Launch::Pending(facts),
                ..
            } => Some(facts),
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => Some(&launched.facts),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// Which pair's messages the child `generation` is written, from its
    /// launch until its pipe's end.
    pub(super) fn pair(&mut self, generation: PeerGeneration) -> Option<Pair> {
        let (peer, child) = self.child(generation)?;
        child.linked().map(|_| Pair::of(peer))
    }

    /// What the generation `generation`, once up, was last told.
    pub(super) fn told(&mut self, generation: PeerGeneration) -> Option<&mut ChildFacts> {
        match &mut self.child(generation)?.1.state {
            ChildState::Up { facts, .. } => Some(facts),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// The generation `generation`, once up.
    pub(super) fn up(&mut self, generation: PeerGeneration) -> Option<&mut Generation> {
        match &mut self.child(generation)?.1.state {
            ChildState::Up { link, .. } => Some(link),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// The link of `generation`, from its launch until its pipe's end.
    pub(super) fn linked(&mut self, generation: PeerGeneration) -> Option<&mut Generation> {
        self.child(generation)?.1.linked()
    }

    /// The child `generation`'s pair, its link and its open pipe, through
    /// which alone a message is sent it, from its launch until its pipe's
    /// end.
    pub(super) fn sending(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(Pair, &mut Generation, &Open)> {
        let (peer, child) = self.child(generation)?;
        let (link, open) = child.sending()?;
        Some((Pair::of(peer), link, open))
    }

    /// Every generation that is up.
    pub(super) fn all_up(&mut self) -> impl Iterator<Item = (PeerGeneration, &mut Generation)> {
        self.all_mut().filter_map(|child| match &mut child.state {
            ChildState::Up { link, .. } => Some((child.generation, link)),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        })
    }

    /// The requests a check judges, with their windows.
    pub(super) fn judged(&self) -> Vec<(RequestNumber, NodeWindow)> {
        let requests = self.requests().into_iter();
        requests
            .filter_map(|(number, out)| Some((number, out.judged_by()?.clone())))
            .collect()
    }

    /// The ids of each generation's objects Core holds.
    pub(super) fn held(&self) -> Vec<(PeerGeneration, Vec<Id>)> {
        let children = self.all();
        children
            .filter_map(|child| match &child.state {
                ChildState::Up { link, .. } => {
                    Some((child.generation, link.held().into_iter().collect()))
                }
                ChildState::Starting { .. } | ChildState::Ending(_) => None,
            })
            .collect()
    }

    /// Takes what each generation is to be told that Core no longer awaits.
    pub(super) fn take_cancels(
        &mut self,
    ) -> Vec<(PeerGeneration, Vec<(RequestNumber, CancelReason)>)> {
        let children = self.all_mut();
        children
            .filter_map(|child| match &mut child.state {
                ChildState::Up { link, .. } if !link.cancels.is_empty() => {
                    Some((child.generation, std::mem::take(&mut link.cancels)))
                }
                ChildState::Up { .. } | ChildState::Starting { .. } | ChildState::Ending(_) => None,
            })
            .collect()
    }

    /// The generations whose whole window Core has stepped since it last
    /// wrote to them.
    pub(super) fn unacknowledged(&mut self, window: u64) -> Vec<PeerGeneration> {
        let children = self.all_mut();
        let full = children.filter_map(|child| {
            let generation = child.generation;
            let link = child.linked()?;
            (link.counted.beyond(link.told) >= window).then_some(generation)
        });
        full.collect()
    }

    /// Takes the request `number` out of its table, with the generation it
    /// was sent to, `None` for one never sent.
    pub(super) fn take(&mut self, number: RequestNumber) -> Option<(Out, Option<PeerGeneration>)> {
        for child in self.all_mut() {
            match &mut child.state {
                ChildState::Up { link, .. } => {
                    if let Some(out) = link.out.remove(&number) {
                        return Some((out, Some(child.generation)));
                    }
                }
                ChildState::Starting {
                    requests, launch, ..
                } => {
                    if let Launch::Launched(launched) = launch
                        && let Some(out) = launched.link.out.remove(&number)
                    {
                        return Some((out, Some(child.generation)));
                    }
                    let at = requests.iter().position(|unsent| unsent.number == number);
                    if let Some(at) = at {
                        return Some((requests.remove(at).out, None));
                    }
                }
                ChildState::Ending(_) => {}
            }
        }
        None
    }

    /// Every request out or waiting to be sent.
    pub(super) fn requests(&self) -> Vec<(RequestNumber, &Out)> {
        let mut requests = Vec::new();
        for child in self.all() {
            match &child.state {
                ChildState::Up { link, .. } => {
                    requests.extend(link.out.iter().map(|(number, out)| (*number, out)));
                }
                ChildState::Starting {
                    requests: waiting,
                    launch,
                    ..
                } => {
                    if let Launch::Launched(launched) = launch {
                        let out = launched.link.out.iter();
                        requests.extend(out.map(|(number, out)| (*number, out)));
                    }
                    requests.extend(waiting.iter().map(|unsent| (unsent.number, &unsent.out)));
                }
                ChildState::Ending(_) => {}
            }
        }
        requests
    }

    /// The generation of every child, starting, up or ending.
    pub(super) fn generations(&self) -> Vec<PeerGeneration> {
        self.all().map(|child| child.generation).collect()
    }

    /// Whether the child `generation` is starting with its launch not yet
    /// answered.
    pub(super) fn launching(&mut self, generation: PeerGeneration) -> bool {
        self.child(generation).is_some_and(|(_, child)| {
            matches!(
                child.state,
                ChildState::Starting {
                    launch: Launch::Pending(_),
                    ..
                }
            )
        })
    }

    /// Whether Core holds no child at all.
    pub(super) fn is_empty(&self) -> bool {
        self.children.is_empty() && self.pool.is_empty()
    }

    /// The process of the child `generation`, once launched and until it
    /// ends.
    pub(super) fn pid_of(&self, generation: PeerGeneration) -> Option<Pid> {
        let child = self.all().find(|child| child.generation == generation)?;
        match &child.state {
            ChildState::Up { child, .. } => Some(*child),
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => Some(launched.child),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// How many children are starting or ending, which the harness's idle
    /// report counts.
    pub(super) fn unsettled(&self) -> usize {
        let children = self.all();
        children
            .filter(|child| !matches!(child.state, ChildState::Up { .. }))
            .count()
    }
}
/// Core's view of whether a peer is served, changed only in turn, but for
/// the pool's: its failure is counted at its child's exit, in the step, since
/// only the reducer's pool rule reads it (Claude, 2026-12-08).
#[derive(Debug)]
pub struct Serving {
    state: ServingState,
    /// When it was last run.
    since: Time,
    /// Its failures since the count last started again.
    failures: u32,
    _not_send: NotSend,
}

#[derive(Debug)]
enum ServingState {
    /// It is run.
    Served,
    /// It ended; it is run again once this comes.
    WaitingOut { _until: Ticket },
}

/// How long the second failure's replacement waits, each further one twice
/// as long as the one before.
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// The longest a replacement waits.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How long a peer runs for its failure to count as the first again.
const STAYED_UP: Duration = Duration::from_mins(1);

impl Serving {
    /// Counts the peer's failure at `now`; how long its replacement waits,
    /// nothing after the first.
    fn failed(&mut self, now: Time) -> Duration {
        if now >= after(self.since, STAYED_UP) {
            self.failures = 0;
        }
        self.failures = self.failures.saturating_add(1);
        match self.failures {
            1 => Duration::ZERO,
            failures => {
                let doubled = 2_u32.saturating_pow(failures.saturating_sub(2));
                FIRST_WAIT.saturating_mul(doubled).min(LONGEST_WAIT)
            }
        }
    }
}

/// The peers Core wants run.
#[derive(Debug, Default)]
pub struct Peers {
    serving: BTreeMap<Peer, Serving>,
    _not_send: NotSend,
}

impl Peers {
    /// Whether Core wants the peer run.
    #[must_use]
    pub fn wants(&self, peer: Peer) -> bool {
        self.serving.contains_key(&peer)
    }

    /// Whether Core wants the peer run, and waits out no failure of it.
    pub(super) fn runs(&self, peer: Peer) -> bool {
        let serving = self.serving.get(&peer);
        serving.is_some_and(|serving| matches!(serving.state, ServingState::Served))
    }

    /// The programs whose outposts Core wants run, whether or not it waits
    /// out a failure of one.
    pub(super) fn programs(&self) -> impl Iterator<Item = ProcessRun> {
        let peers = self.serving.keys();
        peers.filter_map(|peer| match peer {
            Peer::Outpost(run) => Some(*run),
            Peer::Listener | Peer::UnassignedOutpost => None,
        })
    }

    /// The peer is run.
    pub(super) fn served(&mut self, peer: Peer, now: Time) {
        let failures = self.serving.get(&peer).map_or(0, |before| before.failures);
        let serving = Serving {
            state: ServingState::Served,
            since: now,
            failures,
            _not_send: NotSend::default(),
        };
        self.serving.insert(peer, serving);
    }

    /// The peer's wait is out: it is run again, its failures still counted
    /// from when it was last run. Nothing of its record is read.
    pub(super) fn waited_out(&mut self, peer: Peer) {
        if let Some(serving) = self.serving.get_mut(&peer) {
            serving.state = ServingState::Served;
        }
    }

    /// This program is gone.
    pub(super) fn gone(&mut self, program: ProcessRun) {
        self.serving.remove(&Peer::Outpost(program));
    }

    /// The peer ended; how long its replacement waits, `None` when Core wants
    /// none run.
    pub(super) fn failed(&mut self, peer: Peer, now: Time) -> Option<Duration> {
        Some(self.serving.get_mut(&peer)?.failed(now))
    }

    /// The peer is run again once `until` comes.
    pub(super) fn wait_out(&mut self, peer: Peer, until: Ticket) {
        if let Some(serving) = self.serving.get_mut(&peer) {
            serving.state = ServingState::WaitingOut { _until: until };
        }
    }
}

#[cfg(test)]
mod pair_tests {
    use std::collections::BTreeSet;

    use verbatim_model::peer::{
        Cancel, CancelReason, Handled, HeldView, ListenerAsk, OutpostAsk, ToUnassignedOutpost,
    };

    use super::{Pair, Paired, ToChild};

    fn held() -> HeldView {
        HeldView {
            handled: Handled::NoneYet,
            ids: BTreeSet::new(),
        }
    }

    /// An outpost with no program is asked only its `Ping`s, each ended
    /// with it, so it is sent no cancel, and what Core holds of its goes as
    /// how far Core has stepped alone (`docs/design/protocol.md`, change 3).
    #[test]
    fn an_unassigned_outpost_is_sent_no_cancel_and_its_held_view_as_handled() {
        let cancel = || Cancel {
            cancelled: vec![(
                verbatim_model::peer::fixtures::request(1),
                CancelReason::Withdrawn,
            )],
            held: held(),
        };
        assert!(Pair::Unassigned.cancel(cancel()).is_none());
        assert!(Pair::Assigned.cancel(cancel()).is_some());
        assert!(Pair::Listener.cancel(cancel()).is_some());
        assert!(matches!(
            Pair::Unassigned.held_view(held()),
            ToChild::Unassigned(ToUnassignedOutpost::Handled(Handled::NoneYet))
        ));
    }

    /// Each pair's `Ping` is its own pair's message.
    #[test]
    fn each_pairs_ping_is_its_own() {
        assert!(matches!(
            Pair::Listener.ping(),
            Paired::Listener(ListenerAsk::Ping)
        ));
        assert!(matches!(Pair::Unassigned.ping(), Paired::UnassignedPing));
        assert!(matches!(
            Pair::Assigned.ping(),
            Paired::Assigned(OutpostAsk::Ping)
        ));
    }
}
