//! The one list of what features add to Core
//! (`docs/design/rewrite/design.md`, "The features list"). No feature is
//! built yet: [`probe`] stands in their place.

pub mod probe;

use verbatim_model::peer::{EndCause, Item};
use verbatim_names_ids::NamesIds;

use crate::machinery::cx::Cx;
use crate::machinery::links::Peer;
use crate::machinery::peers;
use crate::machinery::queue::{Arrival, EndedWaiting, Entry, Foreground, QueueView, Running, Stay};
use crate::machinery::tickets::Wake;
use crate::machinery::turn::EndCx;

/// A job to queue.
#[derive(Debug)]
#[must_use]
pub enum Job {
    /// What becomes of a peer.
    Peers(peers::Job),
    /// A probe's.
    Probe(probe::Job),
}

/// Where a job waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, NamesIds)]
pub enum Stage {
    /// A probe's.
    Probe(probe::Stage),
}

/// A record that holds a request or a time, or awaits an utterance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, NamesIds)]
pub enum RecordKey {
    /// Whether a peer is served.
    Peer(Peer),
    /// The probe's record.
    Probe,
}

/// The features' records.
#[derive(Debug, Default, NamesIds)]
pub struct Features {
    pub(crate) probe: probe::Probe,
}

/// Implements [`Entry`] for [`Job`] by each variant's own.
macro_rules! entries {
    ($($feature:ident),+ $(,)?) => {
        impl Entry for Job {
            fn arrive(&self, queue: &QueueView<'_>) -> Arrival {
                match self { $( Self::$feature(job) => job.arrive(queue), )+ }
            }

            fn foreground_changed(&self, foreground: &Foreground) -> Stay {
                match self { $( Self::$feature(job) => job.foreground_changed(foreground), )+ }
            }

            fn ended_waiting(self, why: EndedWaiting, cx: &mut EndCx<'_>) {
                match self { $( Self::$feature(job) => job.ended_waiting(why, cx), )+ }
            }

            fn run(self, cx: Cx) -> Running {
                match self { $( Self::$feature(job) => job.run(cx), )+ }
            }
        }
    };
}

entries!(Peers, Probe);

impl Job {
    /// Whether this job, waiting, makes `cause` hold.
    #[must_use]
    pub fn raises(&self, cause: EndCause) -> bool {
        match self {
            Self::Peers(_) => false,
            Self::Probe(job) => job.raises(cause),
        }
    }
}

impl Stage {
    /// What may withdraw the request waited for at this stage.
    #[must_use]
    pub const fn ends_on(self) -> &'static [EndCause] {
        match self {
            Self::Probe(stage) => stage.ends_on(),
        }
    }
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
