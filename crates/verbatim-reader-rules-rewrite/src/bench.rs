//! The replay's side of a reader over a recording: its workers, run one
//! job at a time when the replay says, its registration thread's stand-in,
//! and the messages of its Core.

// The one module-level exemption: this module is the replay's side of a
// reader, and a failed expectation fails the replay by panicking.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "the replay's side of a reader: a failed expectation fails its replay by panicking"
)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::Results;
use verbatim_protocol::peer::batch::{Batch, Done, ListenerBatch, Op, StepOutcome};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::{
    Addressed, Answer, Ask, Cancel, CancelReason, FromListener, FromOutpost, Handled, HeldView, Id,
    ListenerAsk, ListenerResult, Outcome as Ending, OutpostAsk, OutpostResult, Position,
    RequestNumber, Spent, ToAssignedOutpost, ToListener,
};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::event::EventTraces;
use crate::outbox::Outgoing;
use crate::platform::UnopenedElement;
use crate::platform::{Platform, ReplayMayBlock, Runs};
use crate::reader::Effect;
use crate::registration::{self, Desktop, Follow, Following, Handler, Of, Registrar};
use crate::rig::Shown;
use crate::saved::Saved;
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::EventKind;
use verbatim_windows_calls::api::{ClockApi, Missed, Replayed, Source};
use verbatim_windows_calls::api::{ReplayedSink, Route};
use verbatim_windows_calls::object::ObjectId;

/// An element as the replay holds it: its recording id.
pub type Element = ObjectId;
use crate::rig::unstrayed;
pub use crate::rig::{Did, Given};
use crate::role::{FollowRegistered, Hears, ListenerAnswer, ListenerAsks, OutpostAsks, Role};
use crate::shell::{self, Defect, Item, Left, Link, Unsent};
use crate::worker::{Job, Outcome, Worker};

/// A reader's side of its pair, as a test writes Core's messages to it
/// and reads its answers, with what its process does for its role alone.
pub trait Pair: Shown<Element> + Hears<Element, Delivered: 'static> {
    /// What Core writes the reader.
    type To: std::fmt::Debug;

    /// A registration its root asks for, which the registration thread
    /// makes.
    type Registration: std::fmt::Debug + serde::Serialize;

    /// Does what its root asks of its process alone, and says what it did.
    fn ask<S: Source + Clone + 'static>(bench: &mut Bench<Self, S>, asks: Self::Asks) -> Did<Self>;

    /// Makes a registration through the registration thread's API, as the
    /// shell's registration thread does, and gives its answer.
    fn make<S: Source + Clone + 'static>(
        bench: &mut Bench<Self, S>,
        registration: Self::Registration,
    ) -> Self::Answer;

    /// The sink a handler of a restored registration, which hears events
    /// of `kind` and routes them by `route`, delivers into, as
    /// [`Pair::make`]'s registration made it; none for a route this
    /// reader never registers.
    fn seed<S: Source + Clone + 'static>(
        bench: &Bench<Self, S>,
        route: Route,
        kind: EventKind,
    ) -> Option<ReplayedSink>;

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
    fn answered(self) -> Result<(RequestNumber, Ending<Results>, Spent), Self>
    where
        Self: Sized;
}

impl Pair for FromOutpost {
    type To = ToAssignedOutpost;
    type Registration = Following<Element>;

