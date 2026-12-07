//! A worker: the jobs it runs, one at a time, over its own arena and
//! platform. It decides nothing.

use verbatim_model::peer::batch::{Done, StepOutcome, Waited};
use verbatim_model::peer::{Id, RequestNumber};
use verbatim_model::request::FollowGroup;

use crate::arena::{Arena, Names};
use crate::crew::WorkerId;
use crate::event::{CheckedEvent, EventCheck};
use crate::execute::{Segment, of_worker};
use crate::platform::{Call, Platform, Source, Transit};
use crate::run::{FollowedElement, Found, Run};

/// A job.
#[derive(Debug)]
pub enum Job<E> {
    /// Run a batch's next steps.
    Steps(Run<E>),
    /// Look for a key's effect, which the batch's next step waits for, and
    /// run the steps after it once it shows.
    Look(Run<E>, Look),
    /// Make the calls an event's handler makes at its delivery.
    Check(Box<EventCheck<E>>),
    /// Register for events, under a follow's number.
    Register(RequestNumber, Registering<E>),
    /// Remove a follow's registration.
    Unregister(RequestNumber),
    /// Release the worker's objects, and elements no worker keeps.
    Release(Vec<Id>, Vec<Transit<E>>),
}

/// What a registration is on.
#[derive(Debug)]
pub enum Registering<E> {
    /// The desktop.
    Desktop,
    /// Elements, each with its nearest window, for a group.
    Elements(Vec<FollowedElement<E>>, FollowGroup),
}

/// How a check for a key's effect looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Whether the word at the caret is compared.
    pub word: bool,
    /// Whether this is the last check.
    pub last: bool,
}

/// What a job gave.
#[derive(Debug)]
pub enum Outcome<E> {
    /// A batch, some steps further on.
    Ran(Run<E>),
    /// An event's facts.
    Checked(Box<CheckedEvent<E>>),
    /// Whether a registration was made.
    Registered(RequestNumber, Call<()>),
    /// Nothing to tell.
    Done,
}

/// A worker.
#[derive(Debug)]
pub struct Worker<P: Platform> {
    /// Its platform.
    pub platform: P,
    arena: Arena<P>,
}

impl<P: Platform> Worker<P> {
    /// A worker that keeps nothing yet.
    #[must_use]
    pub const fn new(id: WorkerId, platform: P) -> Self {
        Self {
            platform,
            arena: Arena::new(id),
        }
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
    /// it. Every element lent for it is let go here, as the last reference to
    /// one may be, and that calls its application.
    #[expect(clippy::needless_pass_by_value, reason = "they are let go here")]
    pub fn run(&mut self, job: Job<P::Element>, names: Names<P::Element>) -> Outcome<P::Element> {
        match job {
            Job::Steps(run) => Outcome::Ran(self.steps(run, &names)),
            Job::Look(mut run, look) => {
                let segment = Segment {
                    run: &mut run,
                    arena: &mut self.arena,
                    names: &names,
                };
                if let Some(waited) = segment.look(&mut self.platform, look) {
                    let found = Found {
                        holds: matches!(
                            waited,
                            StepOutcome::Done(Done::WaitForCaret(Waited::Effect))
                        ),
                        ..Found::default()
                    };
                    run.answer_with(waited, found);
                    run = self.steps(run, &names);
                }
                Outcome::Ran(run)
            }
            Job::Check(check) => Outcome::Checked(Box::new(check.run(&mut self.platform, &names))),
            Job::Register(number, on) => {
                let made = match on {
                    Registering::Desktop => self.platform.register(number, Source::Desktop),
                    Registering::Elements(elements, group) => {
                        elements.into_iter().try_for_each(|followed| {
                            let element = followed.element.arrive();
                            let source = Source::Element(&element, followed.window, group);
                            self.platform.register(number, source)
                        })
                    }
                };
                Outcome::Registered(number, made)
            }
            Job::Unregister(number) => {
                self.platform.unregister(number);
                Outcome::Done
            }
            Job::Release(ids, elements) => {
                self.arena.release(&ids);
                drop(elements);
                Outcome::Done
            }
        }
    }

    fn steps(&mut self, mut run: Run<P::Element>, names: &Names<P::Element>) -> Run<P::Element> {
        if run.next().is_some_and(of_worker) {
            let arena = &mut self.arena;
            let run = &mut run;
            self.platform.run_segment(Segment { run, arena, names });
        }
        if run.next().is_none() {
            self.arena.release(&run.unnamed());
        }
        run
    }
}
