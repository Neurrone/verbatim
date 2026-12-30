//! A worker: the jobs it runs, one at a time, over its own arena and
//! platform. It decides nothing. Every worker runs a batch's steps and
//! releases; the jobs only one reader gives are its role's ([`Role`]).

use std::fmt::Debug;
use std::sync::Arc;

use verbatim_model::TraceId;
use verbatim_protocol::peer::{Follow, Id, NamesIds, RequestNumber};
use verbatim_rule_types::{RulesGeneration, WindowRules};

use crate::arena::{Arena, Names};
use crate::crew::WorkerId;
use crate::execute::{self, Segment, Unanswered};
use crate::node::AnswerPrograms;
use crate::platform::Apis;
use crate::platform::Caches;
use crate::platform::{Abandoned, Opens, Platform, Runs, UnopenedElement};
use crate::role::Role;
use crate::run::{Opened, Run};
use crate::saved::{Saved, Unrestorable, Unsaved};

/// A job of a reader whose role is `M`.
#[derive(serde::Serialize, Debug)]
pub enum Job<E: Debug, M: Role<E>> {
    /// Run a batch's next steps.
    Steps(Run),
    /// A job only this reader gives.
    Own(M::Job),
    /// Release the worker's objects, and elements no worker keeps.
    Release(Vec<Id>, Vec<UnopenedElement<E>>),
}

impl<E: Debug, M: Role<E>> Job<E, M> {
    /// The trace it is run for, `None` for a release, which may be of
    /// several.
    #[must_use]
    pub fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Steps(run) => Some(run.trace),
            Self::Own(own) => Some(M::trace(own)),
            Self::Release(..) => None,
        }
    }
}

/// The jobs only an outpost gives.
#[derive(serde::Serialize, Debug)]
pub enum OutpostJob {
    /// Find what a follow registers on, which the registration thread
    /// registers ([`crate::registration`]).
    Open(Opening),
}

/// A follow to open: what it follows, and the ids it names, which the root
/// lends the worker.
#[derive(serde::Serialize, Debug)]
pub struct Opening {
    /// Its request.
    pub number: RequestNumber,
    /// What it follows.
    pub follow: Follow,
    /// The trace it is asked for.
    pub trace: TraceId,
    /// The ids it names.
    ids: Vec<Id>,
    /// The programs its outpost knows, to which it adds those it reads.
    reads: AnswerPrograms,
}

impl Opening {
    /// The opening of the follow `number`, by an outpost that knows the
    /// programs `reads` holds.
    #[must_use]
    pub fn new(
        number: RequestNumber,
        mut follow: Follow,
        trace: TraceId,
        reads: AnswerPrograms,
    ) -> Self {
        let mut ids = Vec::new();
        follow.names_ids(&mut |named| ids.push(named.id()));
        Self {
            number,
            follow,
            trace,
            ids,
            reads,
        }
    }

    /// The ids it names.
    #[must_use]
    pub fn ids(&self) -> &[Id] {
        &self.ids
    }
}

/// What a job of a reader whose role is `M` gave.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "M::Done: serde::Serialize",
    deserialize = "M::Done: serde::de::DeserializeOwned"
))]
pub enum Outcome<E: Debug, M: Role<E>> {
    /// A batch, some steps further on.
    Ran(Run<RulesGeneration>),
    /// What a job only this reader gives gave.
    Own(M::Done),
    /// Nothing to tell.
    Done,
    /// A batch stopped at a call its worker's gate refused, since the
    /// worker was abandoned: no step answers the refusal, and the crew
    /// drops an abandoned worker's outcome. A live worker's is a defect,
    /// whose steps still to run the crew fails.
    Abandoned(Run<RulesGeneration>),
}

