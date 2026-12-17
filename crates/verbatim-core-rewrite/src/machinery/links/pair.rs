//! Each pair of peers' messages: what Core may send each kind of reader, and
//! what comes back.

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::{Batch, ListenerBatch, Results, Vitals};
use verbatim_protocol::peer::{
    Addressed, Ask, Assignment, Cancel, Follow, HeldView, ListenerAsk, ListenerResult, OutpostAsk,
    OutpostResult, PeerGeneration, ProcessRun, RequestNumber, Taken, Time, ToAssignedOutpost,
    ToListener, ToUnassignedOutpost,
};

use super::open::Open;
use super::{Integrity, Peer};
use crate::machinery::reducer::Effect;

/// A child's facts, its typestate: what Core may write to it, and what it
/// has written (`docs/design/protocol.md`, change 2).
#[derive(Debug)]
pub(crate) enum ChildFacts {
    /// The listener.
    Listener,
    /// An outpost with no program.
    Unassigned(UnassignedOutpost),
    /// An outpost Core writes its program to at its launch, or has written
    /// it to: the assignment is owed while it starts, and written as it runs.
    Assigned(AssignedOutpost),
}

/// What a job asks a reader, naming what Core holds, before the reader is
/// found: one plan for every pair.
#[derive(Debug)]
pub(crate) enum Question {
    /// Steps from the shared list.
    Steps(Batch),
    /// Follow a node, an outpost's standing ask.
    Follow(Follow),
}

impl Question {
    /// The question turned to the run `run`, with what it held
    /// ([`Addressed::to`]).
    pub(in crate::machinery) fn to(self, run: PeerGeneration) -> (Asking, Taken) {
        match self {
            Self::Steps(batch) => {
                let (batch, taken) = Addressed::to(run, batch);
                (Asking::Steps(batch), taken)
            }
            Self::Follow(follow) => {
                let (follow, taken) = Addressed::to(run, follow);
                (Asking::Follow(follow), taken)
            }
        }
    }
}

/// A [`Question`] turned to the run it goes to, then into its pair's
/// message, by the pair the reader's address names
/// (`docs/design/protocol.md`, change 3). Core's own asks, a `Ping` and a
/// `Barrier`, are made as their pair's message from the start, so that none
/// can name a pair that does not take it.
#[derive(Debug)]
pub(crate) enum Asking {
    /// Steps from the shared list.
    Steps(Addressed<Batch>),
    /// Follow a node, an outpost's standing ask.
    Follow(Addressed<Follow>),
}

/// Which pair a child's messages are of, by its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum Pair {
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
    pub(in crate::machinery) const fn of(peer: Peer) -> Self {
        match peer {
            Peer::Listener => Self::Listener,
            Peer::Outpost(_) => Self::Assigned,
            Peer::UnassignedOutpost => Self::Unassigned,
        }
    }

    /// A job's `asking` as the pair takes it; given back for one the pair
    /// does not take, which is answered `Refused` unsent: a follow of an
    /// object the listener keeps, or anything asked of an unassigned
    /// outpost.
    pub(in crate::machinery) fn ask(self, asking: Asking) -> Result<Paired, Asking> {
        Ok(match (self, asking) {
            (Self::Listener, Asking::Steps(batch)) => {
                Paired::Listener(ListenerAsk::Steps(ListenerBatch::from(batch)))
            }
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
    pub(in crate::machinery) const fn ping(self) -> Paired {
        match self {
            Self::Listener => Paired::Listener(ListenerAsk::Ping),
            Self::Unassigned => Paired::UnassignedPing,
            Self::Assigned => Paired::Assigned(OutpostAsk::Ping),
        }
    }

    /// The message that tells it Core no longer awaits `cancel`'s requests;
    /// `None` for an outpost with no program, which is asked only its
    /// `Ping`s, each ended with it.
    pub(in crate::machinery) fn cancel(self, cancel: Cancel) -> Option<ToChild> {
        match self {
            Self::Listener => Some(ToChild::Listener(ToListener::Cancel(cancel))),
            Self::Assigned => Some(ToChild::Assigned(ToAssignedOutpost::Cancel(cancel))),
            Self::Unassigned => None,
        }
    }

    /// The message that tells it what Core holds of its, `held`; an
    /// outpost with no program holds no ids, so it is told how far Core has
    /// stepped alone.
    pub(in crate::machinery) fn held_view(self, held: HeldView) -> ToChild {
        match self {
            Self::Listener => ToChild::Listener(ToListener::HeldView(held)),
            Self::Unassigned => ToChild::Unassigned(ToUnassignedOutpost::Handled(held.handled)),
            Self::Assigned => ToChild::Assigned(ToAssignedOutpost::HeldView(held)),
        }
    }
}

/// An ask as its pair takes it, before its number and held view.
#[derive(Debug)]
pub(in crate::machinery) enum Paired {
    /// The listener's.
    Listener(ListenerAsk),
    /// An outpost's with no program: a `Ping`, the one ask it takes.
    UnassignedPing,
    /// An outpost's with its program.
    Assigned(OutpostAsk),
}

impl Paired {
    /// The request `number`, with its deadline, the trace of the work that
    /// asks it and what Core holds of the child's.
    pub(in crate::machinery) fn message(
        self,
        number: RequestNumber,
        deadline: Option<Time>,
        held: HeldView,
        trace: TraceId,
    ) -> ToChild {
        match self {
            Self::Listener(ask) => ToChild::Listener(ToListener::Ask(Ask {
                number,
                deadline,
                held,
                trace,
                ask,
            })),
            Self::UnassignedPing => ToChild::Unassigned(ToUnassignedOutpost::Ping {
                number,
                deadline,
                handled: held.handled,
                trace,
            }),
            Self::Assigned(ask) => ToChild::Assigned(ToAssignedOutpost::Ask(Ask {
                number,
                deadline,
                held,
                trace,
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

    /// The trace of the work it asks for, `None` when it asks none.
    #[must_use]
    pub const fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Listener(ToListener::Ask(Ask { trace, .. }))
            | Self::Unassigned(ToUnassignedOutpost::Ping { trace, .. })
            | Self::Assigned(ToAssignedOutpost::Ask(Ask { trace, .. })) => Some(*trace),
            Self::Listener(_) | Self::Unassigned(_) | Self::Assigned(_) => None,
        }
    }

    /// The assignment of `program` to an outpost, which it takes in its
    /// unassigned state, before any request.
    pub(in crate::machinery) const fn assignment(program: ProcessRun) -> Self {
        Self::Unassigned(ToUnassignedOutpost::Assign(Assignment { program }))
    }
}

/// What a child's request ended with, of any pair, as Core reads it.
#[derive(Debug)]
pub(crate) enum Replied {
    /// Steps' outcomes.
    Steps(Results),
    /// How the child is.
    Pong(Vitals),
    /// The child has no work left, which Core never asks.
    Idle,
}

impl From<ListenerResult> for Replied {
    fn from(result: ListenerResult) -> Self {
        match result {
            ListenerResult::Steps(results) => Self::Steps(results),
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
    pub(in crate::machinery) fn assign(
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
    pub(in crate::machinery) const fn owed(integrity: Integrity) -> Self {
        Self { integrity }
    }

    /// Its program's integrity level.
    pub(in crate::machinery) const fn integrity(&self) -> Integrity {
        self.integrity
    }
}

#[cfg(test)]
mod pair_tests {
    use std::collections::BTreeSet;

    use verbatim_protocol::peer::{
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
                verbatim_protocol::peer::fixtures::request(1),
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
