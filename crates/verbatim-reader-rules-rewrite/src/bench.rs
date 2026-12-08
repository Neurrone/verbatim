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
use verbatim_model::peer::batch::Results;
use verbatim_model::peer::batch::{Batch, Done, Op, StepOutcome};
use verbatim_model::peer::fixtures::{request, text};
use verbatim_model::peer::{
    Answer, Ask, Cancel, CancelReason, FromListener, FromOutpost, Handled, HeldView, Id,
    ListenerAsk, ListenerResult, Outcome as Ending, OutpostAsk, OutpostResult, Position,
    ProcessRun, RequestNumber, ToAssignedOutpost, ToListener,
};
use verbatim_model::request::FollowGroup;
use verbatim_world::format::ElementId;
use verbatim_world::{LoadError, Server, SimTime, World};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::outbox::Outgoing;
use crate::platform::UnopenedElement;
use crate::reader::Effect;
use crate::registration::Following;
use crate::role::{FollowRegistered, ListenerAnswer, ListenerAsks, OutpostAsks, Role};
use crate::worker::{Job, Outcome, OutpostJob, Worker};
use crate::world::{Element, WorldMayBlock, WorldPlatform, unstrayed};

/// A reader's side of its pair, as a test writes Core's messages to it
/// and reads its answers, with what its process does for its role alone.
pub trait Pair: Role<Element> {
    /// What Core writes the reader.
    type To: std::fmt::Debug;

    /// A registration its root asks for, which the registration thread
    /// makes.
    type Registration: std::fmt::Debug;

    /// A job of its own, as a test compares it.
    fn given(job: &Self::Job) -> Given;

    /// Does what its root asks of its process alone, and says what it did.
    fn ask(bench: &mut Bench<Self>, asks: Self::Asks) -> Did<Self>;

    /// Makes a registration at `now`, and gives its answer.
    fn make(bench: &mut Bench<Self>, registration: Self::Registration, now: u64) -> Self::Answer;

    /// A request of steps.
    fn ask_steps(ask: Ask<Batch>) -> Self::To;

    /// The held view alone.
    fn held_view(held: HeldView) -> Self::To;

    /// A cancel.
    fn cancel(cancel: Cancel) -> Self::To;

    /// The request it answers, and how its steps ended.
    ///
    /// # Errors
    ///
    /// It answers no steps: the message is given back.
    fn answered(self) -> Result<(RequestNumber, Ending<Results>), Self>
    where
        Self: Sized;
}

impl Pair for FromOutpost {
    type To = ToAssignedOutpost;
    type Registration = Following<Element>;

    fn given(job: &Self::Job) -> Given {
        match job {
            OutpostJob::Look(run, _) => Given::Look(run.number.0.get()),
            OutpostJob::Open(opening) => Given::Open(opening.number.0.get()),
        }
    }

    fn ask(bench: &mut Bench<Self>, asks: OutpostAsks<Element>) -> Did<Self> {
        match asks {
            OutpostAsks::Register(following) => {
                let did = Did::Registers(following.number.0.get());
                bench.registry.push_back(Registry::Register(following));
                did
            }
            OutpostAsks::Unregister(number) => {
                bench.registry.push_back(Registry::Unregister(number));
                Did::Unregisters(number.0.get())
            }
        }
    }

    /// Registers on each element, as the registration thread does: a
    /// registration on an element is a call to it, and one that fails stops
    /// the registration there.
    fn make(bench: &mut Bench<Self>, following: Following<Element>, now: u64) -> FollowRegistered {
        let Following {
            number,
            elements,
            group,
        } = following;
        // Each is opened here, the registration thread, before any call.
        let elements: Vec<_> = elements
            .into_iter()
            .map(|followed| (followed.element.open(&WorldMayBlock), followed.window))
            .collect();
        let platform = bench.platform(now);
        let mut made = Ok(());
        for (element, window) in elements {
            match platform.registers_on(&element) {
                Ok(on) => {
                    let on = (on, window, group);
                    bench.registered.entry(number).or_default().push(on);
                }
                Err(error) => {
                    made = Err(error);
                    break;
                }
            }
        }
        FollowRegistered { number, made }
    }

    fn ask_steps(ask: Ask<Batch>) -> Self::To {
        ToAssignedOutpost::Ask(Ask {
            number: ask.number,
            deadline: ask.deadline,
            held: ask.held,
            ask: OutpostAsk::Steps(ask.ask),
        })
    }

