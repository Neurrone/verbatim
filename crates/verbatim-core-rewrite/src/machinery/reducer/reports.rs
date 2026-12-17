//! What the control plane and a dump are told of Core's state.

use verbatim_model::Pid;
use verbatim_protocol::peer::{Id, PeerGeneration, ProcessKey, RequestNumber, Time};

use super::{Readiness, Reducer};
use crate::machinery::focus::Committed;
use crate::machinery::queue::{Front, WaitPoint, Waits};
use crate::machinery::status::Status;

/// Core's focus and what it is doing, for the control plane's `DumpFocus`.
#[derive(Clone, Debug)]
pub struct FocusReport {
    /// The committed focus.
    focus: Committed,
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
pub struct AskedRequest {
    /// Its number.
    number: RequestNumber,
    /// The process it is about, if known.
    program: Option<Pid>,
    /// When Core stops waiting for it; `None` for one that lasts.
    due: Option<Time>,
}

impl FocusReport {
    /// One of `focus` and `held`, whose ids are the test's since Core mints
    /// none, with each other field set, each to a value no other field nor
    /// [`ReportedAncestry::fixture`](crate::ReportedAncestry::fixture) has,
    /// for a test of where each field goes.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn fixture(focus: Committed, held: Vec<(PeerGeneration, Vec<Id>)>) -> Self {
        use std::num::NonZeroU64;

        Self {
            focus,
            pending: vec![
                ("the front", Some(WaitPoint::fixture("the front"))),
                ("the next", None),
            ],
            asked: Some(AskedRequest {
                number: RequestNumber(NonZeroU64::MIN.saturating_add(30)),
                program: Some(Pid::of::<32>()),
                due: Some(Time(33)),
            }),
            held,
        }
    }

    /// The committed focus.
    #[must_use]
    pub const fn focus(&self) -> &Committed {
        &self.focus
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

impl AskedRequest {
    /// Its number.
    #[must_use]
    pub const fn number(&self) -> RequestNumber {
        self.number
    }

    /// The process it is about, if known.
    #[must_use]
    pub const fn program(&self) -> Option<Pid> {
        self.program
    }

    /// When Core stops waiting for it; `None` for one that lasts.
    #[must_use]
    pub const fn due(&self) -> Option<Time> {
        self.due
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
    /// records between two steps (`docs/design/protocol.md`, change 9).
    #[must_use]
    pub fn status(&self) -> Status {
        let shared = self.shared.borrow();
        let ready = shared.readiness == Readiness::Said;
        Status::read(&shared.core.links, &shared.core.peers, ready)
    }

    /// What a dump shows.
    #[must_use]
    pub fn dump(&self) -> Dump {
        let core = self.core();
        // Between steps no job is polled, so the front is in the queue.
        let front = core.queue.front();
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
            paused: core.queue.paused(),
            waiting: core.queue.len(),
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

    /// Core's focus and what it is doing, for the control plane's
    /// `DumpFocus`, read between two steps.
    #[must_use]
    pub fn focus_report(&self) -> FocusReport {
        let core = self.core();
        let asked = core
            .queue
            .front()
            .and_then(|front| match front.turn.borrow().run.waits {
                Waits::Answer { number, .. } | Waits::CaretPass { number, .. } => Some(number),
                Waits::Nothing { .. }
                | Waits::Work { .. }
                | Waits::Sleep { .. }
                | Waits::Paused { .. } => None,
            });
        let requests = core.links.requests();
        let asked = asked.map(|number| {
            let out = requests
                .iter()
                .find(|(out_number, _)| *out_number == number);
            let out = out.map(|(_, out)| out);
            AskedRequest {
                number,
                program: out.and_then(|out| out.program()).map(|key| match key {
                    ProcessKey::Run(run) => run.pid,
                    ProcessKey::Unopenable(pid) => pid,
                }),
                due: out.and_then(|out| core.timers.time_of(out.due()?)),
            }
        });
        FocusReport {
            focus: core.focus.control_report(),
            pending: core.queue.entries(),
            asked,
            held: core.links.held(),
        }
    }
}