    fn ask<S: Source + Clone + 'static>(
        bench: &mut Bench<Self, S>,
        asks: OutpostAsks<Element>,
    ) -> Did<Self> {
        match asks {
            OutpostAsks::Register(following) => {
                let did = Did::Registers(following.number.0.get());
                bench.registry.push_back(Asked::Register(following));
                did
            }
            OutpostAsks::Unregister(number) => {
                bench.registry.push_back(Asked::Unregister(number));
                Did::Unregisters(number.0.get())
            }
        }
    }

    fn make<S: Source + Clone + 'static>(
        bench: &mut Bench<Self, S>,
        following: Following<Element>,
    ) -> FollowRegistered {
        let (answers, heard) = (bench.answers.clone(), Rc::clone(&bench.heard));
        let traces = Rc::clone(&bench.traces);
        bench.registrar.follow(
            &mut bench.registering,
            &ReplayMayBlock,
            following,
            |of, kind| {
                sink(
                    answers.clone(),
                    of,
                    kind,
                    Rc::clone(&traces),
                    Rc::clone(&heard),
                )
            },
        )
    }

    fn seed<S: Source + Clone + 'static>(
        bench: &Bench<Self, S>,
        route: Route,
        kind: EventKind,
    ) -> Option<ReplayedSink> {
        let Route::Follow { number, window } = route else {
            return None;
        };
        let number = RequestNumber(NonZeroU64::new(number)?);
        let window = WindowHandle::try_from(u64::from_ne_bytes(window.to_ne_bytes())).ok()?;
        Some(sink(
            bench.answers.clone(),
            Follow(number, window),
            kind,
            Rc::clone(&bench.traces),
            Rc::clone(&bench.heard),
        ))
    }

    fn ask_steps(ask: Ask<Batch>) -> Self::To {
        ToAssignedOutpost::Ask(Ask {
            trace: ask.trace,
            number: ask.number,
            deadline: ask.deadline,
            held: ask.held,
            ask: OutpostAsk::Steps(Addressed::fixture(ask.ask)),
        })
    }

    fn held_view(held: HeldView) -> Self::To {
        ToAssignedOutpost::HeldView(held)
    }

    fn cancel(cancel: Cancel) -> Self::To {
        ToAssignedOutpost::Cancel(cancel)
    }

    fn answered(self) -> Result<(RequestNumber, Ending<Results>, Spent), Self> {
        match self {
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(OutpostResult::Steps(results)),
                spent,
            }) => Ok((number, Ending::Result(results), spent)),
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
                spent,
            }) => Err(Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
                spent,
            })),
            Self::Answer(Answer {
                number,
                outcome,
                spent,
            }) => Ok((
                number,
                outcome.map(|_| Results { steps: Vec::new() }),
                spent,
            )),
            event @ Self::Event { .. } => Err(event),
        }
    }
}

impl Pair for FromListener {
    type To = ToListener;
    /// The desktop's.
    type Registration = ();

    fn ask<S: Source + Clone + 'static>(
        bench: &mut Bench<Self, S>,
        asks: ListenerAsks,
    ) -> Did<Self> {
        match asks {
            ListenerAsks::RegisterDesktop => {
                bench.registry.push_back(Asked::Register(()));
                Did::RegistersDesktop
            }
        }
    }

    fn make<S: Source + Clone + 'static>(bench: &mut Bench<Self, S>, (): ()) -> ListenerAnswer {
        let (answers, heard) = (bench.answers.clone(), Rc::clone(&bench.heard));
        let traces = Rc::clone(&bench.traces);
        ListenerAnswer::Registered(bench.registrar.desktop(&mut bench.registering, |kind| {
            sink(
                answers.clone(),
                Desktop,
                kind,
                Rc::clone(&traces),
                Rc::clone(&heard),
            )
        }))
    }

    fn seed<S: Source + Clone + 'static>(
        bench: &Bench<Self, S>,
        route: Route,
        kind: EventKind,
    ) -> Option<ReplayedSink> {
        match route {
            Route::Desktop => Some(sink(
                bench.answers.clone(),
                Desktop,
                kind,
                Rc::clone(&bench.traces),
                Rc::clone(&bench.heard),
            )),
            Route::Follow { .. } => None,
        }
    }

    fn ask_steps(ask: Ask<Batch>) -> Self::To {
        let batch = ListenerBatch::from(Addressed::fixture(ask.ask));
        ToListener::Ask(Ask {
            number: ask.number,
            deadline: ask.deadline,
            held: ask.held,
            ask: ListenerAsk::Steps(batch),
            trace: ask.trace,
        })
    }

    fn held_view(held: HeldView) -> Self::To {
        ToListener::HeldView(held)
    }

    fn cancel(cancel: Cancel) -> Self::To {
        ToListener::Cancel(cancel)
    }

    fn answered(self) -> Result<(RequestNumber, Ending<Results>, Spent), Self> {
        match self {
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(ListenerResult::Steps(results)),
                spent,
            }) => Ok((number, Ending::Result(results), spent)),
            Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
                spent,
            }) => Err(Self::Answer(Answer {
                number,
                outcome: Ending::Result(other),
                spent,
            })),
            Self::Answer(Answer {
                number,
                outcome,
                spent,
            }) => Ok((
                number,
                outcome.map(|_| Results { steps: Vec::new() }),
                spent,
            )),
            other @ (Self::Event(_) | Self::Process(_)) => Err(other),
        }
    }
}

