//! Each pair of peers' messages: what Core may send each kind of reader, and
//! what comes back.

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::Batch;
use verbatim_protocol::peer::recording::ToReader;
use verbatim_protocol::peer::{
    Addressed, Ask, Assignment, Cancel, Follow, HeldView, ListenerAsk, OutpostAsk, ProcessRun,
    RequestHead, RequestNumber, ToAssignedOutpost, ToListener, ToUnassignedOutpost,
    ToUnstartedListener,
};
use verbatim_rule_types::WindowRules;

use super::Peer;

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

    /// A job's steps as the pair takes them; `None` for an unassigned outpost,
    /// which takes none.
    pub(in crate::machinery) fn steps(self, steps: Addressed<Batch>) -> Option<Paired> {
        match self {
            Self::Listener => Some(Paired::Listener(ListenerAsk::Steps(steps.into()))),
            Self::Assigned => Some(Paired::Assigned(OutpostAsk::Steps(steps))),
            Self::Unassigned => None,
        }
    }

    /// A job's follow as the pair takes it; `None` for one that takes none: an
    /// unassigned outpost, and the listener, of an object it keeps.
    pub(in crate::machinery) fn follow(self, follow: Addressed<Follow>) -> Option<Paired> {
        match self {
            Self::Assigned => Some(Paired::Assigned(OutpostAsk::Follow(follow))),
            Self::Listener | Self::Unassigned => None,
        }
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
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Paired {
    /// The listener's.
    Listener(ListenerAsk),
    /// An outpost's with no program: a `Ping`, the one ask it takes.
    UnassignedPing,
    /// An outpost's with its program.
    Assigned(OutpostAsk),
}

impl Paired {
    /// The request of `head` that asks it, with what Core holds of the child's.
    pub(in crate::machinery) fn message(self, head: RequestHead, held: HeldView) -> ToChild {
        match self {
            Self::Listener(ask) => ToChild::Listener(ToListener::Ask(Ask::new(head, held, ask))),
            Self::UnassignedPing => {
                ToChild::Unassigned(ToUnassignedOutpost::ping(head, held.handled))
            }
            Self::Assigned(ask) => {
                ToChild::Assigned(ToAssignedOutpost::Ask(Ask::new(head, held, ask)))
            }
        }
    }
}

/// A message of Core's to a child, of the pair its place in [`super::Links`] names.
#[derive(Debug)]
pub enum ToChild {
    /// To a listener with no rules yet.
    UnstartedListener(ToUnstartedListener),
    /// To the listener.
    Listener(ToListener),
    /// To an outpost with no program.
    Unassigned(ToUnassignedOutpost),
    /// To an outpost with its program.
    Assigned(ToAssignedOutpost),
    /// To a reader of any kind, by Core's shell: to start or stop recording.
    Recording(ToReader),
}

impl ToChild {
    /// What it carries as every request does, if it asks one.
    #[must_use]
    pub const fn head(&self) -> Option<RequestHead> {
        match self {
            Self::Listener(ToListener::Ask(ask)) => Some(ask.head()),
            Self::Assigned(ToAssignedOutpost::Ask(ask)) => Some(ask.head()),
            Self::Unassigned(message) => message.head(),
            Self::UnstartedListener(_)
            | Self::Listener(_)
            | Self::Assigned(_)
            | Self::Recording(_) => None,
        }
    }

    /// The request it asks, if it asks one.
    #[must_use]
    pub const fn asks(&self) -> Option<RequestNumber> {
        match self.head() {
            Some(head) => Some(head.number),
            None => None,
        }
    }

    /// The trace of the work it asks for, `None` when it asks none.
    #[must_use]
    pub const fn trace(&self) -> Option<TraceId> {
        match self.head() {
            Some(head) => Some(head.trace),
            None => None,
        }
    }

    /// The assignment of `program` to an outpost, with `rules`,
    /// which it takes in its unassigned state, before any request.
    pub(in crate::machinery) const fn assignment(program: ProcessRun, rules: WindowRules) -> Self {
        let assignment = Assignment { program, rules };
        Self::Unassigned(ToUnassignedOutpost::Assign(assignment))
    }
}

#[cfg(test)]
mod pair_tests {
    use std::collections::BTreeSet;

    use verbatim_protocol::peer::{Cancel, CancelReason, Handled, HeldView, ToUnassignedOutpost};

    use super::{Pair, ToChild};

    fn held() -> HeldView {
        HeldView {
            handled: Handled::NoneYet,
            ids: BTreeSet::new(),
        }
    }

    /// An outpost with no program is asked only its `Ping`s, each ended
    /// with it, so it is sent no cancel, and what Core holds of its goes as
    /// how far Core has stepped alone.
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
}