/// A live worker's outcome as the crew passes it on to its role: a refusal
/// never leaves the crew ([`Outcome::Abandoned`]).
#[derive(Debug)]
pub enum Completed<E: Debug, M: Role<E>> {
    /// A batch, some steps further on, with the rules it judges by, as its
    /// worker was given it.
    Ran(Box<Run<RulesGeneration>>, Option<Arc<WindowRules>>),
    /// What a job only this reader gives gave.
    Own(M::Done),
    /// Nothing to tell.
    Done,
}

impl<E: Debug, M: Role<E>> Outcome<E, M> {
    /// The trace its job was run for, `None` for a release.
    pub(crate) fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Ran(run) | Self::Abandoned(run) => Some(run.trace),
            Self::Own(done) => Some(M::trace_of(done)),
            Self::Done => None,
        }
    }

    /// Lets go of what it holds, on its worker's thread, as an abandoned
    /// worker's outcome is let go at its end.
    pub fn let_go(self, may_block: &impl Opens<E>) {
        match self {
            Self::Ran(_) | Self::Done | Self::Abandoned(_) => {}
            Self::Own(done) => M::let_go(done, may_block),
        }
    }
}

/// What a follow found to register on, or how it ended: an outpost's
/// opening's outcome.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(deserialize = "E: crate::saved::Element"))]
pub struct OpenedFollow<E> {
    /// The follow's request.
    pub number: RequestNumber,
    /// The trace the follow was asked for.
    pub trace: TraceId,
    /// What it found.
    pub opened: Result<Opened<E>, Unanswered>,
}

/// A worker.
#[derive(Debug)]
pub struct Worker<P: Apis> {
    /// Its platform.
    pub platform: Platform<P>,
    arena: Arena<P>,
}

/// A worker's part: its arena and its platform's call caches, each object
/// as its recording id.
#[derive(serde::Serialize)]
#[serde(bound(serialize = "P: crate::saved::SavesObjects"))]
struct Part<'a, P: Apis> {
    arena: crate::arena::Form<'a, P>,
    caches: &'a Caches<P::Request, P::Walker>,
}

/// The same, read back.
#[derive(serde::Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(deserialize = "P: crate::saved::RestoresObjects")
)]
struct PartRead<P: Apis> {
    arena: crate::arena::Read<P>,
    caches: Caches<P::Request, P::Walker>,
}

impl<P: crate::saved::SavesObjects> Worker<P> {
    /// Its part, which it writes at its `Checkpoint` item, between jobs:
    /// its arena and its call caches, which it keeps, so that it, a worker
    /// restored from the part and a replay from the reader's start, which
    /// writes no part, make the same calls after it.
    ///
    /// # Errors
    ///
    /// [`Unsaved`] when an object has no saved form.
    pub fn checkpoint(&self) -> Result<Saved, Unsaved> {
        let part = Part {
            arena: self.arena.form(),
            caches: self.platform.caches(),
        };
        crate::saved::saving(|serializer| serde::Serialize::serialize(&part, serializer))
    }
}

impl<P: crate::saved::RestoresObjects> Worker<P> {
    /// Worker `id` restored from its part, over `api`, running its steps as
    /// `runs` says, on a thread that may block: its arena and its call
    /// caches as the part holds them.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `part` is not a worker's part, or another
    /// worker's.
    pub fn restore(
        id: WorkerId,
        api: P,
        runs: Runs,
        may_block: P::MayBlock,
        part: &Saved,
    ) -> Result<Self, Unrestorable>
    where
        P: verbatim_windows_calls::api::Witnessed,
    {
        crate::saved::restore_part(part, |deserializer| {
            let PartRead { arena, caches } =
                <PartRead<P> as serde::Deserialize>::deserialize(deserializer)?;
            Ok(Self {
                platform: Platform::restored(api, runs, caches),
                arena: Arena::restore(id, may_block, arena)?,
            })
        })
    }
}

impl<P: Apis> Worker<P> {
    /// A worker that keeps nothing yet, on a thread that may block.
    #[must_use]
    pub const fn new(id: WorkerId, platform: Platform<P>, may_block: P::MayBlock) -> Self {
        Self {
            platform,
            arena: Arena::new(id, may_block),
        }
    }

