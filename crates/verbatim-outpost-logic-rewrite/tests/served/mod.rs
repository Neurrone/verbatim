//! An outpost served to a test, which plays its Core, its workers and its
//! registration thread with no world: it feeds the outpost Core's messages,
//! and answers each job and each ask the outpost gives with the message a
//! worker or the registration thread would post. No call is made.
//!
//! A test's end fails on an effect never taken, on a job given and never
//! answered, and on an ask of the process never taken.

#![allow(dead_code, reason = "each test file uses its part")]

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use verbatim_model::WindowHandle;
use verbatim_model::batch::EffectTest;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Batch, BatchStep, CaretWait, Chunk, Chunks, Done, NodeRead, Op, Read, Results, Sealed,
    StepOutcome, Subject, Vitals, WaitForCaret, Waited,
};
use verbatim_model::peer::fixtures::{RUN, ended, outpost, program, request, tell, window};
use verbatim_model::peer::window::WindowFacts;
use verbatim_model::peer::{
    Answer, Ask, Assignment, Cancel, CancelReason, Follow, FromOutpost, Handled, HeldView, Id,
    IdRef, Keeper, Node, NonEmpty, Outcome as Ending, OutpostAsk, OutpostResult, Payload, Position,
    PropertyReads, Spent, Time, ToAssignedOutpost, ToUnassignedOutpost, Told, Worked, WorkerId,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::FollowGroup;

use verbatim_model::{Pid, TextUnit};
use verbatim_outpost_logic_rewrite::{Input, Outpost, hold_nothing};
use verbatim_reader_rules_rewrite::event::{About, Heard, Object};
use verbatim_reader_rules_rewrite::execute::Unanswered;
use verbatim_reader_rules_rewrite::platform::Call;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::rig::{
    Desk, Element, MayBlock, Taken, stepping, unopened, unstrayed,
};
pub use verbatim_reader_rules_rewrite::rig::{Did, Given};
use verbatim_reader_rules_rewrite::role::{FollowRegistered, OutpostAsks};
use verbatim_reader_rules_rewrite::run::{FollowedElement, Opened};
use verbatim_reader_rules_rewrite::worker::{Job, Look, OpenedFollow, Outcome, OutpostJob};

/// The reading worker, and the first to replace it.
pub const READING: u64 = 0;
pub const NEXT: u64 = 1;

/// The window every node a worker reads here is in.
pub const NODE_WINDOW: u64 = 31;

/// The runtime id of the element every event here names.
pub fn runtime_id() -> RuntimeId {
    RuntimeId(vec![42, 31])
}

/// Object `number` that worker `worker` read.
pub fn kept_by(worker: u64, number: u64) -> Id {
    Id::mint(Keeper::Worker(WorkerId::mint(worker)), number)
}

/// The element the root kept `number`th for an event.
pub fn kept_by_root(number: u64) -> Id {
    Id::mint(Keeper::Root, number)
}

/// A reference to `id`, as one read in the nodes' window names it.
pub fn reference<K>(id: Id) -> IdRef<K> {
    IdRef::sent(id, Some(window(NODE_WINDOW)))
}

/// Reads the focus for a reference to it alone.
pub fn focus() -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: Vec::new(),
    }))
}

/// Reads `subject` for a reference to it alone.
pub fn read(subject: impl Into<Subject>) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: subject.into(),
        set: Vec::new(),
    }))
}

/// A wait for a caret key's effect on `subject`, from the selection `from`
/// held, which compares its word when `word` is given: every 10 ms, for
/// 100 ms, brought forward by the events of its node.
pub fn wait(subject: Subject, from: Id, word: Option<&str>) -> Op {
    Op::WaitForCaret(BatchStep::boxed(wait_step(subject, from, word)))
}

/// The step of [`wait`].
pub fn wait_step(subject: Subject, from: Id, word: Option<&str>) -> WaitForCaret {
    let wait = CaretWait {
        from: reference(from),
        line: "one two\r".to_owned(),
        offset: 0,
        word: word.map(str::to_owned),
        effect: EffectTest {
            unit: word.is_some(),
            line: false,
        },
        poll_us: 10_000,
        bound_us: 100_000,
        events: true,
    };
    WaitForCaret { subject, wait }
}