    fn held_view(held: HeldView) -> Self::To {
        ToAssignedOutpost::HeldView(held)
    }

    fn cancel(cancel: Cancel) -> Self::To {
        ToAssignedOutpost::Cancel(cancel)
    }

    fn answered(self) -> Result<(RequestNumber, Ending<Results>), Self> {
        match self {
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(OutpostResult::Steps(results)),
            }) => Ok((number, Ending::Result(results))),
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
            }) => Err(Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
            })),
            Self::Answer(Answer { number, outcome }) => {
                Ok((number, outcome.map(|_| Results { steps: Vec::new() })))
            }
            event @ Self::Event { .. } => Err(event),
        }
    }
}

impl Pair for FromListener {
    type To = ToListener;
    /// The desktop's.
    type Registration = ();

    fn given(_: &Self::Job) -> Given {
        Given::Check
    }

    fn ask(bench: &mut Bench<Self>, asks: ListenerAsks) -> Did<Self> {
        match asks {
            ListenerAsks::RegisterDesktop => {
                bench.registry.push_back(Registry::Register(()));
                Did::RegistersDesktop
            }
            ListenerAsks::Await(process) => Did::Awaits(process),
        }
    }

    fn make(bench: &mut Bench<Self>, (): (), _: u64) -> ListenerAnswer {
        bench.desktop = true;
        ListenerAnswer::Registered(Ok(()))
    }

    fn ask_steps(ask: Ask<Batch>) -> Self::To {
        let batch = ask.ask.try_into().expect("a listener's batch");
        ToListener::Ask(Ask {
            number: ask.number,
            deadline: ask.deadline,
            held: ask.held,
            ask: ListenerAsk::Steps(batch),
        })
    }

    fn held_view(held: HeldView) -> Self::To {
        ToListener::HeldView(held)
    }

    fn cancel(cancel: Cancel) -> Self::To {
        ToListener::Cancel(cancel)
    }

    fn answered(self) -> Result<(RequestNumber, Ending<Results>), Self> {
        match self {
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(ListenerResult::Steps(results)),
            }) => Ok((number, Ending::Result(results))),
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
            }) => Err(Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
            })),
            Self::Answer(Answer { number, outcome }) => {
                Ok((number, outcome.map(|_| Results { steps: Vec::new() })))
            }
            other @ (Self::Event(_) | Self::Process(_) | Self::ProcessExited(_)) => Err(other),
        }
    }
}

