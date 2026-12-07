//! A test's side of a reader over the world server: its workers, run one
//! job at a time when the test says, and the messages of its Core.

// The one module-level exemption: this module is a test's side of a reader,
// and a failed expectation fails the test by panicking.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test's side of a reader: a failed expectation fails its test by panicking"
)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::num::NonZeroU64;
use std::panic::Location;
use std::rc::Rc;

use verbatim_model::WindowHandle;
use verbatim_model::peer::batch::{Batch, BatchStep, Done, Op, StepOutcome};
use verbatim_model::peer::fixtures::{request, text};
use verbatim_model::peer::{
    Answer, Ask, Asked, Bound, Cancel, CancelReason, Handled, HeldView, Id, Outcome as Ending,
    Part, Position, ProcessKey, RequestNumber, ToPeer,
};
use verbatim_model::request::FollowGroup;
use verbatim_world::format::ElementId;
use verbatim_world::{LoadError, Server, SimTime, World};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::reader::Effect;
use crate::worker::{Job, Outcome, Registering, Worker};
use crate::world::{Element, WorldPlatform};

/// An effect, which a test compares by its text: a message holds references,
/// which cannot be compared.
#[derive(Debug)]
pub enum Did {
    /// A message went to Core.
    Sent(Answer),
    /// This worker started.
    Started(u64),
    /// This worker was given a job.
    Gave(u64, Given),
    /// This worker was ended.
    Ended(u64),
    /// This worker was abandoned to its call.
    Abandoned(u64),
    /// This process's exit is awaited.
    Awaits(ProcessKey),
    /// This was logged.
    Logged(&'static str),
}

/// A job, as a test compares it.
#[derive(Debug, PartialEq)]
pub enum Given {
    /// The steps of this request.
    Steps(u64),
    /// A look for this request's caret key.
    Look(u64),
    /// The calls for an event.
    Check,
    /// The registration of this follow.
    Register(u64),
    /// Its end.
    Unregister(u64),
    /// The release of this many objects the worker keeps, and of this many
    /// elements the root kept.
    Release(usize, usize),
}

impl PartialEq for Did {
    fn eq(&self, other: &Self) -> bool {
        text(self) == text(other)
    }
}

impl Given {
    fn of(job: &Job<Element>) -> Self {
        match job {
            Job::Steps(run) => Self::Steps(run.number.0.get()),
            Job::Look(run, _) => Self::Look(run.number.0.get()),
            Job::Check(_) => Self::Check,
            Job::Register(number, Registering::Desktop | Registering::Elements(..)) => {
                Self::Register(number.0.get())
            }
            Job::Unregister(number) => Self::Unregister(number.0.get()),
            Job::Release(ids, elements) => Self::Release(ids.len(), elements.len()),
        }
    }
}

/// Effects taken from a bench, which a test asserts: comparing them, or
/// taking them for a check of their own, counts as reading them, and those
/// dropped unread with any effect are noted for [`Bench::unasserted`]
/// (`books/dev/src/reference/testing.md`, "Reducer tests assert every effect
/// an input produces").
#[must_use = "the effects are asserted"]
pub struct Effects {
    did: Vec<Did>,
    asserted: Cell<bool>,
    at: &'static Location<'static>,
    unasserted: Rc<RefCell<Vec<String>>>,
}

impl Effects {
    /// Asserts there were none.
    ///
    /// # Panics
    ///
    /// When there were.
    #[track_caller]
    pub fn nothing(self) {
        assert_eq!(self, []);
    }

    /// The effects, for a check of the test's own, which it then makes.
    #[must_use]
    pub fn take(mut self) -> Vec<Did> {
        self.asserted.set(true);
        std::mem::take(&mut self.did)
    }

    fn is(&self, expected: &[Did]) -> bool {
        self.asserted.set(true);
        self.did == expected
    }
}

impl Drop for Effects {
    fn drop(&mut self) {
        if !self.asserted.get() && !self.did.is_empty() {
            let line = format!("{}: {:?}", self.at, self.did);
            self.unasserted.borrow_mut().push(line);
        }
    }
}

impl fmt::Debug for Effects {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.did.fmt(f)
    }
}

