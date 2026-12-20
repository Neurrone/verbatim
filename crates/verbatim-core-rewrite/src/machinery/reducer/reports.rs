//! What the control plane and a dump are told of Core's state.

use verbatim_protocol::peer::{Id, PeerGeneration, RequestNumber, Time};

use super::{Readiness, Reducer};
use crate::machinery::focus::Committed;
use crate::machinery::links::Address;
use crate::machinery::queue::{Front, WaitPoint, Waits};
use crate::machinery::status::Status;

/// A queue report's entries, the request the front awaits and the ids held,
/// taken apart.
pub type QueueReportParts = (
    Vec<(&'static str, Option<WaitPoint>)>,
    Option<AskedRequest>,
    Vec<(PeerGeneration, Vec<Id>)>,
);

/// Core's queue, the request its front awaits and the ids it holds, for
/// the control plane's `DumpQueue`.
#[derive(Clone, Debug)]
pub struct QueueReport {
    /// The queue's entries, the front first, then the paused jobs, the
    /// first to resume first, then those waiting: each one's job, and
    /// where a job started waits.
    pending: Vec<(&'static str, Option<WaitPoint>)>,
    /// The request the front entry awaits.
    asked: Option<AskedRequest>,
    /// The ids of each reader's objects Core holds.
    held: Vec<(PeerGeneration, Vec<Id>)>,
}

/// The request the front entry awaits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskedRequest {
    /// It is out, or waits to be sent.
    Out {
        /// Its number.
        number: RequestNumber,
        /// The address of the child it is asked of.
        of: Address,
        /// When Core stops waiting for it; `None` for one that lasts. A
        /// request's timer waits while it is out: the step its timer fires
        /// in withdraws it.
        due: Option<Time>,
    },
    /// No request of this number is out or waits to be sent.
    NotFound {
        /// Its number.
        number: RequestNumber,
    },
}

impl QueueReport {
    /// One of `asked` and `held`, whose ids are the test's since Core mints
    /// none, with the queue's entries set, for a test of where each field
    /// goes.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn fixture(asked: Option<AskedRequest>, held: Vec<(PeerGeneration, Vec<Id>)>) -> Self {
        Self {
            pending: vec![
                ("the front", Some(WaitPoint::fixture("the front"))),
                ("the next", None),
            ],
            asked,
            held,
        }
    }

    /// Its queue's entries, the request the front awaits and the ids held,
    /// taken apart. Each field is named, so that a field added does not compile until
    /// the shell writes it to the control protocol.
    #[must_use]
    pub fn into_parts(self) -> QueueReportParts {
        let Self {
            pending,
            asked,
            held,
        } = self;
        (pending, asked, held)
    }

    /// The queue's entries, the front first, then the paused jobs, then
    /// those waiting: each one's job, and where a job started waits.
    #[must_use]
    pub fn pending(&self) -> &[(&'static str, Option<WaitPoint>)] {
        &self.pending
    }

    /// The request the front entry awaits.
    #[must_use]
    pub const fn asked(&self) -> Option<AskedRequest> {
        self.asked
    }

    /// The ids of each reader's objects Core holds.
    #[must_use]
    pub fn held(&self) -> &[(PeerGeneration, Vec<Id>)] {
        &self.held
    }
}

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
    /// Tells the reader `generation` what Core holds of its objects, as the
    /// held view of its next message would: the message, and the ids it
    /// names. `None` once the reader is not up. A replay's end gives it the
    /// reader, which then keeps those ids and no others.
    #[cfg(feature = "sim")]
    #[must_use]
    pub fn held_view(
        &mut self,
        generation: PeerGeneration,
    ) -> Option<(
        crate::ToChild,
        std::collections::BTreeSet<verbatim_protocol::peer::Id>,
    )> {
        let mut shared = self.shared.borrow_mut();
        let pair = shared.core.links.pair(generation)?;
        let held = shared.tell_held(generation)?;
        let ids = held.ids.clone();
        Some((pair.held_view(held), ids))
    }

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
    pub fn focus_report(&self) -> Committed {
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
                of,
                due: out.due().and_then(|due| core.timers.time_of(due)),
            },
            None => AskedRequest::NotFound { number },
        });
        QueueReport {
            pending: jobs.entries(),
            asked,
            held: core.links.held(),
        }
    }
}
