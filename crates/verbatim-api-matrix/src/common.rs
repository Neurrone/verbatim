//! What the matrix's tests share: mockapp started over the matrix's
//! fixture, a worker on a thread of its own the test hands jobs to, and a
//! product's worker on a thread of its own for a test that abandons it
//! while its call is held.

mod mock;
mod reached;
mod reader;
mod worker;

use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use verbatim_live::reader::events::{self, Hearing};
use verbatim_live::reader::platform::{Element, WinPlatform, end, worker};
use verbatim_live::reader::worker::{Done, Lease, ToWorker, spawn};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{FollowGroup, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet, TextDetails, TextUnit};
use verbatim_protocol::peer::Follow;
use verbatim_protocol::peer::batch::{
    Ancestors, Batch, Caret, ComparePoints, Done as StepDone, Op, Point, PointOf, Read, ReadSet,
    ReadText, Related, Relation, SelectionEdge, StepOutcome, StepPlace, Subject, WalkEnd,
};
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::reference::{
    Baseline, NodeRef, ReaderNodeRef, ReaderRef, TextNodeRef,
};
use verbatim_protocol::peer::{FromOutpost, PropertyRead};
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_rules_rewrite::registration::FollowHeard;
use verbatim_reader_rules_rewrite::registration::Following;
use verbatim_reader_rules_rewrite::run::{Opened, Run};
use verbatim_reader_rules_rewrite::worker::{OpenedFollow, Opening, OutpostJob};
use verbatim_win32::threads::{MayBlock, Mta};

pub use mock::MockApp;
pub use reached::{Child, Reached};
pub use reader::{Api, Reader};
pub use worker::{Driver, OnWorker};

/// A job of an outpost's worker, the only reader the matrix runs.
pub type Job = verbatim_reader_rules_rewrite::worker::Job<Element, FromOutpost>;

/// What an outpost's worker's job gave.
pub type Outcome = verbatim_reader_rules_rewrite::worker::Outcome<Element, FromOutpost>;

/// Where an outpost's callbacks hand what they heard.
pub type Deliver = events::Deliver<FollowHeard<Element>>;

/// The longest a test waits for mockapp to answer.
pub const WAIT: Duration = Duration::from_secs(10);

/// The class of mockapp's host window.
const HOST_CLASS: &str = "VerbatimMockAppWindow";

/// The client area's object id, `OBJID_CLIENT`.
pub const CLIENT: i32 = -4;

/// Held by each test for its whole run, so that the tests run one at a
/// time: a process whose threads connect to UI Automation providers at
/// once can hang or crash as it exits (`books/dev/src/reference/uia-bugs.md`,
/// "A process that used UIA can hang or crash as it exits"), and mockapp's
/// `hold` holds the next call of any client, which another test's would be.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The matrix's turn, for the length of one test.
fn turn() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Callbacks that hand their events to no one, for a worker that registers
/// nothing.
fn quiet() -> Hearing<FollowHeard<Element>> {
    Hearing::new(
        std::sync::Arc::new(|_| {}),
        verbatim_recording::recorder::unrecorded(),
    )
}

/// `steps` as a batch, each run when the ones it names are done.
pub fn batch(steps: Vec<Op>) -> Batch {
    Batch::new(steps).expect("a batch the model accepts")
}

/// The steps that reach `child`, and how a step names it after them:
/// under UI Automation the window's first child, then its next siblings;
/// under MSAA the client area's child id, with no step.
pub fn reach(app: &MockApp, child: Child) -> (Vec<Op>, Reached) {
    let (child_id, siblings) = child.place();
    match app.api {
        Api::Msaa => (
            Vec::new(),
            Reached::Object(MsaaIds {
                window: app.window(),
                object: CLIENT,
                child: child_id,
            }),
        ),
        Api::Uia => {
            let first = Op::from(Related {
                subject: window(app),
                relation: Relation::FirstChild,
                set: ReadSet::new(),
            });
            let mut steps = vec![first];
            for of in 0..siblings {
                steps.push(Op::from(Related {
                    subject: Reached::Item(StepPlace(of)).into(),
                    relation: Relation::NextSibling,
                    set: ReadSet::new(),
                }));
            }
            (steps, Reached::Item(StepPlace(siblings)))
        }
    }
}

/// The window's own object, through its API.
pub fn window(app: &MockApp) -> Subject<NodeRef> {
    app.api.window(app.window())
}

