//! The fake peers. Each keeps the protocol and gives its work to workers,
//! which do one job at a time in the order given
//! (`docs/design/rewrite/design.md`, "The outpost"). The simulator says when
//! a worker's job is done.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU64;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Batch, Done, Filters, Missing, NodeRead, Op, Results, StepOutcome, Subject, Vitals,
};
use verbatim_model::peer::fixtures::{self, Of, Side};
use verbatim_model::peer::{
    Answer, Cancel, CancelReason, Follow, FromListener, FromOutpost, HeldView, Id, IdRef, Keeper,
    ListenerAsk, ListenerResult, NamesIds, Node, Outcome, OutpostAsk, OutpostResult,
    PeerGeneration, Position, ProcessKey, RequestNumber, Tell, Time, ToAssignedOutpost, ToListener,
    ToUnassignedOutpost, Told,
};
use verbatim_model::property::{
    PropertyAnswer, PropertyId, PropertyValue, PropertyValues, RuntimeId,
};
use verbatim_model::{KeySeq, Pid, UtteranceId};

use verbatim_core_rewrite::{SpeechProgress, ToChild};

use crate::Process;
use crate::check::{Broken, Rule, Wrong};

/// What Core asks a peer, whatever its pair.
#[derive(Debug)]
pub(crate) enum Asked {
    /// Steps.
    Steps(Batch),
    /// A follow of a node, an outpost's.
    Follow(Follow),
    /// The listener's filters.
    Filters(Filters),
    /// How it is.
    Ping,
    /// That it has no work left.
    Barrier,
}

/// A message of Core's to a child, whatever its pair
/// (`docs/design/protocol.md`, change 3), as the simulator's peers and its
/// side of Core's pipes take it.
#[derive(Debug)]
pub(crate) enum Sent {
    /// A request.
    Ask {
        number: RequestNumber,
        deadline: Option<Time>,
        held: HeldView,
        asked: Asked,
    },
    /// Requests Core no longer awaits.
    Cancel(Cancel),
    /// The held view alone, or how far Core has stepped an outpost with no
    /// program, which holds no ids.
    Held(HeldView),
    /// What names no object: an outpost's program, or the runs the
    /// listener watches.
    Other,
}

impl From<ToChild> for Sent {
    fn from(message: ToChild) -> Self {
        let ask = |number, deadline, held, asked| Self::Ask {
            number,
            deadline,
            held,
            asked,
        };
        match message {
            ToChild::Listener(ToListener::Ask(sent)) => {
                let asked = match sent.ask {
                    ListenerAsk::Steps(batch) => Asked::Steps(batch.into_batch()),
                    ListenerAsk::SetFilters(filters) => Asked::Filters(filters),
                    ListenerAsk::Ping => Asked::Ping,
                    ListenerAsk::Barrier => Asked::Barrier,
                };
                ask(sent.number, sent.deadline, sent.held, asked)
            }
            ToChild::Assigned(ToAssignedOutpost::Ask(sent)) => {
                let asked = match sent.ask {
                    OutpostAsk::Steps(batch) => Asked::Steps(batch),
                    OutpostAsk::Follow(follow) => Asked::Follow(follow),
                    OutpostAsk::Ping => Asked::Ping,
                    OutpostAsk::Barrier => Asked::Barrier,
                };
                ask(sent.number, sent.deadline, sent.held, asked)
            }
            ToChild::Unassigned(ToUnassignedOutpost::Ping {
                number,
                deadline,
                handled,
            }) => ask(number, deadline, unassigned(handled), Asked::Ping),
            ToChild::Listener(ToListener::Cancel(cancel))
            | ToChild::Assigned(ToAssignedOutpost::Cancel(cancel)) => Self::Cancel(cancel),
            ToChild::Listener(ToListener::HeldView(held))
            | ToChild::Assigned(ToAssignedOutpost::HeldView(held)) => Self::Held(held),
            ToChild::Unassigned(ToUnassignedOutpost::Handled(handled)) => {
                Self::Held(unassigned(handled))
            }
            ToChild::Listener(ToListener::Watch(_))
            | ToChild::Unassigned(ToUnassignedOutpost::Assign(_)) => Self::Other,
        }
    }
}

/// The held view of an outpost with no program, which holds no ids.
fn unassigned(handled: verbatim_model::peer::Handled) -> HeldView {
    HeldView {
        handled,
        ids: BTreeSet::new(),
    }
}

