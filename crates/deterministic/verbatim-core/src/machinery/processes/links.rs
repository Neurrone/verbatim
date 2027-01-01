//! The peers Core asks: its child for each, whose life is one value (`child`)
//! and holds the requests asked of it ([`requests`](crate::machinery::requests)), and Core's own view
//! of which are served (ADR 0007, "The rewrite", "Where state lives").

mod child;
mod open;
mod pair;
mod serving;

use std::collections::BTreeMap;

use verbatim_protocol::peer::{Id, PeerGeneration, ProcessKey, ProcessRun, RequestNumber};

use crate::core::NotSend;
use crate::machinery::requests::{Backlog, Ended, Ending, Pair, RunRequests, Unended};
use verbatim_model::Pid;
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::ReaderOutpostTell;

pub(in crate::machinery) use child::{
    Bound, Child, ChildProcess, ChildState, Closing, Deadline, Launch,
};
pub use open::{ChildKind, LaunchTicket, Open};
pub use pair::ToChild;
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
    /// The child at `peer`'s address; an outpost of the pool has none.
    fn at(&self, peer: Peer) -> Option<&Child> {
        match peer {
            Peer::Listener => self.listener.as_ref(),
            Peer::Outpost(run) => self.outposts.get(&run),
            Peer::UnassignedOutpost => None,
        }
    }

    /// Every child with an address, the listener first.
    fn addressed(&self) -> impl Iterator<Item = (Address, &Child)> {
        let listener = self.listener.iter().map(|child| (Address::Listener, child));
        let outposts = self.outposts.iter();
        listener.chain(outposts.map(|(run, child)| (Address::Outpost(*run), child)))
    }

    /// Every child, those with an address first.
    fn all(&self) -> impl Iterator<Item = &Child> {
        let addressed = self.addressed().map(|(_, child)| child);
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

    /// The child of `generation`, with its peer.
    pub(in crate::machinery) fn child(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(Peer, &mut Child)> {
        self.all_mut()
            .find(|(_, child)| child.generation == generation)
    }

    // A child's life.

    /// Keeps the child `generation`, now in `state`, at `peer`'s address, which
    /// holds no other, or in the pool.
    pub(in crate::machinery) fn put(
        &mut self,
        peer: Peer,
        generation: PeerGeneration,
        state: ChildState,
    ) {
        let child = Child { generation, state };
        match peer {
            Peer::Listener => self.listener = Some(child),
            Peer::Outpost(run) => {
                self.outposts.insert(run, child);
            }
            Peer::UnassignedOutpost => {
                self.pool.insert(generation, child);
            }
        }
    }

    /// Takes the child of `generation` out as `news` of it says, with its
    /// peer; `None`, and it is left as it was, when none is of that
    /// generation or it is in another state than the news is of.
    pub(in crate::machinery) fn take<T>(
        &mut self,
        generation: PeerGeneration,
        news: impl FnOnce(ChildState) -> Result<T, ChildState>,
    ) -> Option<(Peer, T)> {
        let (peer, _) = self.child(generation)?;
        let child = match peer {
            Peer::Listener => self.listener.take(),
            Peer::Outpost(run) => self.outposts.remove(&run),
            Peer::UnassignedOutpost => self.pool.remove(&generation),
        };
        match news(child?.state) {
            Ok(held) => Some((peer, held)),
            Err(state) => {
                self.put(peer, generation, state);
                None
            }
        }
    }

    /// Gives the oldest outpost of the pool that is up the program `run`, whose
    /// address holds no child: its generation and its pipe, which the
    /// program is to be written to before any request. `None` with none up.
    #[must_use = "the outpost is written its program"]
    pub(in crate::machinery) fn assign(
        &mut self,
        run: ProcessRun,
    ) -> Option<(PeerGeneration, &Open)> {
        let mut pool = self.pool.values();
        let generation = pool.find(|child| child.up().is_some())?.generation;
        let child = self.pool.remove(&generation)?;
        self.outposts.insert(run, child);
        let (_, _, open) = self.sending(generation)?;
        Some((generation, open))
    }

    // Which children there are.

    /// Whether `peer`'s address holds a child, in any state.
    pub(in crate::machinery) fn holds(&self, peer: Peer) -> bool {
        self.at(peer).is_some()
    }

    /// Whether `peer`'s child is up.
    pub(in crate::machinery) fn is_up(&self, peer: Peer) -> bool {
        self.at(peer).is_some_and(|child| child.up().is_some())
    }

    /// The generation of `peer` that is starting or up, not one ending.
    pub(in crate::machinery) fn serving(&self, peer: Peer) -> Option<PeerGeneration> {
        let child = self.at(peer)?;
        (!child.ending()).then_some(child.generation)
    }

    /// The process of `peer`'s child, once launched and until it ends.
    pub(in crate::machinery) fn pid(&self, peer: Peer) -> Option<Pid> {
        self.at(peer)?.pid()
    }

    /// The process of the child `generation`, once launched and until it
    /// ends.
    pub(in crate::machinery) fn pid_of(&self, generation: PeerGeneration) -> Option<Pid> {
        self.all()
            .find(|child| child.generation == generation)?
            .pid()
    }

    /// Whether the child of `generation` is an outpost of the pool.
    #[cfg(test)]
    pub(in crate::machinery) fn pooled(&self, generation: PeerGeneration) -> bool {
        self.pool.contains_key(&generation)
    }

    /// How many outposts the pool holds, in any state, and how many of them
    /// are up.
    pub(in crate::machinery) fn pool(&self) -> (usize, usize) {
        let up = self.pool.values().filter_map(Child::up);
        (self.pool.len(), up.count())
    }

    /// The generations of the children starting with their launch out,
    /// whose tickets a restore gives back ([`crate::machinery::reducer::Restored`]).
    pub(in crate::machinery) fn launches_pending(&self) -> Vec<PeerGeneration> {
        let pending = self.all().filter(|child| child.launching());
        pending.map(|child| child.generation).collect()
    }

    /// The generation of every child, starting, up or ending.
    pub(in crate::machinery) fn generations(&self) -> Vec<PeerGeneration> {
        self.all().map(|child| child.generation).collect()
    }

    /// Each program's outpost child, by its program's run, with its state.
    pub(in crate::machinery) fn programs(&self) -> impl Iterator<Item = (ProcessRun, &ChildState)> {
        let outposts = self.outposts.iter();
        outposts.map(|(run, child)| (*run, &child.state))
    }

    /// How many children are starting or ending, which the harness's idle
    /// report counts.
    pub(in crate::machinery) fn unsettled(&self) -> usize {
        self.all().filter(|child| child.up().is_none()).count()
    }

    // What they are asked.

    /// What waits for the child `generation`, while it starts.
    pub(in crate::machinery) fn waiting(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<&mut Backlog> {
        self.child(generation)?.1.parts_mut().1
    }

    /// The link of `generation`, from its launch until its pipe's end.
    pub(in crate::machinery) fn linked(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<&mut RunRequests> {
        self.sending(generation).map(|(_, link, _)| link)
    }

    /// Which pair's messages the child `generation` is written, from its
    /// launch until its pipe's end.
    pub(in crate::machinery) fn pair(&mut self, generation: PeerGeneration) -> Option<Pair> {
        self.sending(generation).map(|(pair, ..)| pair)
    }

    /// The child `generation`'s pair, its link and its open pipe, through
    /// which alone a message is sent it, from its launch until its pipe's
    /// end.
    pub(in crate::machinery) fn sending(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(Pair, &mut RunRequests, &Open)> {
        let (peer, child) = self.child(generation)?;
        let run = child.parts_mut().0?;
        Some((Pair::of(peer), &mut run.link, &run.open))
    }

    /// Every child a message can be sent, as [`Links::sending`] gives one.
    pub(in crate::machinery) fn all_sending(
        &mut self,
    ) -> impl Iterator<Item = (Pair, &mut RunRequests, &Open)> {
        self.all_mut().filter_map(|(peer, child)| {
            let run = child.parts_mut().0?;
            Some((Pair::of(peer), &mut run.link, &run.open))
        })
    }

    /// The link of `generation`, once it is up.
    pub(in crate::machinery) fn up(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<&mut RunRequests> {
        let mut up = self.all_up();
        up.find_map(|(each, link)| (each == generation).then_some(link))
    }

    /// Every generation that is up.
    pub(in crate::machinery) fn all_up(
        &mut self,
    ) -> impl Iterator<Item = (PeerGeneration, &mut RunRequests)> {
        self.all_mut()
            .filter_map(|(_, child)| match &mut child.state {
                ChildState::Up(run) => Some((child.generation, &mut run.link)),
                ChildState::Starting { .. } | ChildState::Ending(_) => None,
            })
    }

    /// The ids of each generation's objects Core holds.
    pub(in crate::machinery) fn held(&self) -> Vec<(PeerGeneration, Vec<Id>)> {
        let ids = |child: &Child| {
            let ids = child.up()?.link.ids();
            Some((child.generation, ids.into_iter().collect()))
        };
        self.all().filter_map(ids).collect()
    }

    /// Ends the request `number`, if it is out or waits to be sent.
    pub(in crate::machinery) fn end(
        &mut self,
        number: RequestNumber,
        ending: Ending,
    ) -> Option<Ended> {
        self.all_mut()
            .find_map(|(_, child)| child.end(number, ending))
    }

    /// Drops the request `number`, which nobody awaits any more.
    pub(in crate::machinery) fn let_go(&mut self, number: RequestNumber) {
        self.all_mut().any(|(_, child)| child.let_go(number));
    }

    /// Every request out or waiting to be sent.
    pub(in crate::machinery) fn requests(&self) -> impl Iterator<Item = Unended<'_>> {
        self.all().flat_map(Child::unended)
    }

    /// The request `number`, out or waiting to be sent, with the address of
    /// the child it is asked of; `None` when it is neither. An outpost of
    /// the pool is asked nothing a job awaits ([`Address`]).
    pub(in crate::machinery) fn asked_of(
        &self,
        number: RequestNumber,
    ) -> Option<(Address, Unended<'_>)> {
        self.addressed().find_map(|(address, child)| {
            let asked = child.unended().find(|each| each.number == number)?;
            Some((address, asked))
        })
    }
}