/// A read of `subject`'s `set`.
pub fn read(subject: impl Into<Subject<NodeRef>>, set: &[PropertyId]) -> Op {
    Op::from(Read {
        subject: subject.into(),
        set: ReadSet::of(set),
    })
}

/// The step to `subject`'s `relation`, reading each node's name.
pub fn related(subject: impl Into<Subject<NodeRef>>, relation: Relation) -> Op {
    Op::from(Related {
        subject: subject.into(),
        relation,
        set: ReadSet::of(&[PropertyId::Name]),
    })
}

/// The names of the nodes a relation's step answered.
///
/// # Panics
///
/// When the step did not answer a relation, or a name's read failed.
pub fn related_names(outcome: &StepOutcome) -> Vec<Option<PropertyValue>> {
    match outcome {
        StepOutcome::Done(StepDone::Related(nodes)) => nodes
            .iter()
            .flat_map(|node| node.values.0.iter().map(read_value))
            .collect(),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a relation's answer: {other:?}"),
    }
}

/// What `op` answers on its own, the worker's arena empty after.
pub fn answer_alone(op: Op) -> StepOutcome {
    let mut reader = Reader::new();
    let mut outcomes = reader.keep(vec![op]);
    reader.release(&mut outcomes);
    outcomes.pop().expect("the step's outcome")
}

/// A walk up from `subject` to the top, reading each ancestor's name and
/// role.
pub fn ancestors(subject: impl Into<Subject<NodeRef>>) -> Op {
    Op::from(Ancestors {
        subject: subject.into(),
        until: Vec::new(),
        depth: 4,
        include_subject: false,
        verdicts: Vec::new(),
        set: ReadSet::of(&[PropertyId::Name, PropertyId::Role]),
    })
}

/// What `calls` answers on a platform of its own, made on a thread of its
/// own in the apartment where blocking is allowed, as a worker's is: the
/// cells that check how one call's error is decoded make the call
/// directly, with no step between it and the test. Every object `calls`
/// makes is released on that thread before it ends.
///
/// # Panics
///
/// When the thread cannot start, join the apartment or make a client, or
/// `calls` panics.
pub fn on_platform<T: Send + 'static>(
    calls: impl FnOnce(&mut WinPlatform) -> T + Send + 'static,
) -> T {
    let thread = MayBlock::spawn("verbatim-matrix-platform", move |_| {
        let mta = Mta::join().expect("the thread joins the apartment");
        let (lease, leased) = Lease::new();
        let mut platform = worker(
            mta,
            Runs::Outpost(ReadsBy::Calls),
            leased,
            verbatim_recording::recorder::unrecorded(),
        )
        .expect("a platform");
        let answer = calls(&mut platform);
        end(platform).leave();
        drop(lease);
        answer
    })
    .expect("the platform's thread");
    thread.join().expect("the platform's thread ends")
}

/// What `op` answers for `child`, reached by [`reach`], the worker's
/// arena empty after.
pub fn answer(app: &MockApp, child: Child, op: impl FnOnce(Reached) -> Op) -> StepOutcome {
    let mut reader = Reader::new();
    let (mut steps, subject) = reach(app, child);
    steps.push(op(subject));
    let mut outcomes = reader.keep(steps);
    reader.release(&mut outcomes);
    outcomes.pop().expect("the step's outcome")
}

/// The value `child`'s read of `id` gives; a failed read is no value
/// the matrix expects, so it panics.
pub fn property(app: &MockApp, child: Child, id: PropertyId) -> Option<PropertyValue> {
    let (steps, subject) = reach(app, child);
    property_after(steps, subject, id)
}

/// The MSAA object of child id `child` of `window`'s client area.
pub const fn msaa_child(window: WindowHandle, child: i32) -> Reached {
    Reached::Object(MsaaIds {
        window,
        object: CLIENT,
        child,
    })
}