impl Sent {
    /// Takes it by `side`'s rules of the protocol.
    ///
    /// # Errors
    ///
    /// How it breaks them.
    pub(crate) fn read(&mut self, side: &mut Side) -> Result<(), String> {
        match self {
            Self::Ask {
                number,
                held,
                asked,
                ..
            } => {
                let mut nothing = ();
                let named: &mut dyn NamesIds = match asked {
                    Asked::Steps(batch) => batch,
                    Asked::Follow(follow) => follow,
                    Asked::Filters(filters) => filters,
                    Asked::Ping | Asked::Barrier => &mut nothing,
                };
                side.read(held, Some((*number, named)), &[])
            }
            Self::Cancel(cancel) => {
                let cancelled = cancel.cancelled.iter().map(|(number, _)| *number);
                let cancelled: Vec<RequestNumber> = cancelled.collect();
                side.read(&cancel.held, None, &cancelled)
            }
            Self::Held(held) => side.read(held, None, &[]),
            Self::Other => Ok(()),
        }
    }
}

/// A message of a peer's, of its pair.
#[derive(Debug)]
pub(crate) enum Wrote {
    /// The listener's.
    Listener(FromListener),
    /// An outpost's.
    Outpost(FromOutpost),
}

impl Wrote {
    /// What request it is of.
    pub(crate) const fn of(&self) -> Of {
        match self {
            Self::Listener(message) => Of::listener(message),
            Self::Outpost(message) => Of::outpost(message),
        }
    }

    /// Counts it as sent by `side`; whether its request was open.
    pub(crate) fn sent(&mut self, side: &mut Side) -> bool {
        let of = self.of();
        match self {
            Self::Listener(message) => side.send(message, of),
            Self::Outpost(message) => side.send(message, of),
        }
    }

    /// The kind of event it tells, and the follow it tells it under.
    fn event(&self) -> Option<(Option<RequestNumber>, EventKind)> {
        match self {
            Self::Listener(FromListener::Event(tell)) => Some((None, tell.kind)),
            Self::Outpost(FromOutpost::Event { follow, tell }) => Some((Some(*follow), tell.kind)),
            _ => None,
        }
    }
}

/// A worker's job.
#[derive(Debug)]
enum Job {
    /// Answer a request.
    Ask(RequestNumber, Asked),
    /// Speak an utterance of this fence.
    Speak(UtteranceId, KeySeq),
}

/// What a job waits for, by which the simulator times it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The application's answer.
    Application(RequestNumber),
    /// Windows.
    Windows,
    /// The voice.
    Voice,
}

/// A peer's workers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// The worker in charge, which runs batches: the listener has one for
    /// each program it has heard of, and one for batches that name no
    /// element of a program's.
    Reading(Option<Pid>),
    /// The worker that registers follows.
    Registering,
    /// The speech process's voice.
    Speaking,
}

/// A worker: the job it runs, by the number of its call, and those behind.
#[derive(Debug, Default)]
struct Worker {
    running: Option<(u64, Job)>,
    waiting: VecDeque<Job>,
}

/// What an application does, as its readers hear it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Happened {
    /// The focus moved.
    Focus,
    /// What has the focus changed.
    Changed,
    /// This window came to the front.
    Foreground,
    /// This application exited.
    Exited(Pid),
}

/// What a fake peer takes.
#[derive(Debug)]
pub(crate) enum Heard {
    /// A message of Core's.
    Message(Sent),
    /// An utterance to speak, of this fence.
    Say(UtteranceId, KeySeq),
    /// The newest key pressed.
    Pressed(KeySeq),
    /// The job of this call, about this window, is done; whether its object
    /// or its program was gone.
    Did(u64, u64, bool),
    /// This application did something in this window.
    Happened(Pid, u64, Happened),
}

/// What a fake peer does.
#[derive(Debug)]
pub(crate) enum Does {
    /// Sends Core a message.
    Send(Wrote),
    /// Begins the job of this call.
    Begin(u64, Takes),
    /// Abandons the worker of a batch, which Core had withdrawn before or not.
    Stopped(bool),
    /// Finds a rule broken.
    Broke(Broken),
    /// Tells Core what its speech reached.
    Progress(SpeechProgress),
}

/// The object the step `op` names.
fn names(op: &Op) -> Option<Id> {
    match op {
        Op::Read(read) => about(&read.subject),
        Op::Activate(activate) => about(&activate.subject),
        _ => None,
    }
}