/// An effect, which a test compares by its text: a message holds references,
/// which cannot be compared.
#[derive(Debug)]
pub enum Did<M> {
    /// A message went to Core.
    Sent(M),
    /// This worker started.
    Started(u64),
    /// This worker was given a job.
    Gave(u64, Given),
    /// This worker was ended.
    Ended(u64),
    /// This worker was abandoned to its call.
    Abandoned(u64),
    /// This process's exit is awaited.
    Awaits(ProcessRun),
    /// The desktop's registration was asked for.
    RegistersDesktop,
    /// This follow's registration was asked for.
    Registers(u64),
    /// This follow's registration was asked to end.
    Unregisters(u64),
    /// This many elements were given to the registration thread to release.
    ReleasesOnRegistration(usize),
    /// This was logged.
    Logged(&'static str),
    /// This defect was logged.
    Defect(&'static str),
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
    /// The opening of this follow.
    Open(u64),
    /// The release of this many objects the worker keeps, and of this many
    /// elements the root kept.
    Release(usize, usize),
}

impl<M: std::fmt::Debug> PartialEq for Did<M> {
    fn eq(&self, other: &Self) -> bool {
        text(self) == text(other)
    }
}

impl Given {
    fn of<M: Pair>(job: &Job<Element, M>) -> Self {
        match job {
            Job::Steps(run) => Self::Steps(run.number.0.get()),
            Job::Own(own) => M::given(own),
            Job::Release(ids, elements) => Self::Release(ids.len(), elements.len()),
        }
    }
}

/// What the registration thread is asked, in order, of a reader whose
/// registrations are `R`.
#[derive(Debug)]
enum Registry<R> {
    Register(R),
    Unregister(RequestNumber),
    Release(Vec<UnopenedElement<Element>>),
}

/// An element's registration: the element, its nearest window and its
/// group.
pub type RegisteredOn = (ElementId, WindowHandle, FollowGroup);

/// A reader's workers and its registration thread, and what its root asked
/// for, which writes Core messages `M`.
#[derive(Debug)]
pub struct Bench<M: Pair> {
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
    jobs: VecDeque<(WorkerId, Job<Element, M>, Names<Element>)>,
    /// What the registration thread is asked and has not made.
    registry: VecDeque<Registry<M::Registration>>,
    /// The follows' registrations made: each element's, with its nearest
    /// window and group.
    registered: BTreeMap<RequestNumber, Vec<RegisteredOn>>,
    /// Whether the desktop's registration is made, the listener's.
    pub desktop: bool,
    did: Vec<Did<M>>,
}

impl<M: Pair> Bench<M> {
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
            registry: VecDeque::new(),
            registered: BTreeMap::new(),
            desktop: false,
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

    /// Does what a root asked, dropping no element on its way.
    #[track_caller]
    pub fn take(&mut self, effects: Vec<Effect<Element, M>>) {
        unstrayed(|| self.take_each(effects));
    }

    fn take_each(&mut self, effects: Vec<Effect<Element, M>>) {
        for effect in effects {
            let did = match effect {
                Effect::Send(answer) => Did::Sent(answer),
                Effect::Start(id) => {
                    let worker = Worker::new(id, self.platform(0), WorldMayBlock);
                    self.workers.insert(id, worker);
                    Did::Started(id.get())
                }
                Effect::Job(posted, job, names) => {
                    let id = posted.worker();
                    let given = Given::of(&job);
                    self.jobs.push_back((id, job, names));
                    Did::Gave(id.get(), given)
                }
                Effect::End(id, outcome) => {
                    // The worker lets go of it, then of all it keeps.
                    outcome.let_go(&WorldMayBlock);
                    self.workers.remove(&id);
                    Did::Ended(id.get())
                }
                Effect::Abandon(id) => Did::Abandoned(id.get()),
                Effect::Own(asks) => M::ask(self, asks),
                Effect::ReleaseOnRegistration(elements) => {
                    let count = elements.len();
                    self.registry.push_back(Registry::Release(elements));
                    Did::ReleasesOnRegistration(count)
                }
                Effect::Log(what) => Did::Logged(what),
                Effect::Defect(what) => Did::Defect(what),
            };
            self.did.push(did);
        }
    }

    /// Every effect since this was last asked, for a test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn did(&mut self) -> Vec<Did<M>> {
        std::mem::take(&mut self.did)
    }

    /// The effects not yet taken, which a test's end checks are none
    /// (`books/dev/src/reference/testing.md`, "Reducer tests assert every
    /// effect an input produces").
    #[must_use]
    pub fn untaken(&self) -> &[Did<M>] {
        &self.did
    }

    /// Runs the job given first, at `now`, and says what its worker posts,
    /// dropping no element on its way.
    #[track_caller]
    pub fn run(&mut self, now: u64) -> Option<(WorkerId, Outcome<Element, M>)> {
        unstrayed(|| {
            let (id, job, names) = self.jobs.pop_front()?;
            let worker = self.workers.get_mut(&id)?;
            worker.platform.now = SimTime(now);
            Some((id, worker.run(job, names)))
        })
    }

    /// Has the registration thread make what it was asked, in order, at
    /// `now`, until it makes a registration, whose answer it says; `None`
    /// once it was asked nothing more. A registration on an element is a
    /// call to it, and one that fails stops the registration there, as the
    /// registration thread stops at an element's failure. Every element it
    /// takes is opened on it.
    #[track_caller]
    pub fn register(&mut self, now: u64) -> Option<M::Answer> {
        unstrayed(|| {
            while let Some(asked) = self.registry.pop_front() {
                match asked {
                    Registry::Register(registration) => {
                        return Some(M::make(self, registration, now));
                    }
                    Registry::Unregister(number) => {
                        self.registered.remove(&number);
                    }
                    Registry::Release(elements) => {
                        for element in elements {
                            drop(element.open(&WorldMayBlock));
                        }
                    }
                }
            }
            None
        })
    }

    /// Each element the registration thread is registered on, with its
    /// watch, its nearest window and its group.
    pub fn registered(
        &self,
    ) -> impl Iterator<Item = (&ElementId, RequestNumber, WindowHandle, FollowGroup)> {
        self.registered.iter().flat_map(|(watch, on)| {
            let elements = on.iter();
            elements.map(|(element, window, group)| (element, *watch, *window, *group))
        })
    }

    /// How many objects a worker keeps.
    #[must_use]
    pub fn kept(&self, worker: u64) -> usize {
        let mut workers = self.workers.iter();
        let worker = workers.find(|(id, _)| id.get() == worker);
        worker.map_or(0, |(_, worker)| worker.kept())
    }

    /// A batch.
    ///
    /// # Panics
    ///
    /// When it is malformed.
    #[must_use]
    pub fn batch(&self, number: u64, steps: Vec<Op>) -> M::To {
        M::ask_steps(Ask {
            number: request(number),
            deadline: None,
            held: self.held.clone(),
            ask: Batch::new(steps).expect("a batch"),
        })
    }

    /// Core has stepped this many messages, and holds these ids.
    pub fn hold(&mut self, stepped: u64, ids: &[Id]) -> M::To {
        let stepped = NonZeroU64::new(stepped).map(Position);
        self.held = HeldView {
            handled: stepped.map_or(Handled::NoneYet, Handled::Through),
            ids: ids.iter().copied().collect(),
        };
        M::held_view(self.held.clone())
    }

    /// A `Cancel` of one request.
    #[must_use]
    pub fn cancel(&self, number: u64, reason: CancelReason) -> M::To {
        M::cancel(Cancel {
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
    pub fn sent(&mut self) -> Vec<M> {
        let sent = self.did().into_iter().map(|did| match did {
            Did::Sent(answer) => answer,
            did @ (Did::Started(_)
            | Did::Gave(..)
            | Did::Ended(_)
            | Did::Abandoned(_)
            | Did::Awaits(_)
            | Did::RegistersDesktop
            | Did::Registers(_)
            | Did::Unregisters(_)
            | Did::ReleasesOnRegistration(_)
            | Did::Logged(_)
            | Did::Defect(_)) => panic!("an effect other than a message: {did:?}"),
        });
        sent.collect()
    }

    /// Takes the messages sent, and every other effect in order, for the
    /// test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn sent_and(&mut self) -> (Vec<M>, Vec<Did<M>>) {
        let mut sent = Vec::new();
        let mut rest = Vec::new();
        for did in self.did() {
            match did {
                Did::Sent(answer) => sent.push(answer),
                did @ (Did::Started(_)
                | Did::Gave(..)
                | Did::Ended(_)
                | Did::Abandoned(_)
                | Did::Awaits(_)
                | Did::RegistersDesktop
                | Did::Registers(_)
                | Did::Unregisters(_)
                | Did::ReleasesOnRegistration(_)
                | Did::Logged(_)
                | Did::Defect(_)) => rest.push(did),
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
    pub fn result_and(&mut self, number: u64) -> (Vec<Done>, Vec<Did<M>>) {
        let mut answers = Vec::new();
        let mut rest = Vec::new();
        for did in self.did() {
            match did {
                Did::Sent(sent) => match sent.answered() {
                    Ok((of, outcome)) if of == request(number) => answers.push(outcome),
                    Ok((of, outcome)) => rest.push(Did::Sent(<M as Outgoing>::steps(of, outcome))),
                    Err(sent) => rest.push(Did::Sent(sent)),
                },
                did @ (Did::Started(_)
                | Did::Gave(..)
                | Did::Ended(_)
                | Did::Abandoned(_)
                | Did::Awaits(_)
                | Did::RegistersDesktop
                | Did::Registers(_)
                | Did::Unregisters(_)
                | Did::ReleasesOnRegistration(_)
                | Did::Logged(_)
                | Did::Defect(_)) => rest.push(did),
            }
        }
        assert_eq!(
            answers.len(),
            1,
            "request {number} answered not once: {answers:?}"
        );
        let answer = answers.remove(0);
        let Ending::Result(results) = answer else {
            panic!("{answer:?}");
        };
        let done = results.steps.into_iter().map(|step| match step {
            StepOutcome::Done(done) => done,
            missed @ (StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed
            | StepOutcome::Skipped) => panic!("{missed:?}"),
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

    /// The bench's own check: a request answered twice fails its result,
    /// since every request has one answer.
    #[test]
    #[should_panic(expected = "request 1 answered not once")]
    fn a_request_answered_twice_fails_its_result() {
        let world = include_str!("../tests/worlds/readers.jsonl");
        let mut bench = Bench::<FromOutpost>::new(world).expect("the world loads");
        let answer =
            || FromOutpost::steps(request(1), Ending::Result(Results { steps: Vec::new() }));
        bench.take(vec![Effect::Send(answer()), Effect::Send(answer())]);
        let _ = bench.result(1);
    }
}