/// The value the read of `id` of `subject` gives, after `steps`.
pub fn property_after(
    mut steps: Vec<Op>,
    subject: impl Into<Subject<NodeRef>>,
    id: PropertyId,
) -> Option<PropertyValue> {
    let mut reader = Reader::new();
    steps.push(read(subject, &[id]));
    let mut outcomes = reader.keep(steps);
    let node = match outcomes.last() {
        Some(StepOutcome::Done(StepDone::Read(node))) => node,
        other => panic!("not a read's answer: {other:?}"),
    };
    let answer = node.values.answer(id);
    let value = answer
        .unwrap_or_else(|| panic!("the read named no {id:?}: {node:?}"))
        .value
        .clone();
    reader.release(&mut outcomes);
    value.unwrap_or_else(|why| panic!("the read of {id:?} failed: {why:?}"))
}

/// The node `child` is, reached by [`reach`] in a job before, under UI
/// Automation; its MSAA ids under MSAA, which name it with no job.
/// Gives the job's outcomes too, which name what the worker keeps.
pub fn reached(
    app: &MockApp,
    child: Child,
    run: impl FnOnce(Vec<Op>) -> Vec<StepOutcome>,
) -> (Reached, Vec<StepOutcome>) {
    let (steps, subject) = reach(app, child);
    if steps.is_empty() {
        return (subject, Vec::new());
    }
    let outcomes = run(steps);
    let subject = match outcomes.last() {
        Some(StepOutcome::Done(StepDone::Related(nodes))) => match nodes.as_slice() {
            [node] => match &node.node {
                ReaderNodeRef::Uia(element) => Reached::Element(element.clone()),
                other @ (ReaderNodeRef::Msaa(_) | ReaderNodeRef::Window(_)) => {
                    panic!("{child:?} was reached as {other:?}, not an element")
                }
            },
            nodes => panic!("{child:?} was reached as {nodes:?}"),
        },
        other => panic!("{child:?} was not reached: {other:?}"),
    };
    (subject, outcomes)
}

/// What `op` answers for `child` once it has gone where it stands: its
/// parent still lists it, and every call on it fails as on an object
/// that is gone. The worker's arena is empty after.
pub fn after_gone(app: &mut MockApp, child: Child, op: impl FnOnce(Reached) -> Op) -> StepOutcome {
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(app, child, |steps| reader.keep(steps));
    app.apply(&format!("disconnect {}", child.id()));
    let mut outcomes = reader.keep(vec![op(subject)]);
    reader.release_all(&mut [&mut kept, &mut outcomes]);
    outcomes.pop().expect("the step's outcome")
}

/// What a job of ten steps answers on a worker on a thread of its own when
/// the root lets go of its lease while mockapp holds the first provider
/// call of its second step, as a hung application holds it: the provider
/// method held, and the second step's outcome. Its first step reads the
/// desktop window's client object, which makes no call into mockapp; the
/// second is `op` on `child`, and so are the eight after it. The first call
/// after the held one is refused by the gate, which stops the run there,
/// with no answer for the refusal
/// (`books/dev/src/reference/crates/verbatim-reader-windows.md`, "Workers"):
/// the held
/// step's outcome is `None` when that call was its own, and its answer
/// when the held call was its last.
pub fn hung(
    app: &mut MockApp,
    child: Child,
    op: impl Fn(Reached) -> Op,
) -> (String, Option<StepOutcome>) {
    let (held, outcome) = abandoned(app, child, |_, subject| {
        let mut steps = vec![read(desktop_client(), &[PropertyId::Name])];
        steps.extend((0..9).map(|_| op(subject.clone())));
        Job::Steps(Run::new(request(2), None, batch(steps)))
    });
    let Outcome::Abandoned(run) = outcome else {
        panic!("a batch's job gave {outcome:?}, not a stop at a refused call");
    };
    let mut outcomes = run.finish().into_iter();
    let first = outcomes.next().expect("the first step's outcome");
    assert!(
        matches!(first, StepOutcome::Done(StepDone::Read(_))),
        "the first step, before the hold: {first:?}"
    );
    let second = outcomes.next();
    let after: Vec<StepOutcome> = outcomes.collect();
    assert!(
        after.is_empty(),
        "no step after the held one is answered: {after:?}"
    );
    (held, second)
}

