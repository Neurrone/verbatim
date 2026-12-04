//! The one list of what features add to Core
//! (`docs/design/rewrite/design.md`, "The features list"). No feature is
//! built yet: [`probe`] stands in their place.

pub mod probe;

use verbatim_model::peer::{IdRef, Item, Node};

use crate::machinery::cx::Cx;
use crate::machinery::links::Peer;
use crate::machinery::peers;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::tickets::Wake;

/// A job to queue.
#[derive(Debug)]
#[must_use]
pub enum Job {
    /// What becomes of a peer.
    Peers(peers::Job),
    /// A probe's.
    Probe(probe::Job),
}

/// A record that holds a request or a time, or awaits an utterance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKey {
    /// Whether a peer is served.
    Peer(Peer),
    /// The probe's record.
    Probe,
}

/// The features' records.
#[derive(Debug, Default)]
pub struct Features {
    /// The probe's record.
    pub probe: probe::Probe,
}

impl Features {
    /// The announced focus.
    pub(crate) const fn focus(&self) -> Option<&IdRef<Node>> {
        self.probe.node()
    }
}

/// Implements [`Entry`] for [`Job`] by each variant's own.
macro_rules! entries {
    ($($feature:ident),+ $(,)?) => {
        impl Entry for Job {
            fn name(&self) -> &'static str {
                match self { $( Self::$feature(job) => job.name(), )+ }
            }

            fn run(self, cx: Cx) -> Running {
                match self { $( Self::$feature(job) => job.run(cx), )+ }
            }
        }
    };
}

entries!(Peers, Probe);

/// The jobs that change each fact of each feature's record, by which the
/// simulator finds a value carried across a pump.
#[cfg(feature = "sim")]
pub(crate) fn disturbances() -> [Job; 1] {
    [probe::disturbance().into()]
}

/// The job of a follow's item; `None` for one no feature takes.
pub(crate) fn told(item: Item) -> Option<Job> {
    match item {
        Item::Event(tell) => Some(Job::Probe(probe::told(*tell))),
        Item::ProcessExited { pid } => Some(Job::Peers(peers::Job::Exited(pid))),
        _ => None,
    }
}

/// The job that takes a record's wake.
pub(crate) fn wake(wake: Wake, cx: Cx) -> Running {
    match wake.key() {
        RecordKey::Peer(peer) => Box::pin(peers::wake(peer, wake, cx)),
        RecordKey::Probe => Box::pin(probe::wake(wake, cx)),
    }
}
