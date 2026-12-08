//! The peers Core asks: the driver's link to each, with the requests out to
//! it, and Core's own view of which are served
//! (`docs/design/rewrite/design.md`, "Core").

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Weak};
use std::time::Duration;

use verbatim_model::peer::batch::{Batch, Filters, MAX_NODES, Malformed, Results};
use verbatim_model::peer::message::Assignment;
use verbatim_model::peer::plan::Prepared;
use verbatim_model::peer::{
    AbortedBy, Asked, CancelReason, Counted, Handled, Id, NamesIds, NodeWindow, Object,
    PeerGeneration, ProcessKey, ProcessRun, RequestNumber, Tell, Time, ToPeer, Unanswered,
};

use super::driver::Effect;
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

/// What kind of process a launch starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildKind {
    /// The focus listener.
    Listener,
    /// An outpost, which is told its program once it runs.
    Outpost,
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
    /// Its filters, `None` until its watch on the desktop is opened.
    pub(super) filters: Option<Filters>,
}

/// An outpost with no program, in the pool: Core may ask it only whether it
/// lives, and give it a program.
#[derive(Debug, Default)]
pub(crate) struct UnassignedOutpost {}

impl UnassignedOutpost {
    /// Gives the outpost `generation` the program `program`, opened with
    /// `integrity`: the assignment is written now, before any request.
    #[expect(
        clippy::unused_self,
        reason = "taking the unassigned state is what makes the outpost assigned once"
    )]
    pub(super) fn assign(
        self,
        generation: PeerGeneration,
        program: ProcessRun,
        integrity: Integrity,
    ) -> (AssignedOutpost, Effect) {
        let assign = ToPeer::Assign(Assignment { program });
        let written = AssignedOutpost { integrity };
        (written, Effect::Send(generation, assign, None))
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
/// How a request ended without a result, as the driver alone knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    /// It had none, for this reason.
    Unanswered(Unanswered),
    /// Its peer refused it, as malformed or unsupported.
    Refused,
    /// Its peer ended it as a follow.
    FollowEnded,
    /// A waiting command or focus ended its caret watch.
    Aborted(AbortedBy),
}

impl From<Unanswered> for Halt {
    fn from(why: Unanswered) -> Self {
        Self::Unanswered(why)
    }
}

/// How a request ended, with its result not yet parsed.
pub(crate) type Ending = Result<Results, Halt>;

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
    pub(super) asked: Result<Batch, Malformed>,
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
                // With the driver gone there is no one to notice.
                let _ = notices.send(Notice::Misread(number));
            });
            let mut broke = |why| {
                malformed = Some(why);
                Err(Unanswered::Malformed.into())
            };
            let outcome = match ending {
                Ok(results) => parse(results, misread).unwrap_or_else(&mut broke),
                Err(Halt::Unanswered(why)) => Err(why.into()),
                Err(Halt::Aborted(by)) => aborted(by).map_or_else(|| broke(Malformed::Kind), Err),
                Err(Halt::Refused | Halt::FollowEnded) => broke(Malformed::Kind),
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
            asked,
            names,
            window,
            deliver,
        }
    }
}

impl Posed<Each> {
    /// The watch `number` that `watch` opens on a thing in `window`.
    pub(super) fn watch(
        mut watch: Batch,
        window: Option<NodeWindow>,
        number: RequestNumber,
        each: Each,
    ) -> Self {
        let names = released(&mut watch);
        Self {
            number,
            asked: Ok(watch),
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
    asked: Result<Batch, Malformed>,
    names: &Names,
    generation: PeerGeneration,
) -> Result<Batch, Unanswered> {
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
    /// The front entry.
    Front(Deliver<()>),
    /// The record with its ticket.
    Call(Deliver<Job>),
    /// The same, of a watch.
    Watch(Each),
    /// The driver, of a peer it probes.
    Ping(PeerGeneration),
    /// The driver, of the listener's watch on the desktop.
    Desktop(PeerGeneration),
    /// The driver, of a change of that watch's filters.
    Filters(PeerGeneration),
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
            Owner::Front(_) => "Out(front)",
            Owner::Call(_) => "Out(call)",
            Owner::Watch(_) => "Out(watch)",
            Owner::Ping(_) => "Out(ping)",
            Owner::Desktop(_) => "Out(desktop)",
            Owner::Filters(_) => "Out(filters)",
        })
    }
}

/// How the driver judges that a peer lives.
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
    pub(super) ask: Asked,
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
    /// Its link, from its launch until its pipe's end.
    pub(super) fn linked(&mut self) -> Option<&mut Generation> {
        match &mut self.state {
            ChildState::Up { link, .. } => Some(link),
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => Some(&mut launched.link),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    pub(super) const fn ending(&self) -> bool {
        matches!(self.state, ChildState::Ending(_))
    }
}

/// The driver's children: the listener and each program's outpost, by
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

    /// How many of each generation's objects Core holds.
    pub(super) fn held(&self) -> Vec<(PeerGeneration, usize)> {
        let children = self.all();
        children
            .filter_map(|child| match &child.state {
                ChildState::Up { link, .. } => Some((child.generation, link.held().len())),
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
/// only the driver's pool rule reads it (Claude, 2026-12-08).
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
