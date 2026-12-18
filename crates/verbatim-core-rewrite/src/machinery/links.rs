//! The peers Core asks: the reducer's link to each, with the requests out to
//! it, and Core's own view of which are served
//! (`docs/design/rewrite/design.md`, "Core").

mod open;
mod out;
mod pair;
mod serving;

use std::collections::BTreeMap;

use verbatim_protocol::peer::{
    CancelReason, Counted, Handled, HeldObjects, Id, NodeWindow, PeerGeneration, ProcessKey,
    ProcessRun, RequestNumber, Time,
};

use super::tickets::Due;
use crate::core::NotSend;
use verbatim_model::Pid;
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::ReaderOutpostTell;

pub use open::{ChildKind, LaunchTicket, Open, Sending};
pub(super) use out::{About, most_held};
pub(crate) use out::{Deliver, Delivered, Each, Ending, Halt, Out, Owner, Posed};
pub use pair::ToChild;
pub(crate) use pair::{Asking, AssignedOutpost, ChildFacts, Replied, UnassignedOutpost};
pub(super) use pair::{Pair, Paired};
pub use serving::{Peers, Serving};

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
        tell: ReaderOutpostTell,
    ) -> Option<(PeerGeneration, verbatim_protocol::peer::FromOutpost)> {
        let event = verbatim_protocol::peer::FromOutpost::Event {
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

/// A program's integrity level, as Core's shell read it from its token as
/// it opened the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integrity {
    /// The level, a mandatory label's relative identifier.
    Level(u32),
    /// Its token could not be read.
    Unreadable,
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
pub(crate) struct GenerationRecord {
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
    /// What Core holds of its objects.
    pub(super) objects: HeldObjects,
    /// Whether it was logged that Core holds too many.
    pub(super) crowded: bool,
}

impl GenerationRecord {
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
        link: GenerationRecord,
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
    pub(super) link: GenerationRecord,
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
    pub(super) fn sending(&mut self) -> Option<(&mut GenerationRecord, &Open)> {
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
    pub(super) fn linked(&mut self) -> Option<&mut GenerationRecord> {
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

    /// The generation `generation`, once up.
    pub(super) fn up(&mut self, generation: PeerGeneration) -> Option<&mut GenerationRecord> {
        match &mut self.child(generation)?.1.state {
            ChildState::Up { link, .. } => Some(link),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// The link of `generation`, from its launch until its pipe's end.
    pub(super) fn linked(&mut self, generation: PeerGeneration) -> Option<&mut GenerationRecord> {
        self.child(generation)?.1.linked()
    }

    /// The child `generation`'s pair, its link and its open pipe, through
    /// which alone a message is sent it, from its launch until its pipe's
    /// end.
    pub(super) fn sending(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(Pair, &mut GenerationRecord, &Open)> {
        let (peer, child) = self.child(generation)?;
        let (link, open) = child.sending()?;
        Some((Pair::of(peer), link, open))
    }

    /// Every generation that is up.
    pub(super) fn all_up(
        &mut self,
    ) -> impl Iterator<Item = (PeerGeneration, &mut GenerationRecord)> {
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
                    Some((child.generation, link.objects.ids().into_iter().collect()))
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

    /// The request `number`, out or waiting to be sent, with the peer it is
    /// asked of; `None` when it is neither.
    pub(super) fn asked_of(&self, number: RequestNumber) -> Option<(Peer, &Out)> {
        let children = self.children.iter().map(|(address, child)| {
            let peer = match address {
                Address::Listener => Peer::Listener,
                Address::Outpost(run) => Peer::Outpost(*run),
            };
            (peer, child)
        });
        let pool = self
            .pool
            .values()
            .map(|child| (Peer::UnassignedOutpost, child));
        children.chain(pool).find_map(|(peer, child)| {
            let out = match &child.state {
                ChildState::Up { link, .. } => link.out.get(&number),
                ChildState::Starting {
                    requests, launch, ..
                } => {
                    let launched = match launch {
                        Launch::Launched(launched) => launched.link.out.get(&number),
                        Launch::Opening | Launch::Pending(_) => None,
                    };
                    let unsent = requests.iter().find(|unsent| unsent.number == number);
                    launched.or(unsent.map(|unsent| &unsent.out))
                }
                ChildState::Ending(_) => None,
            };
            out.map(|out| (peer, out))
        })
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