/// What `job` gives on a worker on a thread of its own when the root lets
/// go of its lease while mockapp holds the job's first provider call: the
/// provider method held, and the job's outcome. `job` is made once
/// `child` is reached, given a way to run jobs before it on the worker.
pub fn abandoned(
    app: &mut MockApp,
    child: Child,
    job: impl FnOnce(&dyn Fn(Job) -> Outcome, Reached) -> Job,
) -> (String, Outcome) {
    let (lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let send = move |_: WorkerId, done: Done<FromOutpost>| match done {
        Done::Ran(outcome, _) => answers.send(outcome).expect("the test waits"),
        Done::Unstarted(error) => panic!("the worker did not start: {error}"),
    };
    let thread = spawn(
        WorkerId::mint(2),
        Runs::Outpost(ReadsBy::Calls),
        leased,
        jobs,
        send,
        verbatim_recording::recorder::unrecorded(),
    )
    .expect("a worker thread");
    let run = |job: Job| {
        to.send(verbatim_recording::recorder::unrecorded().send(ToWorker::Job(job, Names::new())))
            .expect("the worker waits");
        answered.recv_timeout(WAIT).expect("the worker answers")
    };
    let steps = |steps: Vec<Op>| match run(Job::Steps(Run::new(request(1), None, batch(steps)))) {
        Outcome::Ran(run) => run.finish(),
        other @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
            panic!("a batch's job gave {other:?}")
        }
    };
    let (subject, _reached) = reached(app, child, steps);
    let job = job(&run, subject);
    app.hold();
    to.send(verbatim_recording::recorder::unrecorded().send(ToWorker::Job(job, Names::new())))
        .expect("the worker waits");
    let held = app.held();
    drop(lease);
    app.release();
    let outcome = answered.recv_timeout(WAIT).expect("the worker answers");
    to.send(verbatim_recording::recorder::unrecorded().send(ToWorker::End(Outcome::Done)))
        .expect("the worker waits");
    thread.join().expect("the worker ends");
    (held, outcome)
}

/// The desktop window's client object, which a read makes no call into
/// mockapp for.
fn desktop_client() -> Reached {
    Reached::Object(MsaaIds {
        window: verbatim_win32::window::desktop_window()
            .and_then(WindowHandle::new)
            .expect("the desktop"),
        object: CLIENT,
        child: 0,
    })
}

/// One pass of a caret key's wait on `subject`'s text, as Core's caret job
/// asks it: the caret, then where the selection's start and end lie against
/// the selection `from` held before the key, then the caret's line.
pub fn caret_pass(
    subject: &dyn Fn() -> Subject<TextNodeRef>,
    from: &ReaderRef<Baseline>,
) -> Vec<Op> {
    let caret_at = |of| Point::Of(StepPlace(0), of);
    let compared = |of, end| {
        Op::from(ComparePoints {
            subject: subject(),
            point: caret_at(of),
            than: Point::Baseline {
                baseline: from.clone(),
                end,
            },
        })
    };
    vec![
        caret(subject()),
        compared(PointOf::SelectionStart, SelectionEdge::Start),
        compared(PointOf::SelectionEnd, SelectionEdge::End),
        Op::from(ReadText {
            subject: subject(),
            at: caret_at(PointOf::Caret),
            movement: None,
            unit: TextUnit::Line,
            count: 1,
            details: TextDetails::NONE,
            whole: false,
            trim: false,
            char_offset: false,
        }),
    ]
}

/// The baseline a caret step's answer holds.
pub fn baseline(outcome: &StepOutcome) -> ReaderRef<Baseline> {
    let StepOutcome::Done(StepDone::Caret(at)) = outcome else {
        panic!("not a caret's answer: {outcome:?}");
    };
    at.held.clone()
}

/// The shell's taskbar (`Shell_TrayWnd`), a real application's window:
/// it holds the matrix's turn while kept.
pub struct Taskbar {
    window: WindowHandle,
    _turn: MutexGuard<'static, ()>,
}

impl Taskbar {
    /// The taskbar of this desktop.
    ///
    /// # Panics
    ///
    /// When the desktop has none.
    #[expect(unsafe_code, reason = "FindWindowW takes a raw class name")]
    pub fn find() -> Self {
        let turn = turn();
        let class: Vec<u16> = "Shell_TrayWnd".encode_utf16().chain([0]).collect();
        // SAFETY: a null-terminated class name, which outlives the call,
        // and no title.
        let found = unsafe {
            windows::Win32::UI::WindowsAndMessaging::FindWindowW(
                windows::core::PCWSTR(class.as_ptr()),
                windows::core::PCWSTR::null(),
            )
        };
        let window = found.expect("the desktop has a taskbar");
        Self {
            window: WindowHandle::new(window.0 as isize).expect("a window"),
            _turn: turn,
        }
    }

