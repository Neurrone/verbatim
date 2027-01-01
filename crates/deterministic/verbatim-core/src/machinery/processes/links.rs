//! The peers Core asks: the reducer's child for each, which holds the requests
//! asked of it ([`requests`](crate::machinery::requests)), and Core's own view
//! of which are served (ADR 0007, "The rewrite", "Where state lives").

mod open;
mod pair;
mod serving;

use std::collections::BTreeMap;

use verbatim_protocol::peer::{
    Id, NodeWindow, PeerGeneration, ProcessKey, ProcessRun, RequestNumber, Time,
};
use verbatim_rule_types::WindowRules;

use crate::core::NotSend;
use crate::machinery::jobs::tickets::Due;
use crate::machinery::reducer::Effect;
use crate::machinery::requests::{Awaited, Ended, Ending, RunRequests, Waiting};
use verbatim_model::Pid;
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::ReaderOutpostTell;

pub use open::{ChildKind, LaunchTicket, Open, Sending};
pub use pair::ToChild;
pub(in crate::machinery) use pair::{Pair, Paired};
pub use serving::{Peers, Serving};

/// A process Core asks, one of the children its shell launches.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Peer {
    /// The focus listener.
    Listener,
    /// The outpost of one run of an application.
    Outpost(ProcessRun),
    /// An outpost kept ready with no program, to be given the next program
    /// opened, so its first focus does not wait for an outpost to start.
    UnassignedOutpost,
}

impl Peer {
    /// The program whose objects it reads, each in its turn; `None` for the
    /// listener, which reads them all, and for an outpost with no program.
    /// It is not its window's process, which differs for a console, so only
    /// a reader's peer and an event give one.
    pub(in crate::machinery) const fn program(self) -> Option<ProcessKey> {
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
        reducer: &crate::machinery::reducer::Reducer,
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
/// it opened the program, or as Core's shell read Core's own at its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Integrity {
    /// The level, a mandatory label's relative identifier.
    Level(u32),
    /// Its token could not be read.
    Unreadable,
}

/// Where a child lives: one address has at most one child. An outpost of
/// the pool has none, and no request of a job goes to one, so the queue
/// report names a request's peer by its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::machinery) enum Address {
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
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Child {
    pub(super) generation: PeerGeneration,
    pub(in crate::machinery) state: ChildState,
}

/// Where a child stands.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum ChildState {
    /// It is being started: what it is asked waits for it to be up.
    Starting {
        requests: Waiting,
        /// When it is given up if it is not up.
        deadline: Deadline,
        launch: Launch,
    },
    /// It takes requests.
    Up {
        link: RunRequests,
        /// Its own process.
        child: Pid,
        /// Its pipe.
        open: Open,
    },
    /// Its pipe is closed, and its exit awaited.
    Ending(Closing),
}

/// A time Core gives something up at, with the timer that fires then.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Deadline {
    pub(super) at: Time,
    pub(super) _timer: Due,
}

/// How far a starting child's launch has come.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Launch {
    /// Its program is being opened, the shell's next input.
    Opening,
    /// Its process is being started. Which pair's messages it is written,
    /// and whether it is owed its program, is where it is held: an outpost
    /// at a program's address is written its program as it runs.
    Pending,
    /// Its process runs, and is asked whether it is up.
    Launched(Box<Launched>),
}

/// A child whose process runs, before its first `Ping` is answered: its
/// link holds that `Ping`, the request its life is probed by.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Launched {
    pub(in crate::machinery) child: Pid,
    /// Its pipe.
    pub(super) open: Open,
    /// Its first `Ping`, and its messages, counted from its first.
    pub(super) link: RunRequests,
}

/// An ending child.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Closing {
    /// When its pipe ended, the time its failure is counted at.
    pub(super) ended: Time,
    pub(super) bound: Bound,
}

/// What an ending child waits for.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Bound {
    /// Its exit, until the shutdown limit, when it is ended.
    Closed { _until: Due },
    /// Its exit after Core's shell ended it, until a bound past which no
    /// thread of it runs.
    Terminated { _until: Due },
}

impl Child {
    /// Its link and its open pipe, from its launch until its pipe's end.
    pub(super) fn sending(&mut self) -> Option<(&mut RunRequests, &Open)> {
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
    pub(super) fn linked(&mut self) -> Option<&mut RunRequests> {
        self.sending().map(|(link, _)| link)
    }

    pub(in crate::machinery) const fn ending(&self) -> bool {
        matches!(self.state, ChildState::Ending(_))
    }

    /// Every request asked of it that has not ended, those sent first.
    fn awaited(&self) -> impl Iterator<Item = Awaited<'_>> {
        let (sent, waiting) = match &self.state {
            ChildState::Up { link, .. } => (Some(link), None),
            ChildState::Starting {
                requests,
                launch: Launch::Launched(launched),
                ..
            } => (Some(&launched.link), Some(requests)),
            ChildState::Starting { requests, .. } => (None, Some(requests)),
            ChildState::Ending(_) => (None, None),
        };
        let sent = sent.into_iter().flat_map(RunRequests::awaited);
        sent.chain(waiting.into_iter().flat_map(Waiting::awaited))
    }