/// What a worker answers for one step: its outcome, the objects it keeps
/// for it, and whether a test of it holds.
pub struct Step {
    outcome: StepOutcome,
    kept: Vec<Id>,
    holds: bool,
}

impl Step {
    /// A step done, which keeps `kept`.
    pub const fn done(done: Done, kept: Vec<Id>) -> Self {
        Self {
            outcome: StepOutcome::Done(done),
            kept,
            holds: true,
        }
    }
}

/// The read of the node `id`, in the nodes' window.
pub fn node_read(id: Id) -> NodeRead {
    NodeRead {
        node: reference(id),
        window: window(NODE_WINDOW),
        values: PropertyReads::default(),
    }
}

/// A read that found the node `id`, which it keeps.
pub fn found(id: Id) -> Step {
    Step {
        outcome: StepOutcome::Done(Done::Read(node_read(id))),
        kept: vec![id],
        holds: true,
    }
}

/// The line read from the start `start`, keeping `ends` besides, which its
/// answer does not name.
pub fn line(start: Id, ends: &[Id]) -> Step {
    let mut kept = vec![start];
    kept.extend_from_slice(ends);
    Step {
        outcome: StepOutcome::Done(Done::ReadText(chunks(start))),
        kept,
        holds: true,
    }
}

/// One line, "one two", from the start `start`.
pub fn chunks(start: Id) -> Chunks {
    let chunk = Chunk {
        unit: TextUnit::Line,
        text: "one two\r".to_owned(),
        start: reference(start),
        offset: 0,
        languages: Vec::new(),
        formats: Vec::new(),
        first: true,
        last: false,
        truncated: false,
    };
    Chunks {
        moved: 0,
        chunks: NonEmpty::one(chunk),
        padded: None,
        char_offset: None,
    }
}

/// A step whose subject is not there.
pub const fn missing(missing: verbatim_model::peer::batch::Missing) -> Step {
    Step {
        outcome: StepOutcome::NotThere(missing),
        kept: Vec::new(),
        holds: false,
    }
}

/// A step whose call failed, for `why`.
pub const fn failed(why: verbatim_model::peer::Failure) -> Step {
    Step {
        outcome: StepOutcome::Failed(why),
        kept: Vec::new(),
        holds: false,
    }
}

/// A caret wait's end.
pub fn waited(waited: Waited) -> Step {
    Step {
        holds: waited == Waited::Effect,
        outcome: StepOutcome::Done(Done::WaitForCaret(waited)),
        kept: Vec::new(),
    }
}

/// The answer to request `number`, its steps' outcomes, which a worker's
/// job gave.
pub fn answered(number: u64, steps: Vec<StepOutcome>) -> Did<FromOutpost> {
    let mut answer = ended(request(number), Ending::Result(Results { steps }));
    answer.spent = Spent::Worker(job_worked());
    Did::Sent(outpost(answer))
}

/// The ending of request `number`, other than its result, which no worker
/// job gave.
pub fn ending(number: u64, outcome: Ending<Results>) -> Did<FromOutpost> {
    Did::Sent(outpost(ended(request(number), outcome)))
}

/// The ending of request `number`, other than its result, after a worker's
/// job.
pub fn ending_worked(number: u64, outcome: Ending<Results>) -> Did<FromOutpost> {
    let mut answer = ended(request(number), outcome);
    answer.spent = Spent::Worker(job_worked());
    Did::Sent(outpost(answer))
}

/// Every worker job's figures, as the tests' workers give them.
#[must_use]
pub fn job_worked() -> Worked {
    verbatim_model::peer::fixtures::worked(1, 2, 3)
}

/// The answer to request `number`, `outcome`, which no worker job gave.
pub fn result(number: u64, outcome: OutpostResult) -> Did<FromOutpost> {
    Did::Sent(FromOutpost::Answer(Answer {
        number: request(number),
        outcome: Ending::Result(outcome),
        spent: Spent::NoWorker,
    }))
}

/// A `Ping`'s answer.
pub fn pong(number: u64, stalled: bool, abandoned: u32) -> Did<FromOutpost> {
    let vitals = Vitals { stalled, abandoned };
    result(number, OutpostResult::Pong(vitals))
}

/// A `Barrier`'s answer.
pub fn idle(number: u64) -> Did<FromOutpost> {
    result(number, OutpostResult::Idle)
}

