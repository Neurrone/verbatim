//! The fake peers. Each keeps the protocol and gives its work to workers,
//! which do one job at a time in the order given
//! (`docs/design/rewrite/design.md`, "The outpost"). The simulator says when
//! a worker's job is done.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU64;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Batch, BatchStep, Done, Followed, Missing, NodeRead, Op, Results, StepOutcome, Subject, Vitals,
};
use verbatim_model::peer::fixtures::{self, Side};
use verbatim_model::peer::{
    AbortedBy, Answer, Asked, CancelReason, EndReason, Id, IdRef, Item, Keeper, Node, Outcome,
    Part, PeerGeneration, Position, ProcessKey, RequestNumber, Role, Tell, Time, ToPeer, Told,
};
use verbatim_model::property::{
    PropertyAnswer, PropertyId, PropertyValue, PropertyValues, RuntimeId,
};
use verbatim_model::{KeySeq, Pid, UtteranceId};

use crate::Process;
use crate::check::{Broken, Rule, Wrong};

/// A worker's job.
#[derive(Debug)]
enum Job {
    /// Run a batch.
    Batch(RequestNumber, Batch),
    /// Start a process.
    Start(RequestNumber, Role),
    /// Make it ready.
    Ready(RequestNumber, Role),
    /// Speak an utterance of this fence.
    Speak(UtteranceId, KeySeq),
}

/// What a job waits for, by which the simulator times it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The application's answer.
    Application(RequestNumber),
    /// This program, while it starts its reader.
    Program(Pid),
    /// Windows.
    Windows,
    /// The voice.
    Voice,
}

/// A peer's workers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// The worker in charge, which runs batches: the listener has one for
    /// each program it has heard of.
    Reading(Pid),
    /// The worker that registers follows.
    Registering,
    /// The speech process's voice.
    Speaking,
    /// The start of this process.
    Starting(RequestNumber),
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
    Message(ToPeer),
    /// An utterance to speak, of this fence.
    Say(UtteranceId, KeySeq),
    /// The newest key pressed.
    Pressed(KeySeq),
    /// The job of this call, about this window, is done; whether its object
    /// or its program was gone.
    Did(u64, u64, bool),
    /// This application did something in this window.
    Happened(Pid, u64, Happened),
    /// A process it runs ended.
    Ended(RequestNumber),
}

/// What a fake peer does.
#[derive(Debug)]
pub(crate) enum Does {
    /// Sends Core a message.
    Send(Answer),
    /// Begins the job of this call.
    Begin(u64, Takes),
    /// A process it runs takes messages.
    Ready(RequestNumber, Role),
    /// Ends a process.
    End(RequestNumber),
    /// Abandons the worker of a batch, which Core had withdrawn before or not.
    Stopped(bool),
    /// Finds a rule broken.
    Broke(Broken),
}

fn follows(batch: &Batch) -> bool {
    matches!(batch.steps(), [BatchStep { op, .. }] if matches!(op, Op::Follow(_)))
}

/// The object the step `op` names.
fn names(op: &Op) -> Option<Id> {
    match op {
        Op::Read(read) => about(&read.subject),
        Op::Activate(activate) => about(&activate.subject),
        Op::Follow(follow) => match &follow.of {
            Followed::Object { node, .. } => Some(node.id()),
            Followed::Desktop { .. } | Followed::Filters(_) => None,
        },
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
    waiting: VecDeque<Answer>,
    workers: BTreeMap<Place, Worker>,
    /// The calls of workers abandoned to them.
    abandoned: BTreeSet<u64>,
    /// How many jobs have begun.
    calls: u64,
    /// Its follow of the desktop.
    desktop: Option<RequestNumber>,
    /// Its follows of nodes.
    nodes: BTreeSet<RequestNumber>,
    /// Core's `Listen`.
    listen: Option<RequestNumber>,
    /// The processes it runs.
    runs: BTreeSet<RequestNumber>,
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
    /// The processes it runs.
    pub(crate) runs: BTreeSet<RequestNumber>,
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
            Heard::Ended(served) => {
                if self.runs.remove(&served) {
                    let exited = Outcome::Ended(EndReason::ProcessExited);
                    self.send(fixtures::ended(served, exited));
                }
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
            runs: self.runs.clone(),
            abandoned: !self.abandoned.is_empty(),
        }
    }
}