/// What the registration thread is asked, in order, of a reader whose
/// registrations are `R`, written as the shell's root sends it.
#[derive(Debug, serde::Serialize)]
pub enum Asked<R> {
    /// A registration.
    Register(R),
    /// The removal of a follow's registrations.
    Unregister(RequestNumber),
    /// Elements no worker keeps, released there.
    Release(Vec<UnopenedElement<Element>>),
}

/// The sink of a handler of `of`'s that hears events of `kind`, as the
/// shell's: over the recording's answers, it builds what
/// was heard by the shared routing and keeps it in `heard` for the root.
fn sink<S: Source + Clone + 'static, O: Of + 'static>(
    answers: S,
    of: O,
    kind: EventKind,
    traces: Rc<EventTraces>,
    heard: Rc<RefCell<Vec<O::Delivered<Element>>>>,
) -> ReplayedSink {
    ReplayedSink::new(move |callback, number| {
        let mut api = Replayed::new(answers.clone());
        let trace = traces.of(number);
        if let Some(delivered) = registration::heard(&mut api, of, kind, callback, trace) {
            heard.borrow_mut().push(delivered);
        }
    })
}
/// A reader's workers and its registration thread, and what its root asked
/// for, which writes Core messages `M`.
#[derive(Debug)]
pub struct Bench<M: Pair, S: Source + Clone> {
    /// The recording's answers, which every platform it makes shares.
    answers: S,
    /// How its workers' platforms run their steps, from its `Start`.
    runs: Runs,
    /// The registration thread's API and its registrations.
    registering: Replayed<S>,
    registrar: Registrar<Replayed<S>>,
    /// The traces its events begin.
    traces: Rc<EventTraces>,
    /// What its handlers heard, until the root is handed it.
    heard: Rc<RefCell<Vec<M::Delivered>>>,
    /// What the next message says Core holds.
    pub held: HeldView,
    workers: BTreeMap<WorkerId, Worker<Replayed<S>>>,
    jobs: VecDeque<(WorkerId, Job<Element, M>, Names<Element>)>,
    /// What the registration thread is asked and has not made.
    registry: VecDeque<Asked<M::Registration>>,
    /// Where its registration thread stands.
    registration: Registration,
    did: Vec<Did<M>>,
}

/// Where a bench's registration thread stands, as the live one's registrar
/// does (`verbatim-live`'s `Serving`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Registration {
    /// It makes what it is asked.
    Making,
    /// An item of its unwound: it makes only releases, and drops a
    /// registration or a removal unmade.
    Unwound,
}

/// What a worker's run gives: its job as the live root's `send` writes
/// it, its outcome, and the calls its gate let through.
pub type Ran<M> = (String, Outcome<Element, M>, verbatim_model::CallCounts);

/// What the registration thread's take makes: what it was asked, as the
/// root's `send` wrote it, a registration's answer, and what an unwound
/// thread drops unmade.
pub type Made<M> = (
    serde_json::Value,
    Option<<M as Role<Element>>::Answer>,
    Option<Asked<<M as Pair>::Registration>>,
);

/// What the registration thread took: what it was asked, as the root's
/// `send` wrote it, with a registration's answer.
pub type Took<M> = (serde_json::Value, Option<<M as Role<Element>>::Answer>);

