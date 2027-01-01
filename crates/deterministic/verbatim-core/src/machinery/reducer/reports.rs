//! What the control plane and a dump are told of Core's state.

use verbatim_control_protocol::{
    AskedOf, AskedRequest, CommittedFocus, HeldIds, PendingEntry, QueueReport, WaitsAt,
};
use verbatim_protocol::peer::{PeerGeneration, RequestNumber};

use super::status::Status;
use super::{Readiness, Reducer};
use crate::machinery::jobs::queue::{Front, WaitPoint, Waits};
use crate::machinery::processes::links::Address;

/// What a dump shows of the reducer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// Where the front entry waits.
    front: Option<WaitPoint>,
    /// The request it awaits.
    awaited: Option<RequestNumber>,
    /// Where the jobs paused under it wait, the first to resume first.
    paused: Vec<WaitPoint>,
    /// How many entries wait.
    waiting: usize,
    /// The requests out, whoever owns them, with each batch that is to open a
    /// follow.
    requests: Vec<RequestNumber>,
    /// How many utterances Core keeps a record of.
    utterances: usize,
    /// How many of them are focus utterances with a subject, none once
    /// every utterance has ended.
    subjects: usize,
    /// How many of each reader's objects Core holds.
    held: Vec<(PeerGeneration, usize)>,
}

impl Dump {
    /// Where the front entry waits.
    #[must_use]
    pub const fn front(&self) -> Option<WaitPoint> {
        self.front
    }

    /// The request the front entry awaits.
    #[must_use]
    pub const fn awaited(&self) -> Option<RequestNumber> {
        self.awaited
    }

    /// Where the jobs paused under it wait, the first to resume first.
    #[must_use]
    pub fn paused(&self) -> &[WaitPoint] {
        &self.paused
    }

    /// How many entries wait.
    #[must_use]
    pub const fn waiting(&self) -> usize {
        self.waiting
    }

    /// The requests out, whoever owns them, with each batch that is to open a
    /// follow.
    #[must_use]
    pub fn requests(&self) -> &[RequestNumber] {
        &self.requests
    }

    /// How many utterances Core keeps a record of.
    #[must_use]
    pub const fn utterances(&self) -> usize {
        self.utterances
    }

    /// How many of them are focus utterances with a subject.
    #[must_use]
    pub const fn subjects(&self) -> usize {
        self.subjects
    }

    /// How many of each reader's objects Core holds.
    #[must_use]
    pub fn held(&self) -> &[(PeerGeneration, usize)] {
        &self.held
    }
}

impl Reducer {
    /// Core's status for the control plane's `Status`, read from its
    /// records between two steps.
    #[must_use]
    pub fn status(&self) -> Status {
        let shared = self.shared.borrow();
        let ready = shared.core.reducer.readiness == Readiness::Said;
        Status::read(&shared.core.links, &shared.core.peers, ready)
    }

    /// What a dump shows.
    #[must_use]
    pub fn dump(&self) -> Dump {
        let shared = self.shared.borrow();
        let (core, jobs) = (&shared.core, &shared.jobs);
        // Between steps no job is polled, so the front is in the queue.
        let front = jobs.front();
        let requests = core.links.requests().into_iter();
        Dump {
            front: front.and_then(Front::point),
            awaited: front.and_then(|front| match front.turn.borrow().run.waits {
                Waits::Answer { number, .. } | Waits::CaretPass { number, .. } => Some(number),
                Waits::Nothing { .. }
                | Waits::Work { .. }
                | Waits::Sleep { .. }
                | Waits::Paused { .. } => None,
            }),
            paused: jobs.paused(),
            waiting: jobs.len(&core.queue),
            requests: requests.map(|(number, _)| number).collect(),
            utterances: core.utterances.awaited(),
            subjects: core.utterances.subjects(),
            held: core
                .links
                .held()
                .into_iter()
                .map(|(of, ids)| (of, ids.len()))
                .collect(),
        }
    }

    /// Core's committed focus, for the control plane's `DumpFocus`, read
    /// between two steps.
    #[must_use]
    pub fn focus_report(&self) -> CommittedFocus {
        self.core().focus.control_report()
    }

    /// Core's queue, its front's request and the ids it holds, for the
    /// control plane's `DumpQueue`, read between two steps.
    #[must_use]
    pub fn queue_report(&self) -> QueueReport {
        let shared = self.shared.borrow();
        let (core, jobs) = (&shared.core, &shared.jobs);
        let asked = jobs
            .front()
            .and_then(|front| match front.turn.borrow().run.waits {
                Waits::Answer { number, .. } | Waits::CaretPass { number, .. } => Some(number),
                Waits::Nothing { .. }
                | Waits::Work { .. }
                | Waits::Sleep { .. }
                | Waits::Paused { .. } => None,
            });
        let asked = asked.map(|number| match core.links.asked_of(number) {
            Some((of, out)) => AskedRequest::Out {
                number,
                of: match of {
                    Address::Listener => AskedOf::Listener,
                    Address::Outpost(run) => AskedOf::Outpost(run),
                },
                due: out.due().and_then(|due| core.timers.time_of(due)),
            },
            None => AskedRequest::NotFound { number },
        });
        let pending = jobs.entries().into_iter().map(|(job, waits)| PendingEntry {
            job: job.to_owned(),
            waits: waits.map(|point| WaitsAt {
                file: point.at().file().to_owned(),
                line: point.at().line(),
                column: point.at().column(),
            }),
        });
        let held = core.links.held().into_iter();
        QueueReport {
            pending: pending.collect(),
            asked,
            held: held.map(|(reader, ids)| HeldIds { reader, ids }).collect(),
        }
    }
}
