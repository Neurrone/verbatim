//! A worker: what it reads, one thing at a time, over its own arena and
//! platform. It decides nothing.

use std::fmt::Debug;
use std::sync::Arc;

use verbatim_model::TraceId;
use verbatim_protocol::peer::{Follow, Id, NamesIds, RequestNumber};
use verbatim_rule_types::RulesGeneration;

use crate::arena::{Arena, Names};
use crate::event::{CheckedEvent, EventCheck};
use crate::execute::{self, Segment, Unanswered};
use crate::node::AnswerPrograms;
use crate::platform::Apis;
use crate::platform::Caches;
use crate::platform::{Abandoned, Platform, Runs, UnopenedElement};
use crate::run::{Opened, Run};
use crate::saved::{Saved, Unrestorable, Unsaved};
use verbatim_protocol::peer::WorkerId;

/// A follow to open: what it follows, and the ids it names, which the root
/// lends the worker and which are always those of its follow.
#[derive(serde::Serialize, Debug)]
pub struct Opening {
    /// Its request.
    number: RequestNumber,
    /// What it follows.
    follow: Follow,
    /// The trace it is asked for.
    trace: TraceId,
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

    /// Its request.
    #[must_use]
    pub const fn number(&self) -> RequestNumber {
        self.number
    }

    /// What it follows.
    #[must_use]
    pub const fn follow(&self) -> &Follow {
        &self.follow
    }

    /// The trace it is asked for.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.trace
    }

    /// The ids it names.
    #[must_use]
    pub fn ids(&self) -> &[Id] {
        &self.ids
    }
}

/// What a follow found to register on, or how it ended: an outpost's
/// opening's outcome.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct OpenedFollow {
    /// The follow's request.
    pub number: RequestNumber,
    /// The trace the follow was asked for.
    pub trace: TraceId,
    /// What it found.
    pub opened: Result<Opened, Unanswered>,
}

/// A batch as its worker gives it back.
#[derive(Debug)]
pub enum Progress {
    /// Some steps further on.
    Ran(Run<RulesGeneration>),
    /// Stopped at a call the worker's gate refused, since the worker was abandoned.
    Abandoned(Run<RulesGeneration>),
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
    #[must_use]
    pub const fn may_block(&self) -> &P::MayBlock {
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
    pub fn ids(&self) -> impl Iterator<Item = Id> {
        self.arena.ids()
    }

    /// How many objects it keeps.
    #[must_use]
    pub fn kept(&self) -> usize {
        self.arena.len()
    }

    /// Runs a batch's next steps, which are lent `names`. A hung call never returns
    /// from it.
    pub fn steps(&mut self, run: Run, names: &Names<P::Element>) -> Progress {
        self.steps_by(run, names, Platform::run_segment)
    }

    /// Makes the calls for an event ([`EventCheck`]), which is lent `names`, the kept
    /// elements with its runtime id.
    pub fn check(
        &mut self,
        check: EventCheck<P::Element>,
        names: &Names<P::Element>,
    ) -> CheckedEvent<P::Element>
    where
        P::Element: Clone,
    {
        let may_block = self.arena.may_block().clone();
        check.run(&mut self.platform, names, &may_block)
    }

    /// Releases the objects `ids` name, then `elements`, which no worker keeps.
    pub fn release(&mut self, ids: &[Id], elements: Vec<UnopenedElement<P::Element>>) {
        self.arena.release(ids);
        for element in elements {
            drop(element.open(self.may_block()));
        }
    }

    /// Finds what a follow registers on.
    pub fn open(&mut self, opening: Opening, names: &Names<P::Element>) -> OpenedFollow {
        self.platform.read_by(opening.reads);
        let opened = execute::open(&mut self.platform, &self.arena, names, &opening.follow);
        OpenedFollow {
            number: opening.number,
            trace: opening.trace,
            opened,
        }
    }

    /// As [`Self::steps`], with each segment answered by `drive` in place of the
    /// platform's own choice: for the remote-program contract suite, which reads each
    /// step a program read again by calls and compares the two
    /// (`crates/verbatim-api-matrix`, `contract`).
    pub fn steps_by(
        &mut self,
        mut run: Run,
        names: &Names<P::Element>,
        drive: impl FnOnce(&mut Platform<P>, Segment<'_, P>) -> Result<(), Abandoned>,
    ) -> Progress {
        if run.next().is_some() {
            let reads = run.take_reads();
            self.platform.judge_by(Arc::clone(run.rules()), reads);
            let arena = &mut self.arena;
            let segment = Segment {
                run: &mut run,
                arena,
                names,
                edit: None,
            };
            let driven = drive(&mut self.platform, segment);
            run.give_reads(self.platform.take_programs());
            if let Err(Abandoned) = driven {
                // No step runs after a refusal, so what no answer names is
                // let go now, as at a run's end.
                self.arena.release(&run.unnamed());
                return Progress::Abandoned(run.returned());
            }
        }
        if run.next().is_none() {
            self.arena.release(&run.unnamed());
        }
        Progress::Ran(run.returned())
    }
}