/// Runs `body` under the replay's `catch` of the live thread's panic,
/// checking that it dropped no unopened element on its way only when it
/// returned, so that a failed check is never caught as `body`'s panic,
/// and what an unwind drops strays, as it does live.
///
/// # Panics
///
/// When `body` returned and dropped one.
#[track_caller]
fn caught_unstrayed<T, C>(
    catch: impl FnOnce(&mut dyn FnMut() -> T) -> Result<T, C>,
    body: &mut dyn FnMut() -> T,
) -> Result<T, C> {
    let strays = crate::rig::Strays::before();
    let ran = catch(body)?;
    strays.none();
    Ok(ran)
}

impl<M: Pair, S: Source + Clone + 'static> Bench<M, S> {
    /// A bench over a process's recorded answers, whose workers' platforms
    /// run their steps as `runs` says, and whose events begin `traces`.
    #[must_use]
    pub fn over(answers: S, runs: Runs, traces: Rc<EventTraces>) -> Self {
        Self {
            runs,
            registering: Replayed::new(answers.clone()),
            answers,
            registrar: Registrar::default(),
            traces,
            heard: Rc::new(RefCell::new(Vec::new())),
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            workers: BTreeMap::new(),
            jobs: VecDeque::new(),
            registry: VecDeque::new(),
            registration: Registration::Making,
            did: Vec::new(),
        }
    }

    /// A platform over the recording's answers.
    #[must_use]
    pub fn platform(&self) -> Platform<Replayed<S>> {
        Platform::new(Replayed::new(self.answers.clone()), self.runs)
    }

    /// Does what a root asked, through the shell's neutral half, dropping
    /// no element on its way.
    ///
    /// # Panics
    ///
    /// When an effect ends the reader, which none does on the bench.
    #[track_caller]
    pub fn take(&mut self, effects: Vec<Effect<Element, M>>) {
        unstrayed(|| {
            let mut left = Left::default();
            if let Err(ending) = shell::make(self, effects, &mut left) {
                panic!("an effect ended the bench's reader: {ending:?}");
            }
        });
    }

    /// Every effect since this was last asked, for a test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn did(&mut self) -> Vec<Did<M>> {
        std::mem::take(&mut self.did)
    }

    /// The effects not yet taken, which a test's end checks are none.
    #[must_use]
    pub fn untaken(&self) -> &[Did<M>] {
        &self.did
    }

    /// Runs the job given first, and says what its worker posts, dropping
    /// no element on its way.
    #[track_caller]
    pub fn run(&mut self) -> Option<(WorkerId, Outcome<Element, M>)> {
        unstrayed(|| {
            let (id, job, names) = self.jobs.pop_front()?;
            let worker = self.workers.get_mut(&id)?;
            Some((id, worker.run(job, names)))
        })
    }

    /// Runs the first job given to worker `id` and not yet run, as the
    /// worker's thread takes its jobs in the order given, and says what it
    /// posts with the job's content as the live root's `send` writes it,
    /// and the calls its gate let through; `None` when it was given none.
    /// It runs under `catch`, the replay's of the live worker's panic, and
    /// one that returned is checked to drop no element on its way.
    ///
    /// # Errors
    ///
    /// `catch`'s, when the run panicked.
    ///
    /// # Panics
    ///
    /// When the job does not serialize, which every job does, or a run that
    /// returned dropped an element.
    #[track_caller]
    pub fn run_on<C>(
        &mut self,
        id: WorkerId,
        catch: impl FnOnce(&mut dyn FnMut() -> Option<Ran<M>>) -> Result<Option<Ran<M>>, C>,
    ) -> Result<Option<Ran<M>>, C>
    where
        <M as Role<Element>>::Job: serde::Serialize,
    {
        caught_unstrayed(catch, &mut || {
            let content = self.given_to(id)?;
            let place = self.jobs.iter().position(|(worker, ..)| *worker == id)?;
            let (_, job, names) = self.jobs.remove(place)?;
            let worker = self.workers.get_mut(&id)?;
            let outcome = worker.run(job, names);
            Some((content, outcome, worker.platform.take_counts()))
        })
    }

    /// The first job given to worker `id` and not yet run, as the live
    /// root's `send` writes it; `None` when it was given none.
    ///
    /// # Panics
    ///
    /// When the job does not serialize, which every job does.
    #[must_use]
    pub fn given_to(&self, id: WorkerId) -> Option<String>
    where
        <M as Role<Element>>::Job: serde::Serialize,
    {
        let (_, job, names) = self.jobs.iter().find(|(worker, ..)| *worker == id)?;
        let lent: Vec<_> = names.iter().collect();
        let content = serde_json::to_string(&serde_json::json!({ "Job": [job, lent] }));
        Some(content.expect("a job serializes"))
    }

    /// Worker `id`'s job unwound: the worker is retired, as the live one
    /// takes nothing more but its end, which its root's `End` then makes.
    pub fn unwound(&mut self, id: WorkerId) {
        self.workers.remove(&id);
    }

    /// An item of the registration thread's unwound: from now on it makes
    /// only releases, as the live one does.
    pub fn registration_unwound(&mut self) {
        self.registration = Registration::Unwound;
    }

    /// Worker `id` restored from its part `part`, as a replay from a
    /// reader's checkpoint starts it: its arena and its call caches.
    ///
    /// # Errors
    ///
    /// Why the part does not restore.
    pub fn restore_worker(&mut self, id: WorkerId, part: &Saved) -> Result<(), String> {
        let api = Replayed::new(self.answers.clone());
        let worker = Worker::restore(id, api, self.runs, ReplayMayBlock, part)
            .map_err(|error| format!("worker {}'s part: {error}", id.get()))?;
        self.workers.insert(id, worker);
        Ok(())
    }

    /// The registration thread's registrations restored from its part
    /// `part`, as a replay from a reader's checkpoint starts it, each
    /// handler's sink kept by the recording's answers under its recorded id
    /// (`Source::handled`), the entry point the registration call that
    /// made it keeps it by.
    ///
    /// # Errors
    ///
    /// Why the part does not restore, or a registration whose route this
    /// reader never registers.
    pub fn restore_registrations(&mut self, part: &Saved) -> Result<(), String> {
        let registrar: Registrar<Replayed<S>> =
            Registrar::restore(part).map_err(|error| format!("the registration part: {error}"))?;
        for registration in registrar.registrations() {
            let handler = match registration.handler {
                Handler::Group { handler, .. } => *handler,
                Handler::Focus(focus) => *focus,
            };
            let sink = M::seed(self, registration.route, registration.kind).ok_or_else(|| {
                format!(
                    "handler {handler} of the registration part routes to {:?}, which this reader never registers",
                    registration.route
                )
            })?;
            self.answers.handled(handler, sink);
        }
        self.registrar = registrar;
        Ok(())
    }

    /// Has the registration thread take the first thing it was asked and
    /// not yet taken, as the shell's registration thread takes them in
    /// order, and make it through its API: what it was asked, as the root's
    /// `send` wrote it, with a registration's answer; `None` when it was
    /// asked nothing more. Every element it takes is opened on it, but
    /// those of a registration or a removal an unwound thread drops, which
    /// stray as they do live. It runs under `catch`, the replay's of the live
    /// thread's panic, and one that returned is checked to drop no element on
    /// its way.
    ///
    /// # Errors
    ///
    /// `catch`'s, when the item panicked.
    ///
    /// # Panics
    ///
    /// When what it was asked does not serialize, which all does, or an
    /// item that returned dropped an element.
    #[track_caller]
    pub fn register<C>(
        &mut self,
        catch: impl FnOnce(&mut dyn FnMut() -> Option<Made<M>>) -> Result<Option<Made<M>>, C>,
    ) -> Result<Option<Took<M>>, C> {
        let made = caught_unstrayed(catch, &mut || {
            let asked = self.registry.pop_front()?;
            let content = serde_json::to_value(&asked).expect("what is asked serializes");
            let (answer, dropped) = match (asked, self.registration) {
                (Asked::Register(registration), Registration::Making) => {
                    (Some(M::make(self, registration)), None)
                }
                (Asked::Unregister(number), Registration::Making) => {
                    self.registrar.unfollow(&mut self.registering, number);
                    (None, None)
                }
                (dropped @ (Asked::Register(_) | Asked::Unregister(_)), Registration::Unwound) => {
                    (None, Some(dropped))
                }
                (Asked::Release(elements), _) => {
                    // A recording id holds nothing to release.
                    for element in elements {
                        let _: Element = element.open(&ReplayMayBlock);
                    }
                    (None, None)
                }
            };
            Some((content, answer, dropped))
        })?;
        Ok(made.map(|(content, answer, dropped)| {
            drop(dropped);
            (content, answer)
        }))
    }

    /// What its handlers heard since this was last asked, in order.
    #[must_use]
    pub fn heard(&self) -> Vec<M::Delivered> {
        self.heard.borrow_mut().drain(..).collect()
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
            ask: Batch::new(steps, Vec::new()).expect("a batch"),
            trace: TRACE,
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
                    Ok((of, outcome, _)) if of == request(number) => answers.push(outcome),
                    Ok((of, outcome, cost)) => {
                        rest.push(Did::Sent(<M as Outgoing>::steps(of, outcome, cost)));
                    }
                    Err(sent) => rest.push(Did::Sent(sent)),
                },
                did @ (Did::Started(_)
                | Did::Gave(..)
                | Did::Ended(_)
                | Did::Abandoned(_)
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
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped) => panic!("{missed:?}"),
        });
        (done.collect(), rest)
    }
}