    /// Ends the request `number`, if it is asked of it.
    fn end(&mut self, number: RequestNumber, ending: Ending<'_>) -> Option<Ended> {
        match &mut self.state {
            ChildState::Up { link, .. } => link.end(number, ending),
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } if launched.link.has(number) => launched.link.end(number, ending),
            ChildState::Starting { requests, .. } => requests.end(number, ending),
            ChildState::Ending(_) => None,
        }
    }
}

/// An outpost of the pool that is up, taken out of it: Core may only give
/// it a program, or put it back.
#[derive(Debug)]
pub(super) struct Pooled {
    generation: PeerGeneration,
    link: RunRequests,
    child: Pid,
    open: Open,
}

impl Pooled {
    /// It as the child it was.
    fn into_child(self) -> Child {
        let Self {
            generation,
            link,
            child,
            open,
        } = self;
        Child {
            generation,
            state: ChildState::Up { link, child, open },
        }
    }
}

/// The reducer's children: the listener, each program's outpost by its
/// program's run, so that an address has at most one child by construction,
/// and the outposts with no program, the pool, by generation. Which of them
/// holds a child is the one fact of which pair's messages it is written.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Links {
    listener: Option<Child>,
    #[serde(with = "crate::machinery::saved::pairs")]
    outposts: BTreeMap<ProcessRun, Child>,
    pool: BTreeMap<PeerGeneration, Child>,
    _not_send: NotSend,
}

impl Links {
    /// The child at `address`.
    fn at(&self, address: Address) -> Option<&Child> {
        match address {
            Address::Listener => self.listener.as_ref(),
            Address::Outpost(run) => self.outposts.get(&run),
        }
    }

    /// Takes the child at `address` out.
    fn take_at(&mut self, address: Address) -> Option<Child> {
        match address {
            Address::Listener => self.listener.take(),
            Address::Outpost(run) => self.outposts.remove(&run),
        }
    }

    /// Every child with an address, the listener first.
    fn addressed(&self) -> impl Iterator<Item = (Address, &Child)> {
        let listener = self.listener.iter().map(|child| (Address::Listener, child));
        let outposts = self.outposts.iter();
        listener.chain(outposts.map(|(run, child)| (Address::Outpost(*run), child)))
    }

    /// Starts `child` at `peer`'s address, which the caller has found empty,
    /// or in the pool.
    pub(super) fn start(&mut self, peer: Peer, child: Child) {
        match Address::of(peer) {
            Some(Address::Listener) => self.listener = Some(child),
            Some(Address::Outpost(run)) => {
                self.outposts.insert(run, child);
            }
            None => {
                self.pool.insert(child.generation, child);
            }
        }
    }

    /// Whether `peer`'s address holds a child, in any state.
    pub(super) fn holds(&self, peer: Peer) -> bool {
        Address::of(peer).is_some_and(|address| self.at(address).is_some())
    }