    /// Its window's own object through `api`.
    pub fn subject(&self, api: Api) -> Subject<NodeRef> {
        api.window(self.window)
    }
}

/// The caret of `subject`'s text, with its character offset.
pub fn caret(subject: impl Into<Subject<TextNodeRef>>) -> Op {
    Op::from(Caret {
        subject: subject.into(),
        char_offset: true,
    })
}

/// The first two lines of `subject`'s text.
pub fn lines(subject: impl Into<Subject<TextNodeRef>>) -> Op {
    Op::from(ReadText {
        subject: subject.into(),
        at: Point::Start,
        movement: None,
        unit: TextUnit::Line,
        count: 2,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    })
}

/// A property's value as read, failing the test for a read that failed in
/// the application, which no matrix case expects.
fn read_value(read: &PropertyRead) -> Option<PropertyValue> {
    match &read.value {
        Ok(value) => value.clone(),
        Err(why) => panic!("{:?}'s read failed: {why:?}", read.id),
    }
}

/// The values a read answered, in its set's order.
///
/// # Panics
///
/// When the step did not answer a read, or a property's read failed.
pub fn values(outcome: &StepOutcome) -> Vec<Option<PropertyValue>> {
    match outcome {
        StepOutcome::Done(StepDone::Read(node)) => node.values.0.iter().map(read_value).collect(),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a read's answer: {other:?}"),
    }
}

/// The values of each ancestor a walk answered, nearest first, and where
/// it ended.
///
/// # Panics
///
/// When the step did not answer a walk.
pub fn ancestry(outcome: &StepOutcome) -> (Vec<Vec<Option<PropertyValue>>>, WalkEnd) {
    match outcome {
        StepOutcome::Done(StepDone::Ancestors(ancestry)) => (
            ancestry
                .ancestors
                .iter()
                .map(|node| node.values.0.iter().map(read_value).collect())
                .collect(),
            ancestry.end,
        ),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a walk's answer: {other:?}"),
    }
}

/// A count's value.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub const fn count(count: u32) -> Option<PropertyValue> {
    Some(PropertyValue::Count(count))
}

/// A string's value.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub fn text(text: &str) -> Option<PropertyValue> {
    Some(PropertyValue::Text(text.to_owned()))
}

/// A role's value.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub const fn role(role: Role) -> Option<PropertyValue> {
    Some(PropertyValue::Role(role))
}

/// The value of a set of `states`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
pub fn states(states: &[State]) -> Option<PropertyValue> {
    let set = states
        .iter()
        .fold(StateSet::new(), |set, state| set.with(*state));
    Some(PropertyValue::States(set))
}

/// The request number of a follow's job and its registration.
pub const FOLLOW: u64 = 5;

/// The node `subject` names, as a job run by `run` reads it under MSAA,
/// with the job's outcomes, which name what the worker keeps; under UI
/// Automation [`reached`] names a node already.
pub fn node_of(
    run: &mut dyn FnMut(Vec<Op>) -> Vec<StepOutcome>,
    subject: &Reached,
) -> (ReaderNodeRef, Vec<StepOutcome>) {
    if let Reached::Element(node) = subject {
        return (node.clone().into(), Vec::new());
    }
    let outcomes = run(vec![read(subject.clone(), &[PropertyId::Name])]);
    let node = match outcomes.last() {
        Some(StepOutcome::Done(StepDone::Read(read))) => read.node.clone(),
        other => panic!("{subject:?} was not read: {other:?}"),
    };
    (node, outcomes)
}

/// The job that finds what a follow of `node`, an element, for the base
/// group's events registers on.
pub fn follow(node: &ReaderNodeRef) -> Job {
    let ReaderNodeRef::Uia(element) = node else {
        panic!("a follow names an element, not {node:?}");
    };
    let follow = Follow::fixture(element, FollowGroup::Base);
    Job::Own(OutpostJob::Open(Opening::new(request(FOLLOW), follow)))
}

/// The registration of what a follow's job found.
pub fn registering(outcome: Outcome) -> Following<Element> {
    let Outcome::Own(OpenedFollow {
        number,
        opened: Ok(Opened { elements, group }),
    }) = outcome
    else {
        panic!("the follow's job gave {outcome:?}");
    };
    Following {
        number,
        elements,
        group,
    }
}
