//! An outpost served to a test, which plays its Core, its workers and its
//! registration thread with no world: it feeds the outpost Core's messages,
//! and answers each job and each ask the outpost gives with the message a
//! worker or the registration thread would post. No call is made.
//!
//! A test's end fails on an effect never taken, on a job given and never
//! answered, and on an ask of the process never taken.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use verbatim_model::WindowHandle;
use verbatim_model::objects::ElementKey;
use verbatim_model::objects::FollowGroup;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{
    Batch, BatchStep, Done, Op, Read, ReadSet, ReaderChunk, ReaderChunks, Results, StepOutcome,
    Subject, UncheckedChunk, Vitals,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::fixtures::{
    RUN, ended, followed_tell, outpost, program, request, stamp_at, window,
};
use verbatim_protocol::peer::walk_answers::ReaderNodeAnswer;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Addressed, Answer, Ask, Assignment, Cached, Cancel, CancelReason, Follow, FollowedEvent,
    FromOutpost, Handled, HeldView, HungTell, Id, Keeper, NodeRef, NonEmpty, Outcome as Ending,
    OutpostAsk, OutpostResult, Position, ProcessKey, PropertyReads, ReaderFollowedTell,
    ReaderNodeRef, ReaderOutpostTell, ReaderRef, ReaderTerminalTell, ReaderTold, Spent, Time,
    ToAssignedOutpost, ToUnassignedOutpost, UiaNode, Worked, WorkerId,
};

use verbatim_model::{Pid, TextUnit};
use verbatim_outpost_logic::{Input, Outpost, hold_nothing};
use verbatim_reader_process::job::{Job, Outcome, OutpostJob};
use verbatim_reader_process::reader::Effect;
use verbatim_reader_process::rig::{Desk, Element, MayBlock, Taken, stepping, unopened, unstrayed};
pub use verbatim_reader_process::rig::{Did, Given};
use verbatim_reader_process::role::{FollowRegistered, OutpostAsks};
use verbatim_reading::event::{About, FollowSaid, Heard, Object};
use verbatim_reading::execute::Unanswered;
use verbatim_reading::platform::Call;
use verbatim_reading::run::{Followed, FollowedElement, Opened};
use verbatim_reading::worker::OpenedFollow;

/// The reading worker, and the first to replace it.
pub const READING: u64 = 0;
pub const NEXT: u64 = 1;

/// The window every node a worker reads here is in.
pub const NODE_WINDOW: u64 = 31;

/// The runtime id of the element every event here names.
pub fn runtime_id() -> ElementKey {
    key(DOCUMENT)
}

/// The last part of the runtime id of the element every event here names.
pub const DOCUMENT: i32 = 31;

/// The key of the element whose runtime id ends in `id`.
pub fn key(id: i32) -> ElementKey {
    verbatim_protocol::peer::fixtures::element_key(&[42, id])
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
pub fn reference<T>(id: Id) -> ReaderRef<T> {
    ReaderRef::sent(id, Some(window(NODE_WINDOW)))
}

/// Reads the focus for a reference to it alone.
pub fn focus() -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: focus_subject(),
        set: ReadSet::new(),
    }))
}

/// Reads `subject` for a reference to it alone.
pub fn read(subject: impl Into<Subject<NodeRef>>) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: subject.into(),
        set: ReadSet::new(),
    }))
}

/// What a worker answers for one step: its outcome, the objects it keeps
/// for it, and whether a test of it holds.
pub struct Step {
    outcome: StepOutcome,
    kept: Vec<Id>,
    holds: bool,
}