/// A job given to worker `worker`.
pub const fn gave(worker: u64, job: Given) -> Did<FromOutpost> {
    Did::Gave(worker, job)
}

/// The event of follow `follow`, `kind`, heard at `at`, naming `object`.
pub fn told(follow: u64, kind: EventKind, at: u64, object: Told) -> Did<FromOutpost> {
    let tell = verbatim_model::peer::Tell {
        at: Time(at),
        object,
        ..tell(kind, 0)
    };
    Did::Sent(FromOutpost::Event {
        follow: request(follow),
        tell: Box::new(tell),
    })
}

/// The event's element, which the outpost keeps nothing for.
pub fn followed() -> Told {
    Told::Followed {
        runtime_id: runtime_id(),
    }
}

/// The event's element, which the root keeps as its `number`th.
pub fn element(number: u64) -> Told {
    Told::Element {
        token: reference(kept_by_root(number)),
        runtime_id: runtime_id(),
    }
}

/// The report of follow `follow` that its event's window, `facts`, is hung
/// at `at`.
pub fn hang(follow: u64, at: u64, facts: &WindowFacts) -> Did<FromOutpost> {
    let tell = verbatim_model::peer::Tell {
        at: Time(at),
        object: Told::Msaa(verbatim_model::request::MsaaIds {
            window: facts.window.handle,
            object: 0,
            child: 0,
        }),
        window: Ok(Some(Box::new(facts.clone()))),
        ..tell(EventKind::HungWindow, 0)
    };
    Did::Sent(FromOutpost::Event {
        follow: request(follow),
        tell: Box::new(tell),
    })
}

/// An outpost served to a test, which is its Core, its workers and its
/// registration thread.
pub struct Served {
    pub outpost: Outpost<Element>,
    pub desk: Desk<FromOutpost>,
    pub now: u64,
    /// What Core's next message says it holds.
    held: HeldView,
    /// The workers whose job the test took and has not answered.
    owed: Vec<WorkerId>,
    /// How many asks of the process wait to be taken.
    asks: usize,
}

impl Drop for Served {
    /// The test's end: every effect was taken, every job answered and every
    /// ask taken.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let untaken = self.desk.did();
        assert!(untaken.is_empty(), "effects never taken: {untaken:?}");
        let (waiting, owed) = (self.desk.waiting(), &self.owed);
        assert!(
            waiting == 0 && owed.is_empty(),
            "jobs never answered: {waiting} never taken, and those of {owed:?}"
        );
        assert_eq!(self.asks, 0, "asks never taken");
    }
}

impl Served {
    /// An outpost given its program at `now`, its reading worker started.
    pub fn new(now: u64) -> Self {
        let mut served = Self {
            outpost: Outpost::default(),
            desk: Desk::default(),
            now,
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            owed: Vec::new(),
            asks: 0,
        };
        served.input(Input::Due);
        assert_eq!(served.did(), [Did::Started(READING)]);
        let assign = ToUnassignedOutpost::Assign(Assignment { program: RUN });
        let effects = stepping(|| served.outpost.unassigned(&assign, Time(now), hold_nothing));
        served.take(effects.expect("it takes its program"));
        assert_eq!(served.did(), []);
        served
    }