    /// The child of `generation`, with its peer.
    pub(in crate::machinery) fn child(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(Peer, &mut Child)> {
        self.all_mut()
            .find(|(_, child)| child.generation == generation)
    }

    /// Takes the child of `generation` out, with its peer.
    pub(super) fn remove(&mut self, generation: PeerGeneration) -> Option<(Peer, Child)> {
        if let Some(child) = self.pool.remove(&generation) {
            return Some((Peer::UnassignedOutpost, child));
        }
        let (peer, _) = self.child(generation)?;
        let child = self.take_at(Address::of(peer)?)?;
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
        let (address, at) = self
            .addressed()
            .find_map(|(address, child)| Some((address, ended(child)?)))?;
        self.take_at(address);
        Some((address.peer(), at))
    }

    /// Takes the oldest outpost of the pool that is up out of it, to be
    /// given a program: the search takes each child out oldest first, and
    /// puts back those it passes, which are not up.
    pub(super) fn take_unassigned(&mut self) -> Option<Pooled> {
        let mut passed = Vec::new();
        let found = loop {
            let Some((_, Child { generation, state })) = self.pool.pop_first() else {
                break None;
            };
            match state {
                ChildState::Up { link, child, open } => {
                    break Some(Pooled {
                        generation,
                        link,
                        child,
                        open,
                    });
                }
                state @ (ChildState::Starting { .. } | ChildState::Ending(_)) => {
                    passed.push((generation, Child { generation, state }));
                }
            }
        };
        self.pool.extend(passed);
        found
    }

    /// Gives the outpost `pooled` the program `run`, whose address the caller
    /// has found empty, with `rules`: the assignment is written now,
    /// before any request, and it becomes the child at that program's address,
    /// so the program written and the address it is kept at are one. Gives its
    /// generation.
    pub(super) fn assign(
        &mut self,
        pooled: Pooled,
        (run, rules): (ProcessRun, WindowRules),
        effects: &mut Vec<Effect>,
    ) -> PeerGeneration {
        let assignment = ToChild::assignment(run, rules);
        pooled.open.send(effects, assignment, None);
        let child = pooled.into_child();
        let generation = child.generation;
        self.outposts.insert(run, child);
        generation
    }

    /// Puts `pooled` back in the pool, its open pipe kept.
    pub(super) fn put_back(&mut self, pooled: Pooled) {
        let child = pooled.into_child();
        self.pool.insert(child.generation, child);
    }

    /// Whether the child of `generation` is an outpost of the pool.
    #[cfg(test)]
    pub(in crate::machinery) fn pooled(&self, generation: PeerGeneration) -> bool {
        self.pool.contains_key(&generation)
    }

    /// How many outposts the pool holds, in any state, and how many of them
    /// are up.
    pub(in crate::machinery) fn pool(&self) -> (usize, usize) {
        let pool = self.pool.values();
        let up = pool.filter(|child| matches!(child.state, ChildState::Up { .. }));
        (self.pool.len(), up.count())
    }

    /// Whether `peer`'s child is up.
    pub(super) fn is_up(&self, peer: Peer) -> bool {
        let child = Address::of(peer).and_then(|address| self.at(address));
        child.is_some_and(|child| matches!(child.state, ChildState::Up { .. }))
    }

    /// The generations of the children starting with their launch out,
    /// whose tickets a restore gives back ([`crate::machinery::reducer::Restored`]).
    pub(in crate::machinery) fn launches_pending(&self) -> Vec<PeerGeneration> {
        let pending = self.all().filter(|child| {
            matches!(
                child.state,
                ChildState::Starting {
                    launch: Launch::Pending,
                    ..
                }
            )
        });
        pending.map(|child| child.generation).collect()
    }

    fn all(&self) -> impl Iterator<Item = &Child> {
        let addressed = self.listener.iter().chain(self.outposts.values());
        addressed.chain(self.pool.values())
    }

    /// The same, each with its peer.
    fn all_mut(&mut self) -> impl Iterator<Item = (Peer, &mut Child)> {
        let listener = self.listener.iter_mut();
        let listener = listener.map(|child| (Peer::Listener, child));
        let outposts = self.outposts.iter_mut();
        let outposts = outposts.map(|(run, child)| (Peer::Outpost(*run), child));
        let pool = self.pool.values_mut();
        let pool = pool.map(|child| (Peer::UnassignedOutpost, child));
        listener.chain(outposts).chain(pool)
    }

    /// Each program's outpost child, by its program's run, with its state.
    pub(in crate::machinery) fn programs(&self) -> impl Iterator<Item = (ProcessRun, &ChildState)> {
        let outposts = self.outposts.iter();
        outposts.map(|(run, child)| (*run, &child.state))
    }

    /// The generation of `peer` that is starting or up, not one ending.
    pub(in crate::machinery) fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        let child = self.at(Address::of(peer)?)?;
        (!child.ending()).then_some(child.generation)
    }

    /// Whether `peer`'s child is ending.
    pub(in crate::machinery) fn ends(&self, peer: Peer) -> bool {
        let child = Address::of(peer).and_then(|address| self.at(address));
        child.is_some_and(Child::ending)
    }