impl<const N: usize> PartialEq<[Did; N]> for Effects {
    fn eq(&self, expected: &[Did; N]) -> bool {
        self.is(expected)
    }
}

impl PartialEq<[Did]> for Effects {
    fn eq(&self, expected: &[Did]) -> bool {
        self.is(expected)
    }
}

impl PartialEq<&[Did]> for Effects {
    fn eq(&self, expected: &&[Did]) -> bool {
        self.is(expected)
    }
}

impl PartialEq<Vec<Did>> for Effects {
    fn eq(&self, expected: &Vec<Did>) -> bool {
        self.is(expected)
    }
}

/// A step that always runs.
#[must_use]
pub const fn step(op: Op) -> BatchStep {
    BatchStep { op, when: None }
}

/// A reader's workers, and what its root asked for.
#[derive(Debug)]
pub struct Bench {
    /// The world.
    pub server: Rc<RefCell<Server>>,
    /// What the test's next message says Core holds.
    pub held: HeldView,
    /// The windows whose provider probe times out in each platform made
    /// after it is set ([`WorldPlatform::busy`]).
    pub busy: BTreeSet<WindowHandle>,
    /// The new connections every platform it made has made
    /// ([`WorldPlatform::connections`]).
    connections: Rc<Cell<u32>>,
    workers: BTreeMap<WorkerId, Worker<WorldPlatform>>,
    jobs: VecDeque<(WorkerId, Job<Element>, Names<Element>)>,
    did: Vec<Did>,
    /// The [`Effects`] dropped with effects no assertion read, each with
    /// where it was taken.
    unasserted: Rc<RefCell<Vec<String>>>,
}

impl Bench {
    /// A bench over a recorded world.
    ///
    /// # Errors
    ///
    /// When the world does not load.
    pub fn new(world: &str) -> Result<Self, LoadError> {
        let server = Server::new(World::load(world)?);
        Ok(Self::over(Rc::new(RefCell::new(server))))
    }

    /// A bench over a world that others are over too.
    #[must_use]
    pub fn over(server: Rc<RefCell<Server>>) -> Self {
        Self {
            server,
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            busy: BTreeSet::new(),
            connections: Rc::new(Cell::new(0)),
            workers: BTreeMap::new(),
            jobs: VecDeque::new(),
            did: Vec::new(),
            unasserted: Rc::default(),
        }
    }

    /// A platform over the world, making its calls at `now`.
    #[must_use]
    pub fn platform(&self, now: u64) -> WorldPlatform {
        let mut platform = WorldPlatform::new(Rc::clone(&self.server));
        platform.now = SimTime(now);
        platform.busy.clone_from(&self.busy);
        platform.connections = Rc::clone(&self.connections);
        platform
    }

    /// How many new connections to an application the platforms it made
    /// have made: calls of `window_element`.
    #[must_use]
    pub fn connections(&self) -> u32 {
        self.connections.get()
    }

    /// Does what a root asked.
    pub fn take(&mut self, effects: Vec<Effect<Element>>) {
        for effect in effects {
            self.did.push(match effect {
                Effect::Send(answer) => Did::Sent(answer),
                Effect::Start(id) => {
                    let worker = Worker::new(id, self.platform(0));
                    self.workers.insert(id, worker);
                    Did::Started(id.0)
                }
                Effect::Job(posted, job, names) => {
                    let id = posted.worker();
                    let given = Given::of(&job);
                    self.jobs.push_back((id, job, names));
                    Did::Gave(id.0, given)
                }
                Effect::End(id, _) => {
                    self.workers.remove(&id);
                    Did::Ended(id.0)
                }
                Effect::Abandon(id) => Did::Abandoned(id.0),
                Effect::Await(process) => Did::Awaits(process),
                Effect::Log(what) => Did::Logged(what),
            });
        }
    }

    /// Every effect since this was last asked.
    pub fn did(&mut self) -> Vec<Did> {
        std::mem::take(&mut self.did)
    }