    /// Its thread's proof that it may block.
    pub(crate) const fn may_block(&self) -> &P::MayBlock {
        self.arena.may_block()
    }

    /// Ends the worker: lets go of every object it keeps, here, and gives
    /// back its platform, so the thread leaves its apartment only after.
    pub fn end(self) -> Platform<P> {
        let Self { platform, arena } = self;
        drop(arena);
        platform
    }

    /// The id of each object it keeps, which the leak check of a replay asks.
    #[cfg(feature = "replay")]
    pub(crate) fn ids(&self) -> impl Iterator<Item = Id> {
        self.arena.ids()
    }

    /// How many objects it keeps.
    #[must_use]
    pub fn kept(&self) -> usize {
        self.arena.len()
    }

    /// Runs a job, which is lent `names`. A hung call never returns from
    /// it. Every element lent for it, and every element it releases,
    /// is opened here and is let go here, as the last reference to one may
    /// be, and that calls its application.
    pub fn run<M: Role<P::Element>>(
        &mut self,
        job: Job<P::Element, M>,
        names: Names<P::Element>,
    ) -> Outcome<P::Element, M> {
        let outcome = match job {
            Job::Steps(run) => self.steps(run, &names, Platform::run_segment),
            Job::Own(job) => M::run(self, job, &names),
            Job::Release(ids, elements) => {
                self.arena.release(&ids);
                for element in elements {
                    drop(element.open(self.may_block()));
                }
                Outcome::Done
            }
        };
        for lent in names.into_values() {
            drop(lent.element.open(self.may_block()));
        }
        outcome
    }

    /// Runs a batch's next steps, as [`Self::run`] runs a [`Job::Steps`],
    /// with each segment answered by `drive` in place of the platform's own
    /// choice: for the remote-program contract suite, which reads each step
    /// a program read again by calls and compares the two
    /// (`crates/verbatim-api-matrix`, `contract`).
    pub fn steps_by<M: Role<P::Element>>(
        &mut self,
        run: Run,
        names: Names<P::Element>,
        drive: impl FnOnce(&mut Platform<P>, Segment<'_, P>) -> Result<(), Abandoned>,
    ) -> Outcome<P::Element, M> {
        let outcome = self.steps(run, &names, drive);
        for lent in names.into_values() {
            drop(lent.element.open(self.may_block()));
        }
        outcome
    }

    /// Finds what a follow registers on.
    pub(crate) fn open(
        &mut self,
        opening: Opening,
        names: &Names<P::Element>,
    ) -> OpenedFollow<P::Element> {
        self.platform.read_by(opening.reads);
        let opened = execute::open(&mut self.platform, &self.arena, names, &opening.follow);
        OpenedFollow {
            number: opening.number,
            trace: opening.trace,
            opened,
        }
    }

    fn steps<M: Role<P::Element>>(
        &mut self,
        mut run: Run,
        names: &Names<P::Element>,
        drive: impl FnOnce(&mut Platform<P>, Segment<'_, P>) -> Result<(), Abandoned>,
    ) -> Outcome<P::Element, M> {
        if run.next().is_some() {
            let reads = run.take_reads();
            self.platform.judge_by(Arc::clone(run.rules()), reads);
            let arena = &mut self.arena;
            let segment = Segment {
                run: &mut run,
                arena,
                names,
                edit: None,
                walked: Vec::new(),
            };
            let driven = drive(&mut self.platform, segment);
            run.give_reads(self.platform.take_programs());
            if let Err(Abandoned) = driven {
                // No step runs after a refusal, so what no answer names is
                // let go now, as at a run's end.
                self.arena.release(&run.unnamed());
                return Outcome::Abandoned(run.returned());
            }
        }
        if run.next().is_none() {
            self.arena.release(&run.unnamed());
        }
        Outcome::Ran(run.returned())
    }
}