fn about(subject: &Subject) -> Option<Id> {
    match subject {
        Subject::Node(node) => Some(node.id()),
        Subject::Token(token, _) => Some(token.id()),
        _ => None,
    }
}

/// A fake peer, whatever its role: what it is asked says what it does.
#[derive(Debug, Default)]
pub(crate) struct Fake {
    side: Side,
    /// What waits for Core to have stepped more of its messages.
    waiting: VecDeque<Wrote>,
    workers: BTreeMap<Place, Worker>,
    /// The calls of workers abandoned to them.
    abandoned: BTreeSet<u64>,
    /// How many jobs have begun.
    calls: u64,
    /// Whether it is the listener, which tells every exit from its start
    /// (`docs/design/protocol.md`, change 4).
    listener: bool,
    /// Whether the listener has applied its first filters, and so tells
    /// events.
    filtered: bool,
    /// Its follows of nodes.
    nodes: BTreeSet<RequestNumber>,
    /// The newest key pressed.
    newest: KeySeq,
    /// Its run, by which its elements' runtime ids differ from any other's.
    run: u64,
    minted: u64,
    /// The runtime id of each element it has told an event of, and whose it is.
    elements: BTreeMap<Id, (RuntimeId, Pid)>,
    /// The objects an abandoned worker had, which are lost.
    lost: BTreeSet<Id>,
    /// Whether it reads one application, whose worker keeps what it reads. The
    /// listener's root keeps its elements.
    outpost: bool,
    /// The window of what it last read or heard of.
    window: u64,
    wrong: Option<Wrong>,
    does: Vec<Does>,
}

/// What a fake peer shows of itself.
#[derive(Debug)]
pub(crate) struct Shown {
    /// The requests it has yet to end.
    pub(crate) open: BTreeSet<RequestNumber>,
    /// How many objects it keeps, and how many of them Core last named.
    pub(crate) kept: (usize, usize),
    /// Whether it has abandoned workers.
    pub(crate) abandoned: bool,
}

impl Process for Fake {
    type Input = Heard;
    type Effect = Does;
    type Dump = Shown;

    fn step(&mut self, heard: Heard, _now: Time) -> Vec<Does> {
        match heard {
            Heard::Message(message) => self.read(message),
            Heard::Say(utterance, fence) => {
                self.begin(Place::Speaking, Job::Speak(utterance, fence));
                self.drop_old();
            }
            Heard::Pressed(key) => {
                self.newest = key;
                self.drop_old();
            }
            Heard::Did(call, window, gone) => {
                self.window = window;
                self.did(call, gone);
            }
            Heard::Happened(pid, window, happened) => {
                self.window = window;
                self.tell(pid, happened);
            }
        }
        while !self.side.full() {
            let Some(answer) = self.waiting.pop_front() else {
                break;
            };
            self.post(answer);
        }
        std::mem::take(&mut self.does)
    }

    /// Its root waits for no time.
    fn next_due(&self) -> Option<Time> {
        None
    }

    fn dump(&self) -> Shown {
        Shown {
            open: self.side.open.clone(),
            kept: (self.side.kept.len(), self.side.held.ids.len()),

            abandoned: !self.abandoned.is_empty(),
        }
    }
}

impl Fake {
    /// Whether it is the listener, and so tells Core of an exit.
    pub(crate) const fn listens(&self) -> bool {
        self.listener
    }

    /// The process of `generation`, the listener or one that reads
    /// `window`'s application.
    pub(crate) fn new(
        generation: PeerGeneration,
        listener: bool,
        window: u64,
        wrong: Option<Wrong>,
    ) -> Self {
        Self {
            run: generation.0.0.get(),
            listener,
            outpost: window != 0,
            window,
            wrong,
            ..Self::default()
        }
    }

    /// Whether a message waits for Core to step others.
    pub(crate) fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn is(&self, wrong: Wrong) -> bool {
        self.wrong == Some(wrong)
    }

    fn broke(&mut self, rule: Rule, how: String) {
        self.does.push(Does::Broke(Broken::new(rule, how)));
    }

    // Its workers.

    fn begin(&mut self, place: Place, job: Job) {
        self.workers
            .entry(place)
            .or_default()
            .waiting
            .push_back(job);
        self.go_on(place);
    }

