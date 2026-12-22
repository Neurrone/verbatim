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
use std::convert::Infallible;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::Results;
use verbatim_protocol::peer::batch::{Batch, Done, ListenerBatch, Op, StepOutcome};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::recording::ToReader;
use verbatim_protocol::peer::{
    Addressed, Answer, Ask, Cancel, CancelReason, FromListener, FromOutpost, Handled, HeldView, Id,
    ListenerAsk, ListenerResult, Outcome as Ending, OutpostAsk, OutpostResult, Position,
    RequestNumber, Spent, ToAssignedOutpost, ToListener,
};

use crate::callbacks::{self, Callbacks};
use crate::crew::WorkerId;
use crate::event::EventTraces;
use crate::job::{self, Catch, Lent, Message, Taken, ToWorker, Took, Unwound};
use crate::outbox::Outgoing;
use crate::platform::UnopenedElement;
use crate::platform::{Platform, ReplayMayBlock, Runs};
use crate::reader::Effect;
use crate::registration::{Asked, Handler, Of, Registers, Registrar, Serving};
use crate::rig::Shown;
use crate::saved::Saved;
use verbatim_protocol::peer::EventKind;
use verbatim_windows_calls::api::{
    Hands, Missed, Refusal, Replayed, ReplayedSink, ReplayedTurns, Sends, Source, Stamp, Stamped,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::object::ObjectId;

/// An element as the replay holds it: its recording id.
pub type Element = ObjectId;
use crate::rig::unstrayed;
pub use crate::rig::{Did, Given};
use crate::role::Role;
use crate::shell::workers::{Workers, Works};
use crate::shell::{self, Item, Left, Link, SentPlaces, Unsent};
use crate::worker::{Outcome, Worker};

/// A reader's side of its pair, as a test writes Core's messages to it
/// and reads its answers, with what its process does for its role alone.
pub trait Pair:
    Shown<Element, Job: serde::Serialize, Done: serde::Serialize>
    + Registers<
        Element,
        Delivered: serde::Serialize,
        Answer: serde::Serialize,
        Registration: serde::Serialize,
    > + 'static
{
    /// What Core writes the reader.
    type To: std::fmt::Debug;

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

/// What a reader's threads and callbacks handed its root, each item by the
/// number of the recorded `send` it was matched to, until the root takes it.
/// Every sink and thread of the reader's shares it, so an item is handed on
/// where the live one sends it, a callback's inside the callback.
#[derive(Debug)]
pub struct Handed<M: Pair>(Rc<RefCell<HandedItems<M>>>);

/// The items of a [`Handed`].
type HandedItems<M> = BTreeMap<NonZeroU64, Stamped<Item<Element, M>>>;

impl<M: Pair> Default for Handed<M> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<M: Pair> Clone for Handed<M> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<M: Pair> Handed<M> {
    /// Hands `item` to the root by `by`. One the recording holds no `send` of
    /// was listed as it was handed on, and is no root's to take: its elements
    /// are let go here with no word, since dropping them is not the reader's
    /// act.
    pub fn hand(&self, item: Item<Element, M>, by: &impl Hands) {
        let handed = by.send(item);
        if let Stamp::Line(sent) = handed.stamp() {
            self.0.borrow_mut().insert(sent, handed);
        } else {
            std::mem::forget(handed);
        }
    }

    /// Takes the item matched to the `send` whose line is numbered `sent`;
    /// none where no replayed thread or callback made it.
    #[must_use]
    pub fn take(&self, sent: NonZeroU64) -> Option<Stamped<Item<Element, M>>> {
        self.0.borrow_mut().remove(&sent)
    }
}

/// The replay's side of a UI Automation handler's callbacks: over the
/// recording's answers, what is heard handed to the root.
struct Heard<S, M: Pair> {
    answers: S,
    traces: Rc<EventTraces>,
    root: Handed<M>,
}

impl<S: Source + Clone, M: Pair> Callbacks<M::Delivered> for Heard<S, M> {
    type Api = Replayed<S>;

    fn traces(&self) -> &EventTraces {
        &self.traces
    }

    /// Dropped where the recording's was.
    fn reading<T>(&self, read: impl FnOnce(&mut Replayed<S>) -> T) -> Result<T, Refusal> {
        let mut answers = self.answers.clone();
        match answers.dropped() {
            Some(why) => Err(why),
            None => Ok(read(&mut Replayed::new(answers))),
        }
    }

    fn hand(&self, heard: M::Delivered) {
        let by = ReplayedTurns(self.answers.clone());
        self.root.hand(Item::Delivered(heard), &by);
    }
}

impl<S: Source + Clone + 'static, M: Pair> Heard<S, M> {
    /// The sink of a handler of `of`'s that hears events of `kind`.
    fn sink<O: Of<Delivered<Element> = M::Delivered> + 'static>(
        &self,
        of: O,
        kind: EventKind,
    ) -> ReplayedSink {
        let callbacks = Self {
            answers: self.answers.clone(),
            traces: Rc::clone(&self.traces),
            root: self.root.clone(),
        };
        ReplayedSink::new(move |callback, number| {
            callbacks::uia(&callbacks, (of, kind), callback, number)
        })
    }
}