    fn take(&mut self, effects: Vec<Effect<Element, FromOutpost>>) {
        let asks = effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Own(_)));
        self.asks += asks.count();
        self.desk.take(effects);
    }

    /// Every effect since this was last asked.
    #[must_use = "a test asserts every effect"]
    pub fn did(&mut self) -> Vec<Did<FromOutpost>> {
        self.desk.did()
    }

    /// Writes the outpost a message of Core's, which it takes.
    pub fn core(&mut self, message: ToAssignedOutpost) {
        let effects = stepping(|| self.outpost.assigned(message, Time(self.now)));
        self.take(effects.expect("an assigned outpost takes it"));
    }

    pub fn input(&mut self, input: Input<Element>) {
        let effects = stepping(|| self.outpost.step(input, Time(self.now)));
        self.take(effects);
    }

    /// Asks `ask` as request `number`, with no deadline.
    pub fn ask_for(&mut self, number: u64, ask: OutpostAsk) {
        self.core(ToAssignedOutpost::Ask(Ask {
            number: request(number),
            deadline: None,
            held: self.held.clone(),
            ask,
        }));
    }

    /// Asks for the steps `steps` as request `number`.
    pub fn send(&mut self, number: u64, steps: Vec<Op>) {
        let batch = Batch::new(steps).expect("a batch");
        self.ask_for(number, OutpostAsk::Steps(batch));
    }

    /// Asks for the follow `number` of `node`.
    pub fn follow(&mut self, number: u64, node: &IdRef<Node>) {
        let follow = Follow::of(node, FollowGroup::Base);
        self.ask_for(number, OutpostAsk::Follow(follow));
    }

    /// Core has stepped this many messages, and holds these ids.
    pub fn hold(&mut self, stepped: u64, ids: &[Id]) {
        let stepped = NonZeroU64::new(stepped).map(Position);
        self.held = HeldView {
            handled: stepped.map_or(Handled::NoneYet, Handled::Through),
            ids: ids.iter().copied().collect(),
        };
        self.core(ToAssignedOutpost::HeldView(self.held.clone()));
    }

    /// Core awaits request `number` no more, for `reason`.
    pub fn cancel(&mut self, number: u64, reason: CancelReason) {
        self.core(ToAssignedOutpost::Cancel(Cancel {
            cancelled: vec![(request(number), reason)],
            held: self.held.clone(),
        }));
    }

    /// The job given first and not yet taken, which the test answers.
    #[track_caller]
    pub fn job(&mut self) -> Taken<FromOutpost> {
        let taken = self.desk.job();
        self.owed.push(taken.worker);
        taken
    }

    /// Worker `worker` posts what its job gave.
    #[track_caller]
    pub fn complete(&mut self, worker: WorkerId, outcome: Outcome<Element, FromOutpost>) {
        let place = self.owed.iter().position(|owed| *owed == worker);
        let place = place.unwrap_or_else(|| panic!("{worker:?} has no job taken"));
        self.owed.remove(place);
        self.input(Input::Completed(worker, outcome, job_worked()));
    }

    /// Answers a taken job of request `number`'s steps as its worker: each
    /// step it runs, until the batch's end or a wait the root answers.
    #[track_caller]
    pub fn ran(&mut self, taken: Taken<FromOutpost>, number: u64, steps: Vec<Step>) {
        let Taken { worker, job, .. } = taken;
        let Job::Steps(mut run) = job else {
            panic!("not steps: {job:?}");
        };
        assert_eq!(run.number, request(number));
        for step in steps {
            run.answer_kept(step.outcome, &step.kept, step.holds);
        }
        self.complete(worker, Outcome::Ran(run));
    }

    /// Takes the next job, request `number`'s steps, and answers it.
    #[track_caller]
    pub fn steps(&mut self, number: u64, steps: Vec<Step>) {
        let taken = self.job();
        self.ran(taken, number, steps);
    }

    /// Takes the next job, a look for request `number`'s key, which must
    /// look as `look` says, and answers it: no step when the key has shown
    /// no effect, or the wait's end and the steps after it.
    #[track_caller]
    pub fn look(&mut self, number: u64, look: Look, steps: Vec<Step>) {
        let Taken { worker, job, .. } = self.job();
        let Job::Own(OutpostJob::Look(mut run, given)) = job else {
            panic!("not a look: {job:?}");
        };
        assert_eq!((run.number, given), (request(number), look));
        for step in steps {
            run.answer_kept(step.outcome, &step.kept, step.holds);
        }
        self.complete(worker, Outcome::Ran(run));
    }

    /// Takes the next job, the opening of follow `number`, and answers it:
    /// the elements it found, each by its name and nearest window, or why
    /// it found nothing.
    #[track_caller]
    pub fn open(&mut self, number: u64, opened: Result<Vec<(&'static str, u64)>, Unanswered>) {
        let Taken { worker, job, .. } = self.job();
        let outcome = Self::opened(job, number, opened);
        self.complete(worker, outcome);
    }

    /// What a worker gives for the opening `job` of follow `number`.
    #[track_caller]
    pub fn opened(
        job: Job<Element, FromOutpost>,
        number: u64,
        opened: Result<Vec<(&'static str, u64)>, Unanswered>,
    ) -> Outcome<Element, FromOutpost> {
        let Job::Own(OutpostJob::Open(opening)) = job else {
            panic!("not an opening: {job:?}");
        };
        assert_eq!(opening.number, request(number));
        let opened = opened.map(|elements| {
            let elements = elements.into_iter().map(|(name, window)| FollowedElement {
                element: unopened(name),
                window: WindowHandle(window),
            });
            Opened {
                elements: elements.collect(),
                group: opening.follow.group,
            }
        });
        Outcome::Own(OpenedFollow {
            number: request(number),
            opened,
        })
    }

    /// Takes the next job, a release, and runs it as its worker: the ids it
    /// releases, and the names of the elements.
    #[track_caller]
    pub fn release(&mut self) -> (Vec<Id>, Vec<&'static str>) {
        let Taken { worker, job, .. } = self.job();
        let Job::Release(ids, elements) = job else {
            panic!("not a release: {job:?}");
        };
        let names = unstrayed(|| {
            let opened = elements.into_iter().map(|element| element.open(&MayBlock));
            opened.map(|element| element.name).collect()
        });
        self.complete(worker, Outcome::Done);
        (ids, names)
    }

    /// Takes the registration of follow `number` the outpost asked for: each
    /// element, by its name, with its nearest window and group.
    #[track_caller]
    pub fn registration(&mut self, number: u64) -> Vec<(&'static str, WindowHandle, FollowGroup)> {
        self.asks -= 1;
        let asked = self.desk.asked();
        let OutpostAsks::Register(following) = asked else {
            panic!("not a registration: {asked:?}");
        };
        assert_eq!(following.number, request(number));
        let group = following.group;
        unstrayed(|| {
            let elements = following.elements.into_iter();
            let opened =
                elements.map(|followed| (followed.element.open(&MayBlock), followed.window));
            opened
                .map(|(element, window)| (element.name, window, group))
                .collect()
        })
    }

    /// The registration thread answers the registration of follow `number`.
    pub fn registered(&mut self, number: u64, made: Call<()>) {
        let number = request(number);
        self.input(Input::Registered(FollowRegistered { number, made }));
    }

    /// Takes the registration of follow `number`, and makes it.
    #[track_caller]
    pub fn register(&mut self, number: u64) {
        let _ = self.registration(number);
        self.registered(number, Ok(()));
    }

    /// Takes the removal of follow `number`'s registration the outpost
    /// asked for, which has no answer.
    #[track_caller]
    pub fn unregistered(&mut self, number: u64) {
        self.asks -= 1;
        let asked = self.desk.asked();
        let OutpostAsks::Unregister(of) = asked else {
            panic!("not a removal: {asked:?}");
        };
        assert_eq!(of, request(number));
    }

    /// An event of follow `follow` on its element, now.
    pub fn heard(&mut self, follow: u64, kind: EventKind) {
        self.heard_of(follow, kind, None);
    }

    /// An event of follow `follow` on its element, now, whose window may
    /// be hung.
    pub fn heard_of(&mut self, follow: u64, kind: EventKind, hung: Option<Box<WindowFacts>>) {
        let about = About {
            kind,
            process: Pid(40),
            program: Some(program(RUN)),
            at: Time(self.now),
            hung,
            cached: PropertyReads::default(),
            payload: Payload::None,
        };
        let object = Object::Uia {
            element: unopened("document"),
            runtime_id: runtime_id(),
        };
        let heard = Heard { about, object };
        self.input(Input::Heard(request(follow), Ok(None), heard));
    }

    /// Reads the focus as request `number`, which the reading worker finds
    /// as its object `id`, and gives a reference to it.
    #[track_caller]
    pub fn focused(&mut self, number: u64, id: Id) -> IdRef<Node> {
        self.send(number, vec![focus()]);
        assert_eq!(self.did(), [gave(READING, Given::Steps(number))]);
        self.steps(number, vec![found(id)]);
        let read = StepOutcome::Done(Done::Read(node_read(id)));
        assert_eq!(self.did(), [answered(number, vec![read])]);
        reference(id)
    }

    /// Follows the node `node` as request `number`, through its opening on
    /// its element "document" in the nodes' window, and its registration.
    #[track_caller]
    pub fn followed(&mut self, number: u64, node: &IdRef<Node>) {
        self.follow(number, node);
        assert_eq!(self.did(), [gave(READING, Given::Open(number))]);
        self.open(number, Ok(vec![("document", NODE_WINDOW)]));
        assert_eq!(self.did(), [Did::Registers(number)]);
        self.register(number);
        assert_eq!(self.did(), []);
    }
}
