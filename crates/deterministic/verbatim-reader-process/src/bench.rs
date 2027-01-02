//! The replay's side of a reader over a recording: its workers, run one
//! job at a time when the replay says, and its registration thread's stand-in.

// The one module-level exemption: this module is the replay's side of a
// reader, and a failed expectation fails the replay by panicking.
#![expect(
    clippy::expect_used,
    reason = "the replay's side of a reader: a failed expectation fails its replay by panicking"
)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::convert::Infallible;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_model::TraceId;
use verbatim_protocol::peer::recording::ToReader;
use verbatim_protocol::peer::{FromListener, FromOutpost, Id};

use crate::callbacks::{self, Callbacks};
use crate::crew::WorkerId;
use crate::heard::EventTraces;
use crate::job::{self, Catch, Lent, Message, Taken, ToWorker, Took, Unwound};
use crate::registration::{Asked, AskedOf, Handler, Of, Registers, Registrar, Serving};
use crate::rig::Shown;
use crate::win_event::HookRefusals;
use verbatim_reading::platform::UnopenedElement;
use verbatim_reading::platform::{Platform, ReplayMayBlock, Runs};
use verbatim_reading::saved::Saved;
use verbatim_windows_calls::api::{
    Hands, Missed, Refusal, Replayed, ReplayedSink, ReplayedTurns, Sends, Source, Stamp, Stamped,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::object::ObjectId;

/// An element as the replay holds it: its recording id.
pub type Element = ObjectId;
pub use crate::rig::{Did, Given};
use crate::role::Role;
use crate::shell::workers::{Workers, Works};
use crate::shell::{Item, Link, SentPlaces, Unsent};
use verbatim_reading::worker::Worker;

/// What a reader writes Core, all that its threads hand on compared by its
/// serialized form.
pub trait Pair:
    Shown<Element, Job: serde::Serialize, Done: serde::Serialize>
    + Registers<
        Element,
        Delivered: serde::Serialize,
        Answer: serde::Serialize,
        Registration: serde::Serialize,
    > + 'static
{
}

impl Pair for FromOutpost {}

impl Pair for FromListener {}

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
        kind: O::Hears,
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
    /// What the hooks its root asked for are to refuse, until the replay sets them.
    hooks: Option<HookRefusals>,
    /// The refusals its root sent its hook thread, which has not taken them.
    refusals: VecDeque<HookRefusals>,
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
            workers: Workers::default(),
            serving: BTreeMap::new(),
            posted: Rc::default(),
            registry: VecDeque::new(),
            did: Rc::default(),
            places: SentPlaces::FIRST,
            hooks: None,
            refusals: VecDeque::new(),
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

    /// Every effect since this was last asked, for a test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn did(&mut self) -> Vec<Did<M>> {
        self.did.take()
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

    /// The id of each object that a worker keeps, with the worker, of those that
    /// took all they were sent.
    pub fn kept(&self) -> impl Iterator<Item = (WorkerId, Id)> {
        let posted = self.posted.borrow();
        let waited: BTreeSet<WorkerId> = posted.iter().map(|(worker, _)| *worker).collect();
        let serving = self.serving.iter();
        let took = serving.filter(move |(worker, _)| !waited.contains(worker));
        took.flat_map(|(worker, serving)| serving.ids().map(|id| (*worker, id)))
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
            let routed = M::Of::routed(registration.route, registration.kind);
            let (of, kind) = routed.ok_or_else(|| {
                format!(
                    "handler {handler} of the registration part hears {:?} and routes to {:?}, which this reader never registers",
                    registration.kind, registration.route
                )
            })?;
            let sink = self.handlers().sink(of, kind);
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
    pub fn asked(&self) -> Option<String> {
        let asked = self.registry.front()?;
        Some(serde_json::to_string(asked).expect("what is asked serializes"))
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
        if let Err(kept) = std::mem::replace(&mut self.registration, none).end() {
            std::mem::forget(kept);
        }
    }

    /// What the hooks its root asked for since this was last asked are to refuse: the
    /// replay sets them then, and hands what it set to the root.
    pub const fn takes_hooks(&mut self) -> Option<HookRefusals> {
        self.hooks.take()
    }

    /// The first refusals its root sent its hook thread and that has not taken.
    pub fn takes_refusals(&mut self) -> Option<HookRefusals> {
        self.refusals.pop_front()
    }

    /// The traces its events begin.
    #[must_use]
    pub const fn traces(&self) -> &Rc<EventTraces> {
        &self.traces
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
        match M::to_ask(asks) {
            AskedOf::Registration(asked) => {
                let _ = by.send(&asked);
                self.registry.push_back(asked);
            }
            AskedOf::Hooks(refusals) => self.hooks = Some(refusals.into()),
            AskedOf::Refusals(refusals) => {
                let refusals = refusals.into();
                let _ = by.send(&refusals);
                self.refusals.push_back(refusals);
            }
        }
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

    fn job_panicked(&mut self) {
        self.did.borrow_mut().push(Did::JobPanicked);
    }
}