/// A reader's workers and its registration thread, and what its root asked
/// for, which writes Core messages `M`.
#[derive(Debug)]
pub struct Bench<M: Pair, S: Source + Clone> {
    /// The recording's answers, which every platform it makes shares.
    answers: S,
    /// How its workers' platforms run their steps, from its `Start`.
    runs: Runs,
    /// Its registrations, as its registration thread serves them.
    registration: Serving<Replayed<S>>,
    /// The traces its events begin.
    traces: Rc<EventTraces>,
    /// What its threads and callbacks handed its root.
    handed: Handed<M>,
    /// What the next message says Core holds.
    pub held: HeldView,
    /// Its workers as its root's main thread reaches them.
    workers: Workers<Channel<M>>,
    /// Its workers' threads, each until it takes its end.
    serving: BTreeMap<WorkerId, job::Serving<Replayed<S>>>,
    /// What its workers were sent and have not taken, in order.
    posted: Rc<RefCell<Queued<M>>>,
    /// What the registration thread is asked and has not made.
    registry: VecDeque<Asked<Element, M::Registration>>,
    did: Rc<RefCell<Vec<Did<M>>>>,
    /// The places of its messages to Core, which the shell counts.
    places: SentPlaces,
}

/// What a bench's workers were sent, with the worker of each.
type Queued<M> = VecDeque<(WorkerId, ToWorker<Element, M>)>;

/// A bench's worker as its root's main thread reaches it.
#[derive(Debug)]
pub struct Channel<M: Pair> {
    id: WorkerId,
    posted: Rc<RefCell<Queued<M>>>,
    did: Rc<RefCell<Vec<Did<M>>>>,
}

impl<M: Pair> Works<Element, M> for Channel<M> {
    /// The replay runs a worker's thread until it takes its end, after which
    /// the root's main thread holds it no more.
    type Unsent = Infallible;

    fn post(&mut self, message: ToWorker<Element, M>, by: &impl Sends) -> Result<(), Infallible> {
        let _ = by.send(&message);
        if let Message::Job(Lent(job, _)) = &message.0 {
            let given = Given::of(job);
            self.did.borrow_mut().push(Did::Gave(self.id.get(), given));
        }
        self.posted.borrow_mut().push_back((self.id, message));
        Ok(())
    }

    fn abandon(&mut self) {
        self.did.borrow_mut().push(Did::Abandoned(self.id.get()));
    }
}

/// `C`, checking a job that returned to have dropped no unopened element on
/// its way: outside the catch, so that a failed check is never caught as the
/// job's panic, and what an unwind drops strays, as it does live.
struct Unstrayed<C>(C);