    /// Has an idle worker begin its next job, unless Core has ended it.
    fn go_on(&mut self, place: Place) {
        let worker = self.workers.entry(place).or_default();
        while worker.running.is_none()
            && let Some(job) = worker.waiting.pop_front()
        {
            let takes = match &job {
                Job::Ask(number, _) if !self.side.open.contains(number) => continue,
                Job::Ask(number, _) if matches!(place, Place::Reading(_)) => {
                    Takes::Application(*number)
                }

                Job::Speak(..) => Takes::Voice,
                Job::Ask(..) => Takes::Windows,
            };
            self.calls = self.calls.saturating_add(1);
            worker.running = Some((self.calls, job));
            self.does.push(Does::Begin(self.calls, takes));
        }
    }

    fn did(&mut self, call: u64, gone: bool) {
        self.abandoned.remove(&call);
        let mut workers = self.workers.iter_mut();
        let done = workers.find_map(|(place, worker)| {
            let done = worker.running.take_if(|(running, _)| *running == call)?;
            Some((*place, done.1))
        });
        let Some((place, job)) = done else { return };
        match job {
            Job::Ask(number, asked) => self.ran(number, &asked, gone),

            Job::Speak(utterance, _) => {
                let mark = SpeechProgress::Mark { utterance, mark: 0 };
                self.does.push(Does::Progress(mark));
                self.ended(utterance);
            }
        }
        self.go_on(place);
    }

    /// Core stops a request in another's way: a worker stuck in its call is
    /// abandoned to it, with the objects it has. Returns whether one was.
    fn stop(&mut self, number: RequestNumber) -> bool {
        let is = |job: &Job| matches!(job, Job::Ask(running, _) if *running == number);
        let mut reading = self.workers.iter_mut();
        let stuck = reading.find_map(|(place, worker)| {
            let reads = matches!(place, Place::Reading(_));
            let stuck = worker.running.take_if(|(_, job)| reads && is(job))?;
            Some((*place, stuck.0))
        });
        let Some((place, call)) = stuck else {
            return false;
        };
        self.abandoned.insert(call);
        if self.outpost {
            self.lost.extend(self.side.kept.keys());
        }
        self.go_on(place);
        true
    }

    /// Drops the utterances older than the newest key.
    fn drop_old(&mut self) {
        let newest = self.newest;
        let old = |job: &Job| matches!(job, Job::Speak(_, fence) if *fence < newest);
        let worker = self.workers.entry(Place::Speaking).or_default();
        let running = worker.running.take_if(|(_, job)| old(job));
        let mut dropped: Vec<Job> = running.into_iter().map(|(_, job)| job).collect();
        let (gone, kept): (Vec<_>, Vec<_>) = worker.waiting.drain(..).partition(old);
        dropped.extend(gone);
        worker.waiting.extend(kept);
        for job in dropped {
            if let Job::Speak(utterance, _) = job {
                self.ended(utterance);
            }
        }
        self.go_on(Place::Speaking);
    }

    fn ended(&mut self, utterance: UtteranceId) {
        let ends = match self.wrong {
            Some(Wrong::LosesUtterances) => 0,
            Some(Wrong::EndsUtterancesTwice) => 2,
            _ => 1,
        };
        for _ in 0..ends {
            let ended = SpeechProgress::Ended { utterance };
            self.does.push(Does::Progress(ended));
        }
    }

    // Its pipe.

    /// Sends `wrote` once its window has room. An event takes the place of
    /// one that still waits.
    fn send(&mut self, wrote: Wrote) {
        let new = wrote.event();
        self.waiting
            .retain(|old| new.is_none() || old.event() != new);
        self.waiting.push_back(wrote);
    }

    /// Sends the answer `answer`, as its pair writes it.
    fn answer(&mut self, answer: Answer<Results>) {
        let wrote = self.steps_answer(answer);
        self.send(wrote);
    }

    /// The steps answer `answer`, as its pair writes it.
    fn steps_answer(&self, answer: Answer<Results>) -> Wrote {
        if self.listener {
            Wrote::Listener(fixtures::listener(answer))
        } else {
            Wrote::Outpost(fixtures::outpost(answer))
        }
    }

    /// Puts `wrote` on the pipe, unless Core has ended its request or the
    /// follow it is of.
    fn post(&mut self, mut wrote: Wrote) {
        let open = match wrote.of() {
            Of::Answer(number) | Of::Follow(number) => self.side.open.contains(&number),
            Of::Nothing => true,
        };
        if !open {
            return;
        }
        wrote.sent(&mut self.side);
        if self.is(Wrong::Miscounts) {
            self.side.counted.count();
        }
        self.does.push(Does::Send(wrote));
    }