impl Fake {
    /// The process of `generation`, which reads `window`'s application.
    pub(crate) fn new(generation: PeerGeneration, window: u64, wrong: Option<Wrong>) -> Self {
        Self {
            run: generation.0.0.get(),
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
                Job::Batch(number, _) if !self.side.open.contains(number) => continue,
                Job::Batch(number, _) if matches!(place, Place::Reading(_)) => {
                    Takes::Application(*number)
                }
                Job::Start(_, Role::Outpost(run)) => Takes::Program(run.pid),
                Job::Speak(..) => Takes::Voice,
                _ => Takes::Windows,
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
            Job::Batch(number, batch) => self.ran(number, &batch, gone),
            Job::Start(number, _) if gone => {
                if self.runs.remove(&number) {
                    self.send(fixtures::ended(number, Outcome::NotThere));
                }
            }
            Job::Start(number, role) if self.runs.contains(&number) => {
                self.item(number, Item::Started { pid: Pid(1) });
                self.begin(place, Job::Ready(number, role));
            }
            Job::Ready(number, role) if self.runs.contains(&number) => {
                self.item(number, Item::Ready);
                self.does.push(Does::Ready(number, role));
            }
            Job::Start(..) | Job::Ready(..) => {}
            Job::Speak(utterance, _) => {
                if let Some(listen) = self.listen {
                    self.item(listen, Item::Mark { utterance, mark: 0 });
                }
                self.ended(utterance);
            }
        }
        self.go_on(place);
    }

    /// Core stops a request in another's way: a worker stuck in its call is
    /// abandoned to it, with the objects it has. Returns whether one was.
    fn stop(&mut self, number: RequestNumber) -> bool {
        let is = |job: &Job| matches!(job, Job::Batch(running, _) if *running == number);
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
        let Some(listen) = self.listen else { return };
        let ends = match self.wrong {
            Some(Wrong::LosesUtterances) => 0,
            Some(Wrong::EndsUtterancesTwice) => 2,
            _ => 1,
        };
        for _ in 0..ends {
            self.item(listen, Item::Ended { utterance });
        }
    }

    // Its pipe.

    /// Sends `answer` once its window has room. An event takes the place of
    /// one that still waits.
    fn send(&mut self, answer: Answer) {
        let event = |answer: &Answer| match &answer.part {
            Part::Item {
                item: Item::Event(tell),
                ..
            } => Some((answer.number, tell.kind)),
            _ => None,
        };
        let new = event(&answer);
        self.waiting
            .retain(|old| new.is_none() || event(old) != new);
        self.waiting.push_back(answer);
    }

    fn item(&mut self, of: RequestNumber, item: Item) {
        self.send(fixtures::item(of, 1, item));
    }

    /// Puts `answer` on the pipe, unless Core has ended its request.
    fn post(&mut self, mut answer: Answer) {
        if !self.side.open.contains(&answer.number) {
            return;
        }
        self.side.send(&mut answer);
        if self.is(Wrong::Miscounts) {
            self.side.counted.count();
        }
        self.does.push(Does::Send(answer));
    }