impl<M: Pair, S: Source + Clone + 'static> ClockApi for Bench<M, S> {
    type Unread = Missed;

    fn now(&mut self) -> Result<u64, Missed> {
        Replayed::new(self.answers.clone()).now()
    }
}

/// The bench's link: what the shell's neutral half makes, written down
/// for a test, or the replay, to take ([`Bench::did`]), the workers and
/// registration thread run when the replay says.
impl<M: Pair, S: Source + Clone + 'static> Link<Element, M> for Bench<M, S> {
    type Posted = Item<Element, M>;

    fn take(&mut self, posted: Item<Element, M>) -> Item<Element, M> {
        posted
    }

    /// The replay entered the frame's `receive` line.
    fn received(&mut self, _: &[u8]) {}

    /// The replay entered the `due` line.
    fn due(&mut self) {}

    /// Fails exactly where the recording holds the write failing as it was
    /// made, so the replayed reader stops where the live one did.
    fn send(&mut self, message: M) -> Result<(), Unsent> {
        if let Some(error) = self.answers.unwritten() {
            return Err(Unsent::Failed(error));
        }
        self.did.push(Did::Sent(message));
        Ok(())
    }

    fn start(&mut self, worker: WorkerId) {
        let made = Worker::new(worker, self.platform(), ReplayMayBlock);
        self.workers.insert(worker, made);
        self.did.push(Did::Started(worker.get()));
    }

    fn job(
        &mut self,
        worker: WorkerId,
        job: Job<Element, M>,
        names: Names<Element>,
    ) -> Result<(), Defect> {
        let given = Given::of(&job);
        self.jobs.push_back((worker, job, names));
        self.did.push(Did::Gave(worker.get(), given));
        Ok(())
    }

    fn end(&mut self, worker: WorkerId, outcome: Outcome<Element, M>) -> Result<(), Defect> {
        // The worker lets go of it, then of all it keeps.
        outcome.let_go(&ReplayMayBlock);
        self.workers.remove(&worker);
        self.did.push(Did::Ended(worker.get()));
        Ok(())
    }

    fn abandon(&mut self, worker: WorkerId) -> Result<(), Defect> {
        self.did.push(Did::Abandoned(worker.get()));
        Ok(())
    }

    fn ask(&mut self, asks: M::Asks) {
        let did = M::ask(self, asks);
        self.did.push(did);
    }

    fn release(&mut self, elements: Vec<UnopenedElement<Element>>) {
        let count = elements.len();
        self.registry.push_back(Asked::Release(elements));
        self.did.push(Did::ReleasesOnRegistration(count));
    }

    fn logged(&mut self, _: Option<TraceId>, what: &'static str) {
        self.did.push(Did::Logged(what));
    }

    fn defect(&mut self, _: Option<TraceId>, what: &'static str) {
        self.did.push(Did::Defect(what));
    }
}
