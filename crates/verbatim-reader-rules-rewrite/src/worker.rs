//! A worker: the jobs it runs, one at a time, over its own arena and
//! platform. It decides nothing. Every worker runs a batch's steps and
//! releases; the jobs only one reader gives are its role's ([`Role`]).

use std::fmt::Debug;

use verbatim_model::peer::batch::{Done, StepOutcome, Waited};
use verbatim_model::peer::{Follow, Id, NamesIds, RequestNumber};

use crate::arena::{Arena, Names};
use crate::crew::WorkerId;
use crate::execute::{self, Segment, Unanswered, of_worker};
use crate::platform::{Abandoned, Opens, Platform, UnopenedElement};
use crate::role::Role;
use crate::run::{Found, Opened, Run};

/// A job of a reader whose role is `M`.
#[derive(Debug)]
pub enum Job<E: Debug, M: Role<E>> {
    /// Run a batch's next steps.
    Steps(Run),
    /// A job only this reader gives.
    Own(M::Job),
    /// Release the worker's objects, and elements no worker keeps.
    Release(Vec<Id>, Vec<UnopenedElement<E>>),
}

/// The jobs only an outpost gives.
#[derive(Debug)]
pub enum OutpostJob {
    /// Look for a key's effect, which the batch's next step waits for, and
    /// run the steps after it once it shows.
    Look(Run, Look),
    /// Find what a follow registers on, which the registration thread
    /// registers ([`crate::registration`]).
    Open(Opening),
}

/// A follow to open: what it follows, and the ids it names, which the root
/// lends the worker.
#[derive(Debug)]
pub struct Opening {
    /// Its request.
    pub number: RequestNumber,
    /// What it follows.
    pub follow: Follow,
    /// The ids it names.
    ids: Vec<Id>,
}

impl Opening {
    /// The opening of the follow `number`.
    #[must_use]
    pub fn new(number: RequestNumber, mut follow: Follow) -> Self {
        let mut ids = Vec::new();
        follow.names_ids(&mut |named| ids.push(named.id()));
        Self {
            number,
            follow,
            ids,
        }
    }

    /// The ids it names.
    #[must_use]
    pub fn ids(&self) -> &[Id] {
        &self.ids
    }
}

/// How a check for a key's effect looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Whether the word at the caret is compared.
    pub word: bool,
    /// Whether this is the last check.
    pub last: bool,
}

/// What a job of a reader whose role is `M` gave.
#[derive(Debug)]
pub enum Outcome<E: Debug, M: Role<E>> {
    /// A batch, some steps further on.
    Ran(Run),
    /// What a job only this reader gives gave.
    Own(M::Done),
    /// Nothing to tell.
    Done,
    /// A batch stopped at a call its worker's gate refused, since the
    /// worker was abandoned: no step answers the refusal, and the crew
    /// drops an abandoned worker's outcome. A live worker's is a defect,
    /// whose steps still to run the crew fails (`books/dev/src/reference/crates/verbatim-reader-rules-rewrite.md`, "The platform").
    Abandoned(Run),
}

/// A live worker's outcome as the crew passes it on to its role: a refusal
/// never leaves the crew ([`Outcome::Abandoned`]).
#[derive(Debug)]
pub enum Completed<E: Debug, M: Role<E>> {
    /// A batch, some steps further on.
    Ran(Run),
    /// What a job only this reader gives gave.
    Own(M::Done),
    /// Nothing to tell.
    Done,
}

impl<E: Debug, M: Role<E>> Outcome<E, M> {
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
#[derive(Debug)]
pub struct OpenedFollow<E> {
    /// The follow's request.
    pub number: RequestNumber,
    /// What it found.
    pub opened: Result<Opened<E>, Unanswered>,
}

/// A worker.
#[derive(Debug)]
pub struct Worker<P: Platform> {
    /// Its platform.
    pub platform: P,
    arena: Arena<P>,
}

impl<P: Platform> Worker<P> {
    /// A worker that keeps nothing yet, on a thread that may block.
    #[must_use]
    pub const fn new(id: WorkerId, platform: P, may_block: P::MayBlock) -> Self {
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
    pub fn end(self) -> P {
        let Self { platform, arena } = self;
        drop(arena);
        platform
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
            Job::Steps(run) => self.steps(run, &names),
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

    /// Looks for a key's effect, and runs the steps after it once it shows.
    pub(crate) fn look<M: Role<P::Element>>(
        &mut self,
        mut run: Run,
        look: Look,
        names: &Names<P::Element>,
    ) -> Outcome<P::Element, M> {
        let segment = Segment {
            run: &mut run,
            arena: &mut self.arena,
            names,
        };
        match segment.look(&mut self.platform, look) {
            Ok(Some(waited)) => {
                let found = Found {
                    holds: matches!(
                        waited,
                        StepOutcome::Done(Done::WaitForCaret(Waited::Effect))
                    ),
                    ..Found::default()
                };
                run.answer_with(waited, found);
                self.steps(run, names)
            }
            Ok(None) => Outcome::Ran(run),
            Err(Abandoned) => Outcome::Abandoned(run),
        }
    }

    /// Finds what a follow registers on.
    pub(crate) fn open(
        &mut self,
        opening: &Opening,
        names: &Names<P::Element>,
    ) -> OpenedFollow<P::Element> {
        let opened = execute::open(&mut self.platform, &self.arena, names, &opening.follow);
        OpenedFollow {
            number: opening.number,
            opened,
        }
    }

    fn steps<M: Role<P::Element>>(
        &mut self,
        mut run: Run,
        names: &Names<P::Element>,
    ) -> Outcome<P::Element, M> {
        if run.next().is_some_and(of_worker) {
            let arena = &mut self.arena;
            let segment = Segment {
                run: &mut run,
                arena,
                names,
            };
            if let Err(Abandoned) = self.platform.run_segment(segment) {
                // No step runs after a refusal, so what no answer names is
                // let go now, as at a run's end.
                self.arena.release(&run.unnamed());
                return Outcome::Abandoned(run);
            }
        }
        if run.next().is_none() {
            self.arena.release(&run.unnamed());
        }
        Outcome::Ran(run)
    }
}