    fn read(&mut self, mut message: ToPeer) {
        let before = self.side.kept.clone();
        let open = self.side.open.clone();
        if let Err(how) = self.side.read(&mut message) {
            self.broke(Rule::Protocol, how);
        }
        match self.wrong {
            Some(Wrong::ReleasesAll) => self.side.kept.clear(),
            Some(Wrong::ReleasesNothing) => self.side.kept = before,
            Some(Wrong::KeepsCancelled) => self.side.open.extend(&open),
            _ => {}
        }
        match message {
            ToPeer::Ask(ask) => match ask.ask {
                Asked::Batch(batch) => self.ask(ask.number, batch),
                Asked::Serve(role) => {
                    self.runs.insert(ask.number);
                    let start = Job::Start(ask.number, role);
                    self.begin(Place::Starting(ask.number), start);
                }
                Asked::Listen => self.listen = Some(ask.number),
            },
            ToPeer::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    if reason == CancelReason::ForegroundStop && self.stop(number) {
                        self.does.push(Does::Stopped(!open.contains(&number)));
                    }
                    if self.runs.remove(&number) {
                        self.does.push(Does::End(number));
                    }
                }
            }
            // The simulated listener tells of no process, so Core has it watch none.
            ToPeer::Ack(_) | ToPeer::Watch(_) => {}
        }
    }

    fn ask(&mut self, number: RequestNumber, batch: Batch) {
        let pings = matches!(batch.steps(), [BatchStep { op, .. }] if matches!(op, Op::Ping(_)));
        if pings && !self.is(Wrong::PingsItsWorker) {
            self.ran(number, &batch, false);
        } else if follows(&batch) {
            self.begin(Place::Registering, Job::Batch(number, batch));
        } else {
            let mut named = batch.steps().iter().filter_map(|step| names(&step.op));
            let of = named.find_map(|id| self.elements.get(&id));
            let place = Place::Reading(of.map_or(Pid(0), |(_, pid)| *pid));
            self.begin(place, Job::Batch(number, batch));
        }
    }

    fn mint<K>(&mut self) -> IdRef<K> {
        self.minted = self.minted.saturating_add(1);
        fixtures::sent(self.minted, self.window)
    }

    /// Answers `batch`, if Core still awaits it: a worker's answer after its
    /// batch was cancelled keeps nothing and opens no follow.
    fn ran(&mut self, number: RequestNumber, batch: &Batch, gone: bool) {
        if !self.side.open.contains(&number) {
            if self.is(Wrong::KeepsUnsent) {
                let unsent = Position(NonZeroU64::MAX);
                let kept = self.mint::<Node>();
                self.side.kept.insert(kept.id(), unsent);
            }
            return;
        }
        if let Some(of) = batch.watch() {
            self.watch(number, of, gone);
            return;
        }
        if self.is(Wrong::SaysAborted) {
            let aborted = Outcome::Ended(EndReason::Aborted(AbortedBy::Command));
            self.send(fixtures::ended(number, aborted));
            return;
        }
        if self.is(Wrong::AnswersTwice) {
            // Past its own side, which knows better.
            let none = Results { steps: Vec::new() };
            let again = fixtures::ended(number, Outcome::Result(none));
            self.does.push(Does::Send(again));
        }
        let steps = batch.steps().iter();
        let steps = steps.map(|step| self.did_step(&step.op, gone)).collect();
        self.send(fixtures::ended(number, Outcome::Result(Results { steps })));
    }

    /// Opens the follow `number`, or ends it with its object gone.
    fn watch(&mut self, number: RequestNumber, of: &Followed, gone: bool) {
        if let Followed::Object { node, .. } = of {
            let id = node.id();
            if gone || !self.side.kept.contains_key(&id) || self.lost.contains(&id) {
                self.send(fixtures::ended(number, Outcome::NotThere));
            } else {
                self.nodes.insert(number);
            }
        } else {
            self.desktop = Some(number);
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
            Op::Ping(_) => Done::Ping(Vitals {
                stalled: false,
                abandoned: u32::try_from(self.abandoned.len()).unwrap_or(u32::MAX),
            }),
            Op::Follow(_) => {
                let open = self.desktop.filter(|open| self.side.open.contains(open));
                if open.is_none() {
                    return StepOutcome::NotThere(Missing::Object);
                }
                Done::Follow(())
            }
            _ if gone => return StepOutcome::NotThere(Missing::Object),
            _ if self.is(Wrong::Malformed) => Done::Follow(()),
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

    /// Tells Core what happened under each follow that hears of it.
    fn tell(&mut self, of: Pid, happened: Happened) {
        let desktop = self.desktop.into_iter();
        match happened {
            Happened::Exited(pid) => {
                for follow in desktop {
                    self.item(follow, Item::ProcessExited(crate::jobs::run(pid)));
                }
                for follow in std::mem::take(&mut self.nodes) {
                    let ended = Outcome::Ended(EndReason::FollowEnded);
                    self.send(fixtures::ended(follow, ended));
                }
            }
            Happened::Focus => {
                for follow in desktop {
                    // A UI Automation focus is Core's own job, whose reads
                    // this fake does not answer; a selection stands for an
                    // element's event of the desktop's follow, which the probe
                    // takes in order.
                    self.event(of, fixtures::tell(EventKind::Selection, 0), follow);
                }
            }
            Happened::Foreground => {
                for follow in desktop {
                    self.event(of, fixtures::foreground(self.window), follow);
                }
            }
            Happened::Changed => {
                self.nodes.retain(|follow| self.side.open.contains(follow));
                for follow in self.nodes.clone() {
                    self.event(of, fixtures::tell(EventKind::NameChange, 0), follow);
                }
            }
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "a run mints far fewer ids than a runtime id's part holds, and an id that \
                  saturated or wrapped would stand for another element"
    )]
    fn event(&mut self, process: Pid, tell: Tell, of: RequestNumber) {
        let token = self.mint();
        let parts = [self.run, self.minted];
        let parts = parts.map(|part| i32::try_from(part).expect("a run is short"));
        let runtime_id = RuntimeId(parts.to_vec());
        let whose = (runtime_id.clone(), process);
        self.elements.insert(token.id(), whose);
        let object = Told::Element { token, runtime_id };
        self.item(
            of,
            Item::Event(Box::new(Tell {
                process: ProcessKey::Run(crate::jobs::run(process)),
                object,
                ..tell
            })),
        );
    }
}
