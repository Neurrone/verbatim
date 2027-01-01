//! Which asks each kind of reader takes.

use verbatim_protocol::peer::batch::Batch;
use verbatim_protocol::peer::{Addressed, Follow, ListenerAsk, OutpostAsk};

/// Which pair a child's messages are of, by its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pair {
    /// The listener's.
    Listener,
    /// An outpost's with no program, which may be asked only how it is.
    Unassigned,
    /// An outpost's with its program.
    Assigned,
}

impl Pair {
    /// A job's steps as the pair takes them; `None` for an unassigned outpost,
    /// which takes none.
    pub(crate) fn steps(self, steps: Addressed<Batch>) -> Option<Paired> {
        match self {
            Self::Listener => Some(Paired::Listener(ListenerAsk::Steps(steps.into()))),
            Self::Assigned => Some(Paired::Assigned(OutpostAsk::Steps(steps))),
            Self::Unassigned => None,
        }
    }

    /// A job's follow as the pair takes it; `None` for one that takes none: an
    /// unassigned outpost, and the listener, of an object it keeps.
    pub(crate) fn follow(self, follow: Addressed<Follow>) -> Option<Paired> {
        match self {
            Self::Assigned => Some(Paired::Assigned(OutpostAsk::Follow(follow))),
            Self::Listener | Self::Unassigned => None,
        }
    }

    /// Its `Ping`, which every pair takes.
    pub(crate) const fn ping(self) -> Paired {
        match self {
            Self::Listener => Paired::Listener(ListenerAsk::Ping),
            Self::Unassigned => Paired::UnassignedPing,
            Self::Assigned => Paired::Assigned(OutpostAsk::Ping),
        }
    }
}

/// An ask as its pair takes it, before its number and held view.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Paired {
    /// The listener's.
    Listener(ListenerAsk),
    /// An outpost's with no program: a `Ping`, the one ask it takes.
    UnassignedPing,
    /// An outpost's with its program.
    Assigned(OutpostAsk),
}
