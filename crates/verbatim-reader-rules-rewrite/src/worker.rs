//! A worker: the jobs it runs, one at a time, over its own arena and
//! platform. It decides nothing.

use verbatim_model::peer::batch::{Done, StepOutcome, Waited};
use verbatim_model::peer::{Follow, Id, NamesIds, RequestNumber};
use verbatim_model::request::FollowGroup;

use crate::arena::{Arena, Names};
use crate::crew::WorkerId;
use crate::event::{CheckedEvent, EventCheck};
use crate::execute::{self, Segment, Unanswered, of_worker};
use crate::platform::{Call, Platform, Transit};
use crate::run::{FollowedElement, Found, Opened, Run};

/// A job.
#[derive(Debug)]
pub enum Job<E> {
    /// Run a batch's next steps.
    Steps(Run),
    /// Look for a key's effect, which the batch's next step waits for, and
    /// run the steps after it once it shows.
    Look(Run, Look),
    /// Make the calls an event's handler makes at its delivery.
    Check(Box<EventCheck<E>>),
    /// Find what a follow registers on.
    Open(Opening),
    /// Register the listener's events of the whole desktop, at its start.
    RegisterDesktop,
    /// Register for events of elements, each with its nearest window, for a
    /// group, under a follow's number.
    Register(RequestNumber, Vec<FollowedElement<E>>, FollowGroup),
    /// Remove a follow's registration.
    Unregister(RequestNumber),
    /// Release the worker's objects, and elements no worker keeps.
    Release(Vec<Id>, Vec<Transit<E>>),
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

/// What a job gave.
#[derive(Debug)]
pub enum Outcome<E> {
    /// A batch, some steps further on.
    Ran(Run),
    /// An event's facts.
    Checked(Box<CheckedEvent<E>>),
    /// What a follow found to register on, or how it ended.
    Opened(RequestNumber, Result<Opened<E>, Unanswered>),
    /// Whether the desktop's registration was made.
    DesktopRegistered(Call<()>),
    /// Whether a follow's registration was made.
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
            Job::Open(opening) => {
                let opened =
                    execute::open(&mut self.platform, &self.arena, &names, &opening.follow);
                Outcome::Opened(opening.number, opened)
            }
            Job::RegisterDesktop => Outcome::DesktopRegistered(self.platform.register_desktop()),
            Job::Register(number, elements, group) => {
                let made = elements.into_iter().try_for_each(|followed| {
                    let element = followed.element.arrive();
                    self.platform
                        .register(number, &element, followed.window, group)
                });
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

    fn steps(&mut self, mut run: Run, names: &Names<P::Element>) -> Run {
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