    /// Every effect since the last were taken, for a test to assert: those
    /// dropped unread are named by [`Bench::unasserted`].
    #[track_caller]
    pub fn effects(&mut self) -> Effects {
        Effects {
            did: self.did(),
            asserted: Cell::new(false),
            at: Location::caller(),
            unasserted: Rc::clone(&self.unasserted),
        }
    }

    /// The effects taken by [`Bench::effects`] that no assertion read, and
    /// any not taken: what a test's end checks is empty.
    #[must_use]
    pub fn unasserted(&self) -> Vec<String> {
        let mut unasserted = self.unasserted.borrow().clone();
        if !self.did.is_empty() {
            unasserted.push(format!("never taken: {:?}", self.did));
        }
        unasserted
    }

    /// Runs the job given first, at `now`, and says what its worker posts.
    pub fn run(&mut self, now: u64) -> Option<(WorkerId, Outcome<Element>)> {
        let (id, job, names) = self.jobs.pop_front()?;
        let worker = self.workers.get_mut(&id)?;
        worker.platform.now = SimTime(now);
        Some((id, worker.run(job, names)))
    }

    /// Each element its workers are registered on, with its watch, its
    /// nearest window and its group.
    pub fn registered(
        &self,
    ) -> impl Iterator<Item = (&ElementId, RequestNumber, WindowHandle, FollowGroup)> {
        let workers = self.workers.values();
        let watches = workers.flat_map(|worker| &worker.platform.registered);
        watches.flat_map(|(watch, on)| {
            let elements = on.iter().flatten();
            elements.map(|(element, window, group)| (element, *watch, *window, *group))
        })
    }

    /// How many objects a worker keeps.
    #[must_use]
    pub fn kept(&self, worker: u64) -> usize {
        let worker = self.workers.get(&WorkerId(worker));
        worker.map_or(0, Worker::kept)
    }

    /// A batch.
    ///
    /// # Panics
    ///
    /// When it is malformed.
    #[must_use]
    pub fn batch(&self, number: u64, steps: Vec<BatchStep>) -> ToPeer {
        ToPeer::Ask(Ask {
            number: request(number),
            due: Bound::Open,
            held: self.held.clone(),
            ask: Asked::Batch(Batch::new(steps).expect("a batch")),
        })
    }

    /// Core has stepped this many messages, and holds these ids.
    pub fn hold(&mut self, stepped: u64, ids: &[Id]) -> ToPeer {
        let stepped = NonZeroU64::new(stepped).map(Position);
        self.held = HeldView {
            handled: stepped.map_or(Handled::NoneYet, Handled::Through),
            ids: ids.iter().copied().collect(),
        };
        ToPeer::Ack(self.held.clone())
    }

    /// A `Cancel` of one request.
    #[must_use]
    pub fn cancel(&self, number: u64, reason: CancelReason) -> ToPeer {
        ToPeer::Cancel(Cancel {
            cancelled: vec![(request(number), reason)],
            held: self.held.clone(),
        })
    }

    /// Takes the messages sent.
    pub fn sent(&mut self) -> Vec<Answer> {
        let sent = self.did().into_iter().filter_map(|did| match did {
            Did::Sent(answer) => Some(answer),
            _ => None,
        });
        sent.collect()
    }

    /// Takes a batch's answer, the one message sent, each step done.
    ///
    /// # Panics
    ///
    /// When it is not.
    pub fn result(&mut self, number: u64) -> Vec<Done> {
        let answer = self.sent().pop().expect("an answer");
        assert_eq!(answer.number, request(number), "{answer:?}");
        let Part::Final(Ending::Result(results)) = answer.part else {
            panic!("{answer:?}");
        };
        let done = results.steps.into_iter().map(|step| match step {
            StepOutcome::Done(done) => done,
            missed => panic!("{missed:?}"),
        });
        done.collect()
    }

    /// Checks that the world answered every read.
    ///
    /// # Panics
    ///
    /// When it did not.
    #[track_caller]
    pub fn no_misses(&self) {
        assert_eq!(self.server.borrow().misses(), []);
    }
}