impl<C: Catch> Catch for Unstrayed<C> {
    fn catch<T>(self, run: impl FnOnce() -> T) -> Result<T, Unwound> {
        let strays = crate::rig::Strays::before();
        let ran = self.0.catch(run)?;
        strays.none();
        Ok(ran)
    }
}

/// Catches nothing: a panic fails the replay, or the test.
#[derive(Clone, Copy, Debug)]
pub struct Uncaught;

impl Catch for Uncaught {
    fn catch<T>(self, run: impl FnOnce() -> T) -> Result<T, Unwound> {
        Ok(run())
    }
}

impl<M: Pair, S: Source + Clone + 'static> Bench<M, S> {
    /// A bench over a process's recorded answers, whose workers' platforms
    /// run their steps as `runs` says, and whose events begin `traces`.
    #[must_use]
    pub fn over(answers: S, runs: Runs, traces: Rc<EventTraces>) -> Self {
        Self {
            runs,
            registration: Serving::new(Registrar::default(), Replayed::new(answers.clone())),
            answers,
            traces,
            handed: Handed::default(),
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            workers: Workers::default(),
            serving: BTreeMap::new(),
            posted: Rc::default(),
            registry: VecDeque::new(),
            did: Rc::default(),
            places: SentPlaces::FIRST,
        }
    }

    /// Its count of places on the pipe to Core, restored from a root part:
    /// its next message takes the place `next`.
    pub fn sent_from(&mut self, next: SentPlaces) {
        self.places = next;
    }

    /// A platform over the recording's answers.
    #[must_use]
    pub fn platform(&self) -> Platform<Replayed<S>> {
        Platform::new(Replayed::new(self.answers.clone()), self.runs)
    }

    /// Does what a root asked, through the shell's neutral half, dropping
    /// no element on its way, and has each worker that has no job before its
    /// end take it.
    ///
    /// # Panics
    ///
    /// When an effect ends the reader, which none does on the bench.
    #[track_caller]
    pub fn take(&mut self, effects: Vec<Effect<Element, M>>) {
        unstrayed(|| {
            let mut left = Left::default();
            let start = self.before();
            if let Err(ending) = shell::make(self, effects, &start, &mut left) {
                panic!("an effect ended the bench's reader: {ending:?}");
            }
            self.take_ends();
        });
    }

    /// Every effect since this was last asked, for a test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn did(&mut self) -> Vec<Did<M>> {
        self.did.take()
    }

    /// The effects not yet taken, which a test's end checks are none.
    #[must_use]
    pub fn untaken(&self) -> std::cell::Ref<'_, [Did<M>]> {
        std::cell::Ref::map(self.did.borrow(), Vec::as_slice)
    }

    /// Runs the job given first, and says what its worker posts, dropping
    /// no element on its way.
    ///
    /// # Panics
    ///
    /// When the job tells anything but its outcome.
    #[track_caller]
    pub fn run(&mut self) -> Option<(WorkerId, Outcome<Element, M>)> {
        unstrayed(|| {
            let id = self.posted.borrow().front().map(|(id, _)| *id)?;
            match self.serve(id, Uncaught)? {
                Ok(Taken::Told(Item::Completed(id, outcome, _))) => Some((id, outcome)),
                other => panic!("worker {} told otherwise: {other:?}", id.get()),
            }
        })
    }

    /// Has each worker whose end comes before any job of its own take it.
    fn take_ends(&mut self) {
        let mut busy = BTreeSet::new();
        let mut ending = Vec::new();
        for (id, message) in self.posted.borrow().iter() {
            match message.0 {
                Message::Job(..) => {
                    busy.insert(*id);
                }
                Message::End(_) if !busy.contains(id) => ending.push(*id),
                Message::End(_) => {}
            }
        }
        for id in ending {
            let ended = self.serve(id, Uncaught);
            assert!(matches!(ended, Some(Ok(Taken::Ended))), "{ended:?}");
        }
    }

    /// Has worker `id` take the first message sent it and not yet taken, by
    /// the body its live thread runs, a job under `catch`; `None` when it was
    /// sent none. A job that returned is checked to drop no element on its
    /// way.
    ///
    /// # Panics
    ///
    /// When a job that returned dropped an element.
    #[track_caller]
    pub fn serve(&mut self, id: WorkerId, catch: impl Catch) -> Option<Took<Element, Missed, M>> {
        let serving = self.serving.get_mut(&id)?;
        let mut posted = self.posted.borrow_mut();
        let place = posted.iter().position(|(worker, _)| *worker == id)?;
        let (_, message) = posted.remove(place)?;
        drop(posted);
        let took = serving.take(message, Unstrayed(catch));
        if matches!(took, Ok(Taken::Ended)) {
            // It lets go of all it keeps.
            self.serving.remove(&id);
        }
        Some(took)
    }

    /// The first message sent worker `id` and not yet taken, as the live
    /// root's `send` writes it; `None` when it was sent none.
    ///
    /// # Panics
    ///
    /// When the message does not serialize, which every one does.
    #[must_use]
    pub fn sent_to(&self, id: WorkerId) -> Option<String>
    where
        <M as Role<Element>>::Job: serde::Serialize,
        <M as Role<Element>>::Done: serde::Serialize,
    {
        let posted = self.posted.borrow();
        let (_, message) = posted.iter().find(|(worker, _)| *worker == id)?;
        Some(serde_json::to_string(message).expect("a worker's message serializes"))
    }

    /// Whether worker `id`'s thread runs: its root started it, and it has not
    /// taken its end, which its main thread, letting it go, may have sent.
    #[must_use]
    pub fn runs_worker(&self, id: WorkerId) -> bool {
        self.serving.contains_key(&id)
    }

    /// Holds `worker` as worker `id`, for its main thread and as its thread.
    fn man(&mut self, id: WorkerId, worker: Worker<Replayed<S>>) -> Channel<M> {
        self.serving.insert(id, job::Serving::new(id, worker));
        Channel {
            id,
            posted: Rc::clone(&self.posted),
            did: Rc::clone(&self.did),
        }
    }

    /// Worker `id`, abandoned before the point its reader is restored at,
    /// which wrote no part: it takes only its end.
    pub fn restore_abandoned(&mut self, id: WorkerId) {
        let worker = Worker::new(id, self.platform(), ReplayMayBlock);
        let channel = self.man(id, worker);
        self.workers.hold(id, channel);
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
        let channel = self.man(id, worker);
        self.workers.hold(id, channel);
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
            let of = M::Of::routed(registration.route).ok_or_else(|| {
                format!(
                    "handler {handler} of the registration part routes to {:?}, which this reader never registers",
                    registration.route
                )
            })?;
            let sink = self.handlers().sink(of, registration.kind);
            self.answers.handled(handler, sink);
        }
        self.registration = Serving::new(registrar, Replayed::new(self.answers.clone()));
        Ok(())
    }

    /// The callbacks of the handlers its registration thread adds.
    fn handlers(&self) -> Heard<S, M> {
        Heard {
            answers: self.answers.clone(),
            traces: Rc::clone(&self.traces),
            root: self.handed.clone(),
        }
    }

    /// The first thing the registration thread was asked and has not taken,
    /// as the live root's `send` writes it; `None` when it was asked nothing
    /// more.
    ///
    /// # Panics
    ///
    /// When it does not serialize, which all does.
    #[must_use]
    pub fn asked(&self) -> Option<serde_json::Value> {
        let asked = self.registry.front()?;
        Some(serde_json::to_value(asked).expect("what is asked serializes"))
    }

    /// Has the registration thread take the first thing it was asked and
    /// has not taken, by the body the live one runs, under `catch`, and
    /// gives what it tells the root. An item that returned is checked to
    /// drop no element on its way.
    ///
    /// # Panics
    ///
    /// When an item that returned dropped an element.
    #[track_caller]
    pub fn register(&mut self, catch: impl Catch) -> Option<Item<Element, M>> {
        let asked = self.registry.pop_front()?;
        let handlers = self.handlers();
        let sink = |of, kind| handlers.sink(of, kind);
        (self.registration).take(asked, &ReplayMayBlock, sink, Unstrayed(catch))
    }

    /// Has the registration thread end its registrations, as the live one does
    /// at its reader's clean end; those of one that panicked are kept.
    pub fn end_registrations(&mut self) {
        let none = Serving::new(Registrar::default(), Replayed::new(self.answers.clone()));
        std::mem::forget(std::mem::replace(&mut self.registration, none).end());
    }

    /// What its threads and callbacks handed its root, which every sink of its
    /// reader's shares.
    #[must_use]
    pub const fn handed(&self) -> &Handed<M> {
        &self.handed
    }

    /// Hands its root to what `handed` holds, which sinks made before the
    /// bench share.
    #[must_use]
    pub fn handing(self, handed: Handed<M>) -> Self {
        Self { handed, ..self }
    }

    /// How many objects a worker keeps.
    #[must_use]
    pub fn kept(&self, worker: u64) -> usize {
        let mut workers = self.serving.iter();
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
            | Did::Recording(_)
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
                | Did::Recording(_)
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
                | Did::Recording(_)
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

impl<M: Pair, S: Source + Clone + 'static> Bench<M, S> {
    /// Its thread's turns, by which it hands on what its root's start
    /// makes, before its first turn.
    #[must_use]
    pub fn before(&self) -> ReplayedTurns<S> {
        ReplayedTurns(self.answers.clone())
    }
}