/// The read of the node `id`, in the nodes' window.
pub fn node_read(id: Id) -> ReaderNodeAnswer<NodeRef> {
    ReaderNodeAnswer {
        node: ReaderNodeRef::Uia(reference(id)),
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
pub fn chunks(start: Id) -> ReaderChunks {
    let chunk = ReaderChunk::new(UncheckedChunk {
        unit: TextUnit::Line,
        text: "one two\r".to_owned(),
        start: reference(start),
        offset: 0,
        fields: (),
        first: true,
        last: false,
        truncated: false,
    });
    let chunk = chunk.expect("a chunk of its text");
    ReaderChunks {
        moved: 0,
        chunks: NonEmpty::one(chunk),
        padded: None,
        char_offset: None,
    }
}

/// A step whose subject is not there.
pub const fn missing(missing: verbatim_protocol::peer::batch::Missing) -> Step {
    Step {
        outcome: StepOutcome::NotThere(missing),
        kept: Vec::new(),
        holds: false,
    }
}

/// A step whose call failed, for `why`.
pub const fn failed(why: verbatim_protocol::peer::Failure) -> Step {
    Step {
        outcome: StepOutcome::Failed(why),
        kept: Vec::new(),
        holds: false,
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
    verbatim_protocol::peer::fixtures::worked(1, 2, 3)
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
pub fn pong(number: u64, abandoned: u32) -> Did<FromOutpost> {
    let vitals = Vitals { abandoned };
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

/// What an event of `kind` says, as [`FollowedEvent::example`] makes it; a terminal's
/// change.
pub fn said(kind: EventKind) -> FollowSaid {
    if kind == EventKind::TerminalChanged {
        FollowSaid::Terminal
    } else {
        FollowSaid::Uia(FollowedEvent::example(kind).expect("a follow hears it"))
    }
}

/// The event of follow `follow`, `kind`, heard at `at`, naming `element`.
pub fn told(follow: u64, kind: EventKind, at: u64, element: ReaderTold) -> Did<FromOutpost> {
    let event = FollowedEvent::example(kind).expect("a follow hears it");
    let tell = ReaderFollowedTell {
        stamp: stamp_at(Time(at)),
        element,
        // The events these tests hear carry no cached value.
        cached: Cached::default(),
        ..followed_tell(event, 0)
    };
    Did::Sent(FromOutpost::Event {
        follow: request(follow),
        tell: Box::new(ReaderOutpostTell::Uia(tell)),
    })
}

/// The change of the terminal followed as `node` by follow `follow`, heard
/// at `at`.
pub fn terminal_told(follow: u64, at: u64, node: ReaderRef<UiaNode>) -> Did<FromOutpost> {
    let tell = ReaderTerminalTell {
        node,
        cached: Cached::default(),
        window: Ok(None),
        process: ProcessKey::Run(RUN),
        stamp: stamp_at(Time(at)),
    };
    Did::Sent(FromOutpost::Event {
        follow: request(follow),
        tell: Box::new(ReaderOutpostTell::Terminal(tell)),
    })
}

/// The event's element, which the outpost keeps nothing for.
pub fn followed() -> ReaderTold {
    ReaderTold::Followed {
        runtime_id: runtime_id(),
    }
}

/// The event's element, which the root keeps as its `number`th.
pub fn element(number: u64) -> ReaderTold {
    ReaderTold::Element {
        token: reference(kept_by_root(number)),
        runtime_id: runtime_id(),
    }
}

/// The report of follow `follow` that its event's window, `facts`, is hung
/// at `at`.
pub fn hang(follow: u64, at: u64, facts: &WindowFacts) -> Did<FromOutpost> {
    let tell = HungTell {
        window: Box::new(facts.clone()),
        process: ProcessKey::Run(RUN),
        stamp: stamp_at(Time(at)),
    };
    Did::Sent(FromOutpost::Event {
        follow: request(follow),
        tell: Box::new(ReaderOutpostTell::Hung(tell)),
    })
}

/// The focus, read by request 1 as the reading worker's first object,
/// followed as request 20, and 63 events of it told, which with the read's
/// answer fill Core's window of 64 unstepped messages.
#[must_use]
pub fn filled() -> (Served, ReaderRef<UiaNode>) {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.followed(20, &node);
    let property = EventKind::UiaPropertyChanged;
    for heard in 1..64 {
        served.heard(20, property);
        let release = gave(READING, Given::Release(0, 1));
        let did = [told(20, property, 0, followed()), release];
        assert_eq!(served.did(), did, "event {heard}");
        assert_eq!(served.release(), (vec![], vec!["document"]));
    }
    (served, node)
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
        Self::with_rules(now, verbatim_protocol::peer::fixtures::window_rules())
    }

    /// The same, its program's rules `rules`.
    #[track_caller]
    pub fn with_rules(now: u64, rules: verbatim_rule_types::WindowRules) -> Self {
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
        let started = stepping(|| served.outpost.start());
        served.take(started);
        assert_eq!(served.did(), [Did::Started(READING)]);
        let assign = ToUnassignedOutpost::Assign(Assignment {
            program: RUN,
            rules,
        });
        let effects = stepping(|| served.outpost.unassigned(&assign, hold_nothing));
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
        let effects = stepping(|| self.outpost.assigned(message));
        self.take(effects.expect("an assigned outpost takes it"));
    }

    pub fn input(&mut self, input: Input<Element>) {
        let effects = stepping(|| self.outpost.step(input));
        self.take(effects);
    }

    /// Asks `ask` as request `number`, with no deadline.
    pub fn ask_for(&mut self, number: u64, ask: OutpostAsk) {
        self.core(ToAssignedOutpost::Ask(Ask::new(
            verbatim_protocol::peer::fixtures::head(number),
            self.held.clone(),
            ask,
        )));
    }

    /// Asks for the steps `steps` as request `number`.
    pub fn send(&mut self, number: u64, steps: Vec<Op>) {
        let batch = Batch::new(steps, Vec::new()).expect("a batch");
        self.ask_for(number, OutpostAsk::Steps(Addressed::fixture(batch)));
    }

    /// Asks for the follow `number` of `node`.
    pub fn follow(&mut self, number: u64, node: &ReaderRef<UiaNode>) {
        let follow = Follow::fixture(node, FollowGroup::Base);
        self.ask_for(number, OutpostAsk::Follow(Addressed::fixture(follow)));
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
        self.complete(worker, Outcome::Ran(run.returned()));
    }

    /// Takes the next job, request `number`'s steps, and answers it.
    #[track_caller]
    pub fn steps(&mut self, number: u64, steps: Vec<Step>) {
        let taken = self.job();
        self.ran(taken, number, steps);
    }

    /// Takes the next job, the opening of follow `number`, and answers it:
    /// the focus it found, by its id and nearest window, or why it found
    /// nothing.
    #[track_caller]
    pub fn open(&mut self, number: u64, opened: Result<Option<(i32, u64)>, Unanswered>) {
        let Taken { worker, job, .. } = self.job();
        let outcome = Self::opened(job, number, opened);
        self.complete(worker, outcome);
    }

    /// What a worker gives for the opening `job` of follow `number`.
    #[track_caller]
    pub fn opened(
        job: Job<Element, FromOutpost>,
        number: u64,
        opened: Result<Option<(i32, u64)>, Unanswered>,
    ) -> Outcome<Element, FromOutpost> {
        let Job::Own(OutpostJob::Open(opening)) = job else {
            panic!("not an opening: {job:?}");
        };
        assert_eq!(opening.number(), request(number));
        let opened = opened.map(|focus| Opened {
            followed: focus.map(|(id, window)| Followed {
                focus: FollowedElement {
                    key: key(id),
                    window: WindowHandle::try_from(window).expect("a window"),
                },
                parent: None,
            }),
            group: opening.follow().group,
        });
        Outcome::Own(OpenedFollow {
            trace: verbatim_protocol::peer::fixtures::TRACE,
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

    /// Takes the registration of follow `number` the outpost asked for: its
    /// focus, by its key, with its nearest window and group.
    #[track_caller]
    pub fn registration(&mut self, number: u64) -> Option<(ElementKey, WindowHandle, FollowGroup)> {
        self.asks -= 1;
        let asked = self.desk.asked();
        let OutpostAsks::Register(following) = asked else {
            panic!("not a registration: {asked:?}");
        };
        assert_eq!(following.number, request(number));
        let group = following.group;
        (following.followed).map(|Followed { focus, .. }| (focus.key, focus.window, group))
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
            hung,
            ..self.about(said(kind))
        };
        self.heard_about(follow, about);
    }

    /// What an event of the outpost's program says, `said`, heard now.
    pub fn about(&self, said: FollowSaid) -> About<FollowSaid> {
        About {
            trace: verbatim_protocol::peer::fixtures::TRACE,
            said,
            process: Pid::of::<40>(),
            program: Some(program(RUN)),
            at: Time(self.now),
            hung: None,
            cached: Cached::default(),
        }
    }

    /// The event of follow `follow` that says `about`, on its element.
    pub fn heard_about(&mut self, follow: u64, about: About<FollowSaid>) {
        let object = Object {
            element: unopened("document"),
            runtime_id: runtime_id(),
        };
        let heard = Heard { about, object };
        self.input(Input::Heard(request(follow), Ok(None), heard));
    }

    /// Reads the focus as request `number`, which the reading worker finds
    /// as its object `id`, and gives a reference to it.
    #[track_caller]
    pub fn focused(&mut self, number: u64, id: Id) -> ReaderRef<UiaNode> {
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
    pub fn followed(&mut self, number: u64, node: &ReaderRef<UiaNode>) {
        self.follow(number, node);
        assert_eq!(self.did(), [gave(READING, Given::Open(number))]);
        self.open(number, Ok(Some((DOCUMENT, NODE_WINDOW))));
        assert_eq!(self.did(), [Did::Registers(number)]);
        self.register(number);
        assert_eq!(self.did(), []);
    }
}