    fn read(&mut self, mut message: Sent) {
        let before = self.side.kept.clone();
        let open = self.side.open.clone();
        if let Err(how) = message.read(&mut self.side) {
            self.broke(Rule::Protocol, how);
        }
        match self.wrong {
            Some(Wrong::ReleasesAll) => self.side.kept.clear(),
            Some(Wrong::ReleasesNothing) => self.side.kept = before,
            Some(Wrong::KeepsCancelled) => self.side.open.extend(&open),
            _ => {}
        }
        match message {
            Sent::Ask { number, asked, .. } => self.ask(number, asked),
            Sent::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    if reason == CancelReason::ForegroundStop && self.stop(number) {
                        self.does.push(Does::Stopped(!open.contains(&number)));
                    }
                }
            }
            // The simulated listener tells of no process, so Core has it
            // watch its own alone, which runs as long as Core; a simulated
            // outpost reads the application of its window.
            Sent::Held(_) | Sent::Other => {}
        }
    }

    fn ask(&mut self, number: RequestNumber, asked: Asked) {
        match asked {
            Asked::Ping | Asked::Barrier if !self.is(Wrong::PingsItsWorker) => {
                self.ran(number, &asked, false);
            }
            // The listener's filters are answered once its start's
            // registrations are made, which the registering worker stands
            // for.
            Asked::Follow(_) | Asked::Filters(_) => {
                self.begin(Place::Registering, Job::Ask(number, asked));
            }
            Asked::Steps(ref batch) => {
                let mut named = batch.steps().iter().filter_map(names);
                let of = named.find_map(|id| self.elements.get(&id));
                let place = Place::Reading(of.map(|(_, pid)| *pid));
                self.begin(place, Job::Ask(number, asked));
            }
            Asked::Ping | Asked::Barrier => {
                self.begin(Place::Reading(None), Job::Ask(number, asked));
            }
        }
    }

    fn mint<K>(&mut self) -> IdRef<K> {
        self.minted = self.minted.saturating_add(1);
        fixtures::sent(self.minted, self.window)
    }

    /// Answers `asked`, if Core still awaits it: a worker's answer after
    /// its request was cancelled keeps nothing and opens no follow.
    fn ran(&mut self, number: RequestNumber, asked: &Asked, gone: bool) {
        if !self.side.open.contains(&number) {
            if self.is(Wrong::KeepsUnsent) {
                let unsent = Position(NonZeroU64::MAX);
                let kept = self.mint::<Node>();
                self.side.kept.insert(kept.id(), unsent);
            }
            return;
        }
        let batch = match asked {
            Asked::Steps(batch) => batch,
            Asked::Follow(follow) => {
                self.watch(number, follow, gone);
                return;
            }
            Asked::Filters(_) => {
                self.filtered = true;
                let set = Outcome::Result(ListenerResult::FiltersSet);
                self.send(Wrote::Listener(FromListener::Answer(Answer {
                    number,
                    outcome: set,
                })));
                return;
            }
            Asked::Ping => {
                let vitals = Vitals {
                    stalled: false,
                    abandoned: u32::try_from(self.abandoned.len()).unwrap_or(u32::MAX),
                };
                let wrote = if self.listener {
                    let outcome = Outcome::Result(ListenerResult::Pong(vitals));
                    Wrote::Listener(FromListener::Answer(Answer { number, outcome }))
                } else {
                    let outcome = Outcome::Result(OutpostResult::Pong(vitals));
                    Wrote::Outpost(FromOutpost::Answer(Answer { number, outcome }))
                };
                self.send(wrote);
                return;
            }
            Asked::Barrier => {
                let wrote = if self.listener {
                    let outcome = Outcome::Result(ListenerResult::Idle);
                    Wrote::Listener(FromListener::Answer(Answer { number, outcome }))
                } else {
                    let outcome = Outcome::Result(OutpostResult::Idle);
                    Wrote::Outpost(FromOutpost::Answer(Answer { number, outcome }))
                };
                self.send(wrote);
                return;
            }
        };
        if self.is(Wrong::Refuses) {
            self.answer(fixtures::ended(number, Outcome::Refused));
            return;
        }
        if self.is(Wrong::AnswersTwice) {
            // Past its own side, which knows better.
            let none = Results { steps: Vec::new() };
            let again = fixtures::ended(number, Outcome::Result(none));
            let again = self.steps_answer(again);
            self.does.push(Does::Send(again));
        }
        let steps = batch.steps().iter();
        let steps = steps.map(|step| self.did_step(step, gone)).collect();
        self.answer(fixtures::ended(number, Outcome::Result(Results { steps })));
    }

    /// Opens the follow `number`, or ends it with its object gone.
    fn watch(&mut self, number: RequestNumber, follow: &Follow, gone: bool) {
        let id = follow.node.id();
        if gone || !self.side.kept.contains_key(&id) || self.lost.contains(&id) {
            let outcome = Outcome::NotThere;
            self.send(Wrote::Outpost(FromOutpost::Answer(Answer {
                number,
                outcome,
            })));
        } else {
            self.nodes.insert(number);
        }
    }

    /// What the step `op` answers.
    fn did_step(&mut self, op: &Op, gone: bool) -> StepOutcome {
        let named = names(op);
        if named.is_some_and(|id| id.keeper() == Keeper::Elsewhere) {
            return StepOutcome::NotThere(Missing::Object);
        }
        if named.is_some_and(|id| !self.side.kept.contains_key(&id)) {
            return StepOutcome::NotThere(Missing::Id);
        }
        if named.is_some_and(|id| self.lost.contains(&id)) {
            return StepOutcome::NotThere(Missing::Object);
        }
        StepOutcome::Done(match op {
            _ if gone => return StepOutcome::NotThere(Missing::Object),
            _ if self.is(Wrong::Malformed) => Done::TakeFocus(()),
            Op::Read(read) => {
                let runtime_id = named.and_then(|id| self.elements.get(&id));
                let value = runtime_id.map(|(id, _)| PropertyValue::RuntimeId(id.clone()));
                let values = read.set.iter().map(|id| PropertyAnswer {
                    id: *id,
                    value: value.clone().filter(|_| *id == PropertyId::RuntimeId),
                });
                Done::Read(NodeRead {
                    node: self.mint(),
                    window: fixtures::window(self.window),
                    values: PropertyValues(values.collect()),
                })
            }
            _ => Done::Activate(None),
        })
    }

    /// Tells Core what happened: the listener once its filters are set, or
    /// its exit at once, and an outpost under each follow that hears of it.
    fn tell(&mut self, of: Pid, happened: Happened) {
        let listens = self.listener && self.filtered;
        match happened {
            Happened::Exited(pid) => {
                if self.listener {
                    let run = crate::jobs::run(pid);
                    self.send(Wrote::Listener(FromListener::ProcessExited(run)));
                }
                for follow in std::mem::take(&mut self.nodes) {
                    let ended = Outcome::Ended;
                    self.send(Wrote::Outpost(FromOutpost::Answer(Answer {
                        number: follow,
                        outcome: ended,
                    })));
                }
            }
            Happened::Focus => {
                if listens {
                    // A UI Automation focus is Core's own job, whose reads
                    // this fake does not answer; a selection stands for an
                    // element's event the listener tells, which the probe
                    // takes in order.
                    self.event(of, fixtures::tell(EventKind::Selection, 0), None);
                }
            }
            Happened::Foreground => {
                if listens {
                    self.event(of, fixtures::foreground(self.window), None);
                }
            }
            Happened::Changed => {
                self.nodes.retain(|follow| self.side.open.contains(follow));
                for follow in self.nodes.clone() {
                    let tell = fixtures::tell(EventKind::NameChange, 0);
                    self.event(of, tell, Some(follow));
                }
            }
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "a run mints far fewer ids than a runtime id's part holds, and an id that \
                  saturated or wrapped would stand for another element"
    )]
    fn event(&mut self, process: Pid, tell: Tell, follow: Option<RequestNumber>) {
        let token = self.mint();
        let parts = [self.run, self.minted];
        let parts = parts.map(|part| i32::try_from(part).expect("a run is short"));
        let runtime_id = RuntimeId(parts.to_vec());
        let whose = (runtime_id.clone(), process);
        self.elements.insert(token.id(), whose);
        let object = Told::Element { token, runtime_id };
        let tell = Box::new(Tell {
            process: ProcessKey::Run(crate::jobs::run(process)),
            object,
            ..tell
        });
        self.send(match follow {
            Some(follow) => Wrote::Outpost(FromOutpost::Event { follow, tell }),
            None => Wrote::Listener(FromListener::Event(tell)),
        });
    }
}