/// The bench's link: what the shell's neutral half makes, written down
/// for a test, or the replay, to take ([`Bench::did`]), the workers and
/// registration thread run when the replay says.
impl<M: Pair, S: Source + Clone + 'static> Link<Element, M> for Bench<M, S> {
    type Worker = Channel<M>;

    /// Fails exactly where the recording holds the write failing as it was
    /// made, so the replayed reader stops where the live one did.
    fn send(&mut self, message: M, _: &Body, at: NonZeroU32, _: &impl Sends) -> Result<(), Unsent> {
        if let Some(error) = self.answers.unwritten(at) {
            return Err(Unsent::Failed(error));
        }
        self.did.borrow_mut().push(Did::Sent(message));
        Ok(())
    }

    fn workers(&mut self) -> &mut Workers<Channel<M>> {
        &mut self.workers
    }

    fn places(&mut self) -> &mut SentPlaces {
        &mut self.places
    }

    fn start(&mut self, worker: WorkerId) -> Channel<M> {
        self.did.borrow_mut().push(Did::Started(worker.get()));
        let made = Worker::new(worker, self.platform(), ReplayMayBlock);
        self.man(worker, made)
    }

    fn ended(&mut self, worker: WorkerId, _: Channel<M>) {
        self.did.borrow_mut().push(Did::Ended(worker.get()));
    }

    fn keep(&mut self, unsent: Infallible) {
        match unsent {}
    }

    fn ask(&mut self, asks: M::Asks, by: &impl Sends) {
        self.did.borrow_mut().push(M::asked(&asks));
        let asked = M::to_ask(asks);
        let _ = by.send(&asked);
        self.registry.push_back(asked);
    }

    fn release(&mut self, elements: Vec<UnopenedElement<Element>>, by: &impl Sends) {
        let count = elements.len();
        let asked = Asked::release(elements);
        let _ = by.send(&asked);
        self.registry.push_back(asked);
        self.did
            .borrow_mut()
            .push(Did::ReleasesOnRegistration(count));
    }

    /// A replayed reader copies nothing, and takes the item its start posted from
    /// its line.
    fn record(&mut self, message: ToReader, _: &impl Sends) {
        self.did.borrow_mut().push(Did::Recording(message));
    }

    fn logged(&mut self, _: Option<TraceId>, what: &'static str) {
        self.did.borrow_mut().push(Did::Logged(what));
    }

    fn defect(&mut self, _: Option<TraceId>, what: &'static str) {
        self.did.borrow_mut().push(Did::Defect(what));
    }
}
