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
use std::num::NonZeroU64;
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

    /// Every effect since this was last asked, for a test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn did(&mut self) -> Vec<Did> {
        std::mem::take(&mut self.did)
    }

    /// The effects not yet taken, which a test's end checks are none
    /// (`books/dev/src/reference/testing.md`, "Reducer tests assert every
    /// effect an input produces").
    #[must_use]
    pub fn untaken(&self) -> &[Did] {
        &self.did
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

    /// Takes the messages sent, which were every effect.
    ///
    /// # Panics
    ///
    /// When there was any other effect.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn sent(&mut self) -> Vec<Answer> {
        let sent = self.did().into_iter().map(|did| match did {
            Did::Sent(answer) => answer,
            did => panic!("an effect other than a message: {did:?}"),
        });
        sent.collect()
    }

    /// Takes the messages sent, and every other effect in order, for the
    /// test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn sent_and(&mut self) -> (Vec<Answer>, Vec<Did>) {
        let mut sent = Vec::new();
        let mut rest = Vec::new();
        for did in self.did() {
            match did {
                Did::Sent(answer) => sent.push(answer),
                did => rest.push(did),
            }
        }
        (sent, rest)
    }

    /// Takes a batch's answer, which was the one effect, each step done.
    ///
    /// # Panics
    ///
    /// When it was not.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn result(&mut self, number: u64) -> Vec<Done> {
        let (done, rest) = self.result_and(number);
        assert_eq!(rest, [], "effects beside request {number}'s answer");
        done
    }

    /// Takes a batch's answer, each step done, and every other effect in
    /// order, for the test to assert.
    ///
    /// # Panics
    ///
    /// When the request was not answered exactly once, or a step was not
    /// done.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn result_and(&mut self, number: u64) -> (Vec<Done>, Vec<Did>) {
        let mut answers = Vec::new();
        let mut rest = Vec::new();
        for did in self.did() {
            match did {
                Did::Sent(answer) if answer.number == request(number) => answers.push(answer),
                did => rest.push(did),
            }
        }
        assert_eq!(
            answers.len(),
            1,
            "request {number} answered not once: {answers:?}"
        );
        let answer = answers.remove(0);
        let Part::Final(Ending::Result(results)) = answer.part else {
            panic!("{answer:?}");
        };
        let done = results.steps.into_iter().map(|step| match step {
            StepOutcome::Done(done) => done,
            missed => panic!("{missed:?}"),
        });
        (done.collect(), rest)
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

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_model::peer::batch::Results;

    /// The bench's own check: a request answered twice fails its result,
    /// since every request has one answer.
    #[test]
    #[should_panic(expected = "request 1 answered not once")]
    fn a_request_answered_twice_fails_its_result() {
        let world = include_str!("../tests/worlds/readers.jsonl");
        let mut bench = Bench::new(world).expect("the world loads");
        let answer = || Answer {
            number: request(1),
            part: Part::Final(Ending::Result(Results { steps: Vec::new() })),
        };
        bench.take(vec![Effect::Send(answer()), Effect::Send(answer())]);
        let _ = bench.result(1);
    }
}