    /// The process of `peer`'s child, once launched and until it ends.
    pub(in crate::machinery) fn pid(&self, peer: Peer) -> Option<Pid> {
        match &self.at(Address::of(peer)?)?.state {
            ChildState::Up { child, .. } => Some(*child),
            ChildState::Starting {
                launch: Launch::Launched(launched),
                ..
            } => Some(launched.child),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// Which pair's messages the child `generation` is written, from its
    /// launch until its pipe's end.
    pub(in crate::machinery) fn pair(&mut self, generation: PeerGeneration) -> Option<Pair> {
        let (peer, child) = self.child(generation)?;
        child.linked().map(|_| Pair::of(peer))
    }

    /// The generation `generation`, once up.
    pub(in crate::machinery) fn up(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<&mut RunRequests> {
        match &mut self.child(generation)?.1.state {
            ChildState::Up { link, .. } => Some(link),
            ChildState::Starting { .. } | ChildState::Ending(_) => None,
        }
    }

    /// The link of `generation`, from its launch until its pipe's end.
    pub(in crate::machinery) fn linked(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<&mut RunRequests> {
        self.child(generation)?.1.linked()
    }

    /// The child `generation`'s pair, its link and its open pipe, through
    /// which alone a message is sent it, from its launch until its pipe's
    /// end.
    pub(in crate::machinery) fn sending(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(Pair, &mut RunRequests, &Open)> {
        let (peer, child) = self.child(generation)?;
        let (link, open) = child.sending()?;
        Some((Pair::of(peer), link, open))
    }

    /// Every generation that is up.
    pub(in crate::machinery) fn all_up(
        &mut self,
    ) -> impl Iterator<Item = (PeerGeneration, &mut RunRequests)> {
        self.all_mut()
            .filter_map(|(_, child)| match &mut child.state {
                ChildState::Up { link, .. } => Some((child.generation, link)),
                ChildState::Starting { .. } | ChildState::Ending(_) => None,
            })
    }

    /// Every child a message can be sent, as [`Links::sending`] gives one.
    pub(in crate::machinery) fn all_sending(
        &mut self,
    ) -> impl Iterator<Item = (Pair, &mut RunRequests, &Open)> {
        self.all_mut().filter_map(|(peer, child)| {
            let (link, open) = child.sending()?;
            Some((Pair::of(peer), link, open))
        })
    }

    /// The requests a check judges, with their windows.
    pub(in crate::machinery) fn judged(&self) -> Vec<(RequestNumber, NodeWindow)> {
        self.requests()
            .filter_map(|each| Some((each.number, each.window?.clone())))
            .collect()
    }

    /// The ids of each generation's objects Core holds.
    pub(in crate::machinery) fn held(&self) -> Vec<(PeerGeneration, Vec<Id>)> {
        let children = self.all();
        children
            .filter_map(|child| match &child.state {
                ChildState::Up { link, .. } => {
                    Some((child.generation, link.ids().into_iter().collect()))
                }
                ChildState::Starting { .. } | ChildState::Ending(_) => None,
            })
            .collect()
    }

    /// Ends the request `number`, if it is out or waits to be sent.
    pub(in crate::machinery) fn end(
        &mut self,
        number: RequestNumber,
        ending: Ending<'_>,
    ) -> Option<Ended> {
        let asked = |child: &Child| child.awaited().any(|each| each.number == number);
        let (_, child) = self.all_mut().find(|(_, child)| asked(child))?;
        child.end(number, ending)
    }

    /// Drops the request `number`, which nobody awaits any more.
    pub(in crate::machinery) fn let_go(&mut self, number: RequestNumber) {
        for (_, child) in self.all_mut() {
            let let_go = match &mut child.state {
                ChildState::Up { link, .. } => link.let_go(number),
                // What its process was sent is its `Ping`, which the reducer
                // awaits.
                ChildState::Starting { requests, .. } => requests.let_go(number),
                ChildState::Ending(_) => false,
            };
            if let_go {
                return;
            }
        }
    }

    /// The request `number`, out or waiting to be sent, with the address of
    /// the child it is asked of; `None` when it is neither. An outpost of
    /// the pool is asked nothing a job awaits (`Address::of`).
    pub(in crate::machinery) fn asked_of(
        &self,
        number: RequestNumber,
    ) -> Option<(Address, Awaited<'_>)> {
        self.addressed().find_map(|(address, child)| {
            let asked = child.awaited().find(|each| each.number == number)?;
            Some((address, asked))
        })
    }

    /// Every request out or waiting to be sent.
    pub(in crate::machinery) fn requests(&self) -> impl Iterator<Item = Awaited<'_>> {
        self.all().flat_map(Child::awaited)
    }

    /// The generation of every child, starting, up or ending.
    pub(in crate::machinery) fn generations(&self) -> Vec<PeerGeneration> {
        self.all().map(|child| child.generation).collect()
    }

    /// Whether the child `generation` is starting with its launch not yet
    /// answered.
    pub(in crate::machinery) fn launching(&mut self, generation: PeerGeneration) -> bool {
        self.child(generation).is_some_and(|(_, child)| {
            matches!(
                child.state,
                ChildState::Starting {
                    launch: Launch::Pending,
                    ..
                }
            )
        })
    }

    /// The process of the child `generation`, once launched and until it
    /// ends.
    pub(in crate::machinery) fn pid_of(&self, generation: PeerGeneration) -> Option<Pid> {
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
    pub(in crate::machinery) fn unsettled(&self) -> usize {
        let children = self.all();
        children
            .filter(|child| !matches!(child.state, ChildState::Up { .. }))
            .count()
    }
}
