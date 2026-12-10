//! The protocol's rules for the listener, as reducer tests: each test plays
//! Core, the callbacks, the registration thread and the workers, feeding the
//! listener their messages and asserting every effect whole
//! (`books/dev/src/reference/testing.md`, "Reducer tests assert every effect
//! an input produces"). No call is made and no world is read: what a worker's
//! calls find is the answer the test gives its job.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::collections::{BTreeSet, VecDeque};
use std::num::NonZeroU64;

use verbatim_listener_logic_rewrite::{FOREGROUND_HOLD_US, Input, Listener, StartFailed};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Batch, BatchStep, Done, Filters, ListenerBatch, Missing, NodeRead, Op, Read, Results, Sealed,
    StepOutcome, Subject, Vitals,
};
use verbatim_model::peer::fixtures::{self, request, text};
use verbatim_model::peer::window::{
    Active, Class, Facet, InFront, TellWindow, Topmost, WindowFacts,
};
use verbatim_model::peer::{
    Answer, AppFailure, AppName, Ask, Cancel, CancelReason, Checked, FromListener, Handled,
    HeldView, Id, IdRef, Keeper, Kept, ListenerAsk, ListenerResult, NoAnswer, NodeWindow, NonEmpty,
    Outcome, Payload, Position, ProcessKey, ProcessRun, Program, ProgramOf, PropertyReads,
    ServedBy, Spent, Tell, Time, ToListener, Token, Told, Worked, WorkerId,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{MsaaIds, Probe, ProviderAnswer};
use verbatim_model::tell::Relation;
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::event::{
    About, CheckedElement, CheckedEvent, EventCheck, Foreground, Front, Heard, Msaa, Object,
};
use verbatim_reader_rules_rewrite::platform::{Call, CallError};
use verbatim_reader_rules_rewrite::reader::Dump;
use verbatim_reader_rules_rewrite::rig::{
    Desk, Element, Given, MayBlock, Taken, stepping, unopened,
};
use verbatim_reader_rules_rewrite::role::ListenerAsks;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome as Ran};

type Did = verbatim_reader_rules_rewrite::rig::Did<FromListener>;

/// The first application's workers.
const CHECK: u64 = 0;
const READING: u64 = 1;
/// The first to replace one.
const NEXT: u64 = 2;

const NOTEPAD: WindowHandle = WindowHandle(30);
/// Notepad's document, a child of its window.
const EDIT: WindowHandle = WindowHandle(31);
const TERMINAL: WindowHandle = WindowHandle(40);
/// A child of the terminal's window.
const TERMINAL_CHILD: WindowHandle = WindowHandle(41);
const PROCESS: Pid = Pid(8120);
const RUN: ProcessRun = ProcessRun {
    pid: PROCESS,
    created: 1,
};
const KEY: ProcessKey = ProcessKey::Run(RUN);

/// A console's host, whose events name its client's windows.
const HOST: ProcessKey = ProcessKey::Run(ProcessRun {
    pid: Pid(9000),
    created: 1,
});

/// The runtime id of the elements the tests' events name, unless one says
/// otherwise.
fn runtime_id() -> RuntimeId {
    RuntimeId(vec![42, 31])
}

/// The kinds the tests send.
const KINDS: &[EventKind] = &[
    EventKind::UiaFocus,
    EventKind::MsaaFocus,
    EventKind::Foreground,
    EventKind::Alert,
    EventKind::PopupEnd,
    EventKind::Show,
    EventKind::UiaElementSelected,
    EventKind::HungWindow,
];

/// The `SetFilters` that `Listening::started` sends.
const FILTERS: u64 = 10;

/// Nothing in front, as Windows says when no window is: NVDA's 0 from
/// `getForegroundWindow` and `getAncestor` (`winUser.py` 560 to 562 and 626
/// to 628).
const NOTHING_IN_FRONT: Front = Front {
    foreground: None,
    active: None,
};

/// A top-level window in front, with no owner.
fn front_of(window: WindowHandle) -> Front {
    Front {
        foreground: Some(Foreground {
            handle: window,
            class: Class::of("Window"),
            process: Some(PROCESS),
            root_owner: Some(window),
        }),
        active: Some(window),
    }
}

/// The listener with the test's side of its process: its workers' jobs and
/// its asks of the registration thread, held for the test to answer, and its
/// effects, for the test to assert. A test's end fails on an effect never
/// taken (the rig's `Desk`), and on a job or an ask never answered: a
/// worker the test leaves in a call that never returns is taken by
/// [`Listening::hang`], which says so.
struct Listening {
    listener: Listener<Element>,
    desk: Desk<FromListener>,
    /// The asks of the registration thread not yet answered, in order.
    asks: VecDeque<ListenerAsks>,
    /// The workers whose job the test took and has not answered.
    owed: Vec<WorkerId>,
    held: HeldView,
    now: u64,
    /// The process the events come from, as the callback reads it.
    process: (Pid, Option<Program>),
}

impl Drop for Listening {
    /// The test's end: every job and every ask was answered.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let (waiting, owed) = (self.desk.waiting(), &self.owed);
        assert!(
            waiting == 0 && owed.is_empty(),
            "jobs never answered: {waiting} never taken, and those of {owed:?}"
        );
        assert!(self.asks.is_empty(), "asks never answered: {:?}", self.asks);
    }
}

/// Notepad's process, run `created`, as a callback reads it.
fn running(created: u64) -> Program {
    Program {
        key: ProcessKey::Run(ProcessRun {
            pid: PROCESS,
            created,
        }),
        name: AppName::of("notepad"),
    }
}

/// The console host's process.
fn conhost() -> (Pid, Option<Program>) {
    let program = Program {
        key: HOST,
        name: AppName::of("conhost"),
    };
    (Pid(9000), Some(program))
}

impl Listening {
    /// One just started, which ignores `ignored`: it asks for its desktop's
    /// registration first.
    fn new(ignored: &[Pid]) -> Self {
        let ignored: BTreeSet<Pid> = ignored.iter().copied().collect();
        let (listener, started) = stepping(|| Listener::new(ignored));
        let mut listening = Self {
            listener,
            desk: Desk::default(),
            asks: VecDeque::new(),
            owed: Vec::new(),
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            now: 0,
            process: (PROCESS, Some(running(1))),
        };
        listening.desk.take(started);
        assert_eq!(listening.did(), [Did::RegistersDesktop]);
        listening
    }

    /// One whose registration is made, and which tells the kinds the tests
    /// send, set by request `FILTERS`.
    fn started(ignored: &[Pid]) -> Self {
        let mut listening = Self::new(ignored);
        listening.registered(Ok(()));
        assert_eq!(listening.did(), []);
        listening.set_filters(FILTERS, KINDS);
        assert_eq!(listening.did(), [filters_set(FILTERS)]);
        listening
    }

    #[track_caller]
    fn step(&mut self, input: Input<Element>) -> Result<(), StartFailed> {
        let effects = stepping(|| self.listener.step(input, Time(self.now)))?;
        self.desk.take(effects);
        Ok(())
    }

    #[track_caller]
    fn input(&mut self, input: Input<Element>) {
        self.step(input).expect("its registration was made");
    }

    /// Every effect since this was last asked, for the test to assert. The
    /// asks of the registration thread among them wait for the test's
    /// answer.
    #[must_use = "a test asserts every effect"]
    fn did(&mut self) -> Vec<Did> {
        let did = self.desk.did();
        for effect in &did {
            match effect {
                Did::RegistersDesktop | Did::Awaits(_) => {
                    self.asks.push_back(self.desk.asked());
                }
                // An outpost's asks, which the listener never makes, are
                // effects like any other: they fail the test's assertion.
                Did::Registers(_)
                | Did::Unregisters(_)
                | Did::Sent(_)
                | Did::Started(_)
                | Did::Gave(..)
                | Did::Ended(_)
                | Did::Abandoned(_)
                | Did::ReleasesOnRegistration(_)
                | Did::Logged(_)
                | Did::Defect(_) => {}
            }
        }
        did
    }

    /// The registration thread's answer to the desktop's registration.
    #[track_caller]
    fn registered(&mut self, made: Call<()>) {
        match self.asks.pop_front() {
            Some(ListenerAsks::RegisterDesktop) => {}
            asked @ (Some(ListenerAsks::Await(_)) | None) => panic!("{asked:?}"),
        }
        self.input(Input::Registered(made));
    }

    /// The registration thread's answer to the wait for `run`.
    #[track_caller]
    fn awaited(&mut self, run: ProcessRun) -> ProcessRun {
        match self.asks.pop_front() {
            Some(ListenerAsks::Await(awaited)) if awaited == run => run,
            asked @ (Some(ListenerAsks::Await(_) | ListenerAsks::RegisterDesktop) | None) => {
                panic!("{asked:?}")
            }
        }
    }

    /// `run` exited, as its wait reports.
    #[track_caller]
    fn exited(&mut self, run: ProcessRun) {
        let run = self.awaited(run);
        self.input(Input::Exited(run));
    }

    fn ask(&mut self, number: u64, ask: ListenerAsk) {
        let ask = ToListener::Ask(Ask {
            number: request(number),
            deadline: None,
            held: self.held.clone(),
            ask,
        });
        self.input(Input::Core(ask));
    }

    fn set_filters(&mut self, number: u64, kinds: &[EventKind]) {
        let kinds = kinds.iter().copied().collect();
        self.ask(number, ListenerAsk::SetFilters(Filters { kinds }));
    }

    fn ping(&mut self, number: u64) {
        self.ask(number, ListenerAsk::Ping);
    }

    fn barrier(&mut self, number: u64) {
        self.ask(number, ListenerAsk::Barrier);
    }

    fn steps(&mut self, number: u64, steps: Vec<Op>) {
        let batch = Batch::new(steps).expect("a batch");
        let batch = ListenerBatch::try_from(batch).expect("a listener's batch");
        self.ask(number, ListenerAsk::Steps(batch));
    }

    fn cancel(&mut self, number: u64, reason: CancelReason) {
        let cancel = ToListener::Cancel(Cancel {
            cancelled: vec![(request(number), reason)],
            held: self.held.clone(),
        });
        self.input(Input::Core(cancel));
    }

    /// Core has stepped this many messages, and holds these ids.
    fn hold(&mut self, stepped: u64, ids: &[Id]) {
        let stepped = NonZeroU64::new(stepped).map(Position);
        self.held = HeldView {
            handled: stepped.map_or(Handled::NoneYet, Handled::Through),
            ids: ids.iter().copied().collect(),
        };
        self.input(Input::Core(ToListener::HeldView(self.held.clone())));
    }

    /// Core has it watch `runs`.
    fn watch(&mut self, runs: &[ProcessRun]) {
        let runs = NonEmpty::new(runs.to_vec()).expect("a run");
        self.input(Input::Core(ToListener::Watch(runs)));
    }

    /// What is due is, with `front` in front.
    fn due(&mut self, front: Front) {
        self.input(Input::Due(front));
    }

    /// What an event of `kind` says, from the test's process, heard now.
    fn about(&self, kind: EventKind) -> About {
        About {
            kind,
            process: self.process.0,
            program: self.process.1.clone(),
            at: Time(self.now),
            hung: None,
            cached: PropertyReads::default(),
            payload: Payload::None,
        }
    }

    /// A UI Automation event of `kind` on the element `element`, with the
    /// tests' runtime id; what it says is given back.
    fn uia(&mut self, kind: EventKind, element: &'static str) -> About {
        self.uia_with(self.about(kind), element, runtime_id())
    }

    /// A UI Automation event that says `about`, on `element`, whose runtime
    /// id is `runtime_id`.
    fn uia_with(&mut self, about: About, element: &'static str, runtime_id: RuntimeId) -> About {
        let heard = Heard {
            about: about.clone(),
            object: Object::Uia {
                element: unopened(element),
                runtime_id,
            },
        };
        self.input(Input::Heard(heard));
        about
    }

    /// An MSAA event of `kind` of `object` of `window`, whose facts are
    /// `facts`, with `front` in front as it arrived; what it says is given
    /// back.
    fn msaa(
        &mut self,
        kind: EventKind,
        (window, object): (WindowHandle, i32),
        facts: TellWindow,
        front: Front,
    ) -> About {
        let about = self.about(kind);
        let msaa = Msaa {
            ids: MsaaIds {
                window,
                object,
                child: 0,
            },
            window: facts,
            front,
        };
        let heard = Heard {
            about: about.clone(),
            object: Object::Msaa(Box::new(msaa)),
        };
        self.input(Input::Heard(heard));
        about
    }

    /// The job given first, taken by the test as its worker takes it.
    #[track_caller]
    fn job(&mut self) -> Taken<FromListener> {
        let taken = self.desk.job();
        self.owed.push(taken.worker);
        taken
    }

    /// Worker `worker` posts what its job gave.
    #[track_caller]
    fn complete(&mut self, worker: u64, outcome: Ran<Element, FromListener>) {
        let worker = WorkerId::mint(worker);
        let place = self.owed.iter().position(|owed| *owed == worker);
        let place = place.unwrap_or_else(|| panic!("{worker:?} has no job taken"));
        self.owed.remove(place);
        self.input(Input::Completed(worker, outcome, job_worked()));
    }

    /// Takes the job given first: the calls of the event `about` on the
    /// element `element` with the tests' runtime id, on worker `worker`,
    /// with `probes` and lent the elements `lent`. Its worker opens the
    /// element and lets it go.
    #[track_caller]
    fn check(
        &mut self,
        worker: u64,
        (about, element): (&About, &'static str),
        probes: &[Probe],
        lent: &[Id],
    ) {
        self.check_of(worker, (about, element, runtime_id()), probes, lent);
    }

    /// The same, for an element whose runtime id is `runtime_id`.
    #[track_caller]
    fn check_of(
        &mut self,
        worker: u64,
        (about, element, runtime_id): (&About, &'static str, RuntimeId),
        probes: &[Probe],
        lent: &[Id],
    ) {
        let taken = self.job();
        assert_eq!(taken.worker, WorkerId::mint(worker));
        assert_eq!(taken.lent, lent);
        let Job::Own(check) = taken.job else {
            panic!("not a check: {:?}", taken.job);
        };
        let expected = EventCheck {
            about: about.clone(),
            element: unopened(element),
            runtime_id,
            probes: probes.iter().map(|probe| (probe.window, *probe)).collect(),
        };
        assert_eq!(text(&check), text(&expected));
        drop(expected.element.open(&MayBlock));
        drop(check.element.open(&MayBlock));
    }

    /// Worker `worker`'s check found `found`.
    fn checked(&mut self, worker: u64, found: CheckedEvent<Element>) {
        self.complete(worker, Ran::Own(Box::new(found)));
    }

    /// Takes the job given first: the steps of request `number`, on worker
    /// `worker`, lent the elements `lent`; the test answers its run.
    #[track_caller]
    fn steps_job(&mut self, worker: u64, number: u64, lent: &[Id]) -> Run {
        let taken = self.job();
        assert_eq!(taken.worker, WorkerId::mint(worker));
        assert_eq!(taken.lent, lent);
        let Job::Steps(run) = taken.job else {
            panic!("not steps: {:?}", taken.job);
        };
        assert_eq!(run.number, request(number));
        run
    }

    /// Worker `worker` ran `run`'s steps.
    fn ran(&mut self, worker: u64, run: Run) {
        self.complete(worker, Ran::Ran(run));
    }

    /// Worker `worker` runs the release given first, of `ids` objects it
    /// keeps and `elements` elements, and is done.
    #[track_caller]
    fn release(&mut self, worker: u64, (ids, elements): (usize, usize)) {
        let taken = self.job();
        assert_eq!(taken.worker, WorkerId::mint(worker));
        let Job::Release(released, unkept) = taken.job else {
            panic!("not a release: {:?}", taken.job);
        };
        assert_eq!((released.len(), unkept.len()), (ids, elements));
        for element in unkept {
            drop(element.open(&MayBlock));
        }
        self.complete(worker, Ran::Done);
    }

    /// Takes the job given first, of request `number` on worker `worker`,
    /// lent the root's first element, whose call never returns: the test
    /// answers it never.
    #[track_caller]
    fn hang(&mut self, worker: u64, number: u64) {
        let run = self.steps_job(worker, number, &[root(0)]);
        drop(run);
        let worker = WorkerId::mint(worker);
        self.owed.retain(|owed| *owed != worker);
    }
}

/// The facts of `window`, whose root and root owner is `root`, served by
/// `root_process`, with `front` in front and standing to it as `stands`
/// says: the window to the foreground, the root owner to it, and the window
/// to the active window; `owner_is_fronts` whether the root owner is the
/// foreground's.
fn facts(
    (window, root): (WindowHandle, WindowHandle),
    root_process: Pid,
    front: Front,
    stands: [Relation; 3],
    owner_is_fronts: bool,
) -> Box<WindowFacts> {
    let facet = |handle: WindowHandle, process| Facet {
        handle,
        class: Class::of("Window"),
        process: Some(process),
        thread: 8124,
    };
    let [to_front, owner_to_front, to_active] = stands;
    Box::new(WindowFacts {
        window: facet(window, PROCESS),
        parent_class: None,
        root: facet(root, root_process),
        root_owner: facet(root, root_process),
        topmost: Topmost::Neither,
        foreground: front.foreground.map(|front| InFront {
            window: front.handle,
            class: front.class,
            process: front.process,
            window_is: to_front,
            root_owner_is: owner_to_front,
            same_root_owner: owner_is_fronts,
        }),
        active: front.active.map(|active| Active {
            window: active,
            window_is: to_active,
        }),
        desktop: false,
    })
}

/// Top-level window `window` of the test's process, in front.
fn in_front(window: WindowHandle) -> Box<WindowFacts> {
    let equal = [Relation::Equal; 3];
    facts((window, window), PROCESS, front_of(window), equal, true)
}

/// Top-level window `window` of the test's process, with `front` in front,
/// which is another.
fn behind(window: WindowHandle, front: Front) -> Box<WindowFacts> {
    let outside = [Relation::Outside; 3];
    facts((window, window), PROCESS, front, outside, false)
}

/// The facts of Notepad's document, with Notepad in front, as a check finds
/// them.
fn edit_facts() -> Box<WindowFacts> {
    let stands = [Relation::Under, Relation::Equal, Relation::Under];
    facts((EDIT, NOTEPAD), PROCESS, front_of(NOTEPAD), stands, true)
}

/// Window `handle`, a child of Notepad's, as a check places an element in
/// it.
fn node_window(handle: WindowHandle) -> NodeWindow {
    NodeWindow {
        handle,
        top_level: NOTEPAD,
        root_owner: NOTEPAD,
        process: ServedBy::Process(KEY),
        program: ProgramOf::Owner(running(1)),
        thread: fixtures::thread(8124),
        desktop: false,
    }
}

/// The probe of `window` begun at `began_us`.
const fn probe(window: WindowHandle, began_us: u64) -> Probe {
    Probe {
        window,
        thread: 8124,
        answer: ProviderAnswer::Provider,
        began_us,
    }
}

/// The element the root keeps `n`th.
fn root(n: u64) -> Id {
    Id::mint(Keeper::Root, n)
}

/// The object `n` that worker `worker` keeps.
fn kept_by(worker: u64, n: u64) -> Id {
    Id::mint(Keeper::Worker(WorkerId::mint(worker)), n)
}

/// The element the root keeps `n`th, in `window`, as a message names it.
fn token_in(n: u64, window: WindowHandle) -> IdRef<Token> {
    IdRef::sent(root(n), Some(node_window(window)))
}

/// The same in Notepad's document.
fn token(n: u64) -> IdRef<Token> {
    token_in(n, EDIT)
}

/// What a focus's check finds of the element `element` in Notepad's
/// document: its window and owner, the probe of its window begun at 0, that
/// it has the keyboard focus, and no element kept with its runtime id.
fn focus_found(about: &About, element: &'static str) -> CheckedEvent<Element> {
    CheckedEvent {
        about: about.clone(),
        runtime_id: runtime_id(),
        element: CheckedElement::Placed(Lent::placed(unopened(element), node_window(EDIT))),
        programs: BTreeSet::from([KEY]),
        window: Ok(Some(edit_facts())),
        probe: Some(probe(EDIT, 0)),
        keyboard_focus: Some(Ok(true)),
        kept: Vec::new(),
    }
}

/// The event `about` told of the program `process`, on the element kept
/// `n`th, as [`focus_found`] found it, with `kept`.
fn focus_told(about: &About, process: ProcessKey, n: u64, kept: Kept) -> Tell {
    Tell {
        kind: about.kind,
        process,
        at: about.at,
        object: Told::Element {
            token: token(n),
            runtime_id: runtime_id(),
        },
        cached: PropertyReads::default(),
        payload: Payload::None,
        window: Ok(Some(edit_facts())),
        checked: Some(Checked {
            probe: Some(probe(EDIT, 0)),
            keyboard_focus: Some(Ok(true)),
            kept,
            worked: job_worked(),
        }),
    }
}

/// No element kept with an event's runtime id.
fn none_kept() -> Kept {
    Kept::from_iter([])
}

/// The MSAA event `about` of `ids` told of the program `process`, judged as
/// `window`.
fn msaa_told(
    about: &About,
    process: ProcessKey,
    (window, object): (WindowHandle, i32),
    facts: TellWindow,
) -> Tell {
    Tell {
        kind: about.kind,
        process,
        at: about.at,
        object: Told::Msaa(MsaaIds {
            window,
            object,
            child: 0,
        }),
        cached: PropertyReads::default(),
        payload: Payload::None,
        window: facts,
        checked: None,
    }
}

fn event(tell: Tell) -> Did {
    Did::Sent(FromListener::Event(Box::new(tell)))
}

fn process(key: ProcessKey) -> Did {
    Did::Sent(FromListener::Process(key))
}

fn exit(run: ProcessRun) -> Did {
    Did::Sent(FromListener::ProcessExited(run))
}

/// Every worker job's figures, as the tests' workers give them.
fn job_worked() -> Worked {
    fixtures::worked(1, 2, 3)
}

/// An answer no worker job gave.
fn answer(number: u64, result: ListenerResult) -> Did {
    answer_spent(number, result, Spent::NoWorker)
}

fn answer_spent(number: u64, result: ListenerResult, spent: Spent) -> Did {
    let outcome = Outcome::Result(result);
    let number = request(number);
    Did::Sent(FromListener::Answer(Answer {
        number,
        outcome,
        spent,
    }))
}

/// A request of steps ended as `outcome`.
fn ended(number: u64, outcome: Outcome<Results>) -> Did {
    Did::Sent(fixtures::listener(fixtures::ended(
        request(number),
        outcome,
    )))
}

/// A request of steps answered with `steps`, by a worker's job.
fn results(number: u64, steps: Vec<StepOutcome>) -> Did {
    let steps = ListenerResult::Steps(Results { steps });
    answer_spent(number, steps, Spent::Worker(job_worked()))
}

fn filters_set(number: u64) -> Did {
    answer(number, ListenerResult::FiltersSet)
}

fn pong(number: u64, abandoned: u32) -> Did {
    let vitals = Vitals {
        stalled: false,
        abandoned,
    };
    answer(number, ListenerResult::Pong(vitals))
}

fn idle(number: u64) -> Did {
    answer(number, ListenerResult::Idle)
}

/// What the first event of Notepad's process brings: the application's two
/// workers start, the process is told, and the event's calls are given.
fn first_event(key: ProcessKey) -> [Did; 4] {
    [
        Did::Started(CHECK),
        Did::Started(READING),
        process(key),
        Did::Gave(CHECK, Given::Check),
    ]
}

/// A read of `token`.
fn read(token: &IdRef<Token>) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: Subject::Token(token.clone(), Sealed::fixture()),
        set: Vec::new(),
    }))
}

/// A worker's read of the object it keeps as `id`, in Notepad's document,
/// which reads no property.
fn node_read(id: Id) -> Done {
    Done::Read(NodeRead {
        node: IdRef::sent(id, Some(node_window(EDIT))),
        window: node_window(EDIT),
        values: PropertyReads::default(),
    })
}

/// Answers a read on worker `worker` with its object `n`, kept for it.
fn read_by(run: &mut Run, worker: u64, n: u64) -> StepOutcome {
    let id = kept_by(worker, n);
    run.answer_kept(StepOutcome::Done(node_read(id)), &[id], true);
    StepOutcome::Done(node_read(id))
}

/// One focus event of Notepad, checked and told, kept as the root's first
/// element.
fn focused() -> Listening {
    let mut listening = Listening::started(&[]);
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, KEY, 0, none_kept());
    assert_eq!(listening.did(), [event(told)]);
    listening
}

/// A `SetFilters` is answered once the start's registration is made, and
/// its filters apply from the step that answers it; one after that is
/// answered at once (`docs/design/protocol.md`, change 4).
#[test]
fn filters_are_set_once_the_desktop_is_registered() {
    let mut listening = Listening::new(&[]);
    listening.set_filters(2, &[EventKind::Alert]);
    assert_eq!(listening.did(), []);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), [filters_set(2)]);
    listening.set_filters(3, &[EventKind::SystemCaret]);
    assert_eq!(listening.did(), [filters_set(3)]);
    let front = front_of(NOTEPAD);
    listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        front.clone(),
    );
    assert_eq!(listening.did(), []);
    let caret = listening.msaa(
        EventKind::SystemCaret,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        front,
    );
    let told = msaa_told(&caret, KEY, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [process(KEY), event(told)]);
}

/// A `Barrier` waits for the start's registration, as for any work left.
#[test]
fn a_barrier_waits_for_the_desktop_registration() {
    let mut listening = Listening::new(&[]);
    listening.barrier(2);
    assert_eq!(listening.did(), []);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), [idle(2)]);
}

/// Filters waiting for the registration are applied in the order they came,
/// each answered, and one Core cancelled is neither applied nor answered.
#[test]
fn a_cancelled_set_filters_is_not_applied() {
    let mut listening = Listening::new(&[]);
    listening.set_filters(2, &[EventKind::Alert]);
    listening.set_filters(3, &[EventKind::SystemCaret]);
    listening.set_filters(4, &[EventKind::Alert]);
    listening.cancel(4, CancelReason::Withdrawn);
    assert_eq!(listening.did(), []);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), [filters_set(2), filters_set(3)]);
    let front = front_of(NOTEPAD);
    listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        front,
    );
    assert_eq!(listening.did(), []);
}

/// The start's registration failed: the listener cannot hear, and its step
/// says so, for the shell to end it `StartFailed`. The `SetFilters` waiting
/// is answered by the pipe's end alone.
#[test]
fn a_failed_desktop_registration_fails_the_start() {
    let mut listening = Listening::new(&[]);
    listening.set_filters(2, KINDS);
    assert_eq!(listening.did(), []);
    let asked = listening.asks.pop_front();
    assert!(
        matches!(asked, Some(ListenerAsks::RegisterDesktop)),
        "{asked:?}"
    );
    let failed = CallError::Failed(AppFailure::TimedOut);
    let failed = listening.step(Input::Registered(Err(failed)));
    assert_eq!(failed, Err(StartFailed));
}

/// Before the first `SetFilters` no event is told but a window's
/// destruction, with the process it names; a watched run's exit is told too
/// (`docs/design/protocol.md`, change 4).
#[test]
fn only_destruction_and_programs_are_told_before_any_filters() {
    let mut listening = Listening::new(&[]);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), []);
    let front = front_of(NOTEPAD);
    listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        front.clone(),
    );
    assert_eq!(listening.did(), []);
    // A window's own destruction keeps its object, as NVDA's does.
    let destroyed = listening.msaa(
        EventKind::Destroy,
        (NOTEPAD, 0),
        Ok(Some(in_front(NOTEPAD))),
        front,
    );
    let told = msaa_told(&destroyed, KEY, (NOTEPAD, 0), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [process(KEY), event(told)]);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    listening.exited(RUN);
    assert_eq!(listening.did(), [exit(RUN)]);
}

#[test]
fn an_ignored_process_is_never_told() {
    let mut listening = Listening::started(&[PROCESS]);
    let front = front_of(NOTEPAD);
    listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        front.clone(),
    );
    assert_eq!(listening.did(), []);
    listening.msaa(
        EventKind::Destroy,
        (NOTEPAD, 0),
        Ok(Some(in_front(NOTEPAD))),
        front,
    );
    assert_eq!(listening.did(), []);
    // Its element is released on the registration thread, as it has no
    // workers.
    listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), [Did::ReleasesOnRegistration(1)]);
}

/// An event of a process not ignored, in a window whose top-level window is
/// an ignored process's, is not told; its process is
/// (`docs/design/protocol.md`, change 5).
#[test]
fn an_event_in_an_ignored_processs_window_is_not_told() {
    let mut listening = Listening::started(&[PROCESS]);
    listening.process = conhost();
    let front = front_of(NOTEPAD);
    listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        front,
    );
    assert_eq!(listening.did(), [process(HOST)]);
}

/// The same for a UI Automation event: its element is released by the
/// worker that checked it, never kept for a message not sent, and the
/// ignored owner its check found is not told.
#[test]
fn an_element_in_an_ignored_processs_window_is_released() {
    let mut listening = Listening::started(&[PROCESS]);
    listening.process = conhost();
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(HOST));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Release(0, 1))]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), []);
}

/// A watched run that cannot be opened to wait on is watched no more, as
/// an `Unopenable` program is not: a later `Watch` of it asks its wait
/// again, whose exit is told.
#[test]
fn a_run_that_cannot_be_waited_on_is_watched_no_more() {
    let mut listening = Listening::started(&[]);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    let run = listening.awaited(RUN);
    listening.input(Input::Unopenable(run));
    assert_eq!(listening.did(), []);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    listening.exited(RUN);
    assert_eq!(listening.did(), [exit(RUN)]);
}

/// A console's window names its client as its owner, while its events come
/// from its console host: the client is told before the first event that
/// names its window, though it was never an event's process.
#[test]
fn a_windows_owner_is_told_before_the_first_event_that_names_it() {
    let mut listening = Listening::started(&[]);
    listening.process = conhost();
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(HOST));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, HOST, 0, none_kept());
    assert_eq!(listening.did(), [process(KEY), event(told)]);
}

/// An owner a batch's worker read is told before the answer that names its
/// window, again after its exit was told: what Core is told of a process
/// comes before anything that names it.
#[test]
fn a_windows_owner_is_told_before_the_first_answer_that_names_it() {
    let mut listening = Listening::started(&[]);
    listening.process = conhost();
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(HOST));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, HOST, 0, none_kept());
    assert_eq!(listening.did(), [process(KEY), event(told)]);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    listening.exited(RUN);
    assert_eq!(listening.did(), [exit(RUN)]);
    listening.steps(3, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    let mut run = listening.steps_job(READING, 3, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    assert_eq!(run.read_owner(KEY), Ok(()));
    listening.ran(READING, run);
    assert_eq!(listening.did(), [process(KEY), results(3, vec![done])]);
}

/// A worker reads an owner before what its root has taken since. A process
/// its root knows by that id that was created after the read is left to its
/// events and exit. One created before it has exited, as Windows gives an
/// ended process's id to a later one: the root replaces the known one and
/// tells the new one, before the event that names its window, and leaves the
/// known one's exit to its wait (`docs/design/protocol.md`, change 4).
#[test]
fn an_owners_read_replaces_only_a_process_known_by_its_id_created_before_it() {
    for (created, replaces) in [(2, false), (0, true)] {
        let mut listening = Listening::started(&[]);
        listening.process = (PROCESS, Some(running(created)));
        let front = front_of(NOTEPAD);
        let alert = listening.msaa(
            EventKind::Alert,
            (NOTEPAD, -4),
            Ok(Some(in_front(NOTEPAD))),
            front,
        );
        let known = running(created).key;
        let told = msaa_told(&alert, known, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
        assert_eq!(listening.did(), [process(known), event(told)], "{created}");
        listening.process = conhost();
        let about = listening.uia(EventKind::UiaFocus, "focus");
        assert_eq!(listening.did(), first_event(HOST), "{created}");
        // Its check read run 1 as the window's owner.
        listening.check(CHECK, (&about, "focus"), &[], &[]);
        listening.checked(CHECK, focus_found(&about, "focus"));
        let told = event(focus_told(&about, HOST, 0, none_kept()));
        let did = if replaces {
            vec![process(KEY), told]
        } else {
            vec![told]
        };
        assert_eq!(listening.did(), did, "{created}");
    }
}

/// A focus event is told with its element, kept in the window its check
/// found it in, and what the calls of NVDA's handler found. The next event's
/// check is given the probe and lent the kept element of its runtime id,
/// and Core reads a told element on its application's reading worker, lent
/// it.
#[test]
fn a_focus_event_is_told_with_its_element_and_what_nvdas_handler_reads() {
    let mut listening = focused();
    listening.now = 500_000;
    let next = listening.uia(EventKind::UiaFocus, "next");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(CHECK, (&next, "next"), &[probe(EDIT, 0)], &[root(0)]);
    let found = CheckedEvent {
        kept: vec![(root(0), Ok(true))],
        ..focus_found(&next, "next")
    };
    listening.checked(CHECK, found);
    let kept = Kept::from_iter([(token(0), Ok(true))]);
    assert_eq!(listening.did(), [event(focus_told(&next, KEY, 1, kept))]);

    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut run = listening.steps_job(READING, 2, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(2, vec![done])]);
}

/// The listener keeps each window's probe, by its window, for the checks
/// after, while it stands: one begun more than its life before a check's
/// answer is dropped.
#[test]
fn each_windows_probe_is_kept_for_the_next_checks_within_its_life() {
    const PANE: WindowHandle = WindowHandle(34);
    let pane_id = RuntimeId(vec![42, 34]);
    let mut listening = Listening::started(&[]);
    let about = listening.about(EventKind::UiaFocus);
    listening.uia_with(about.clone(), "pane", pane_id.clone());
    assert_eq!(listening.did(), first_event(KEY));
    listening.check_of(CHECK, (&about, "pane", pane_id.clone()), &[], &[]);
    let pane_window = node_window(PANE);
    let pane = CheckedEvent {
        runtime_id: pane_id.clone(),
        element: CheckedElement::Placed(Lent::placed(unopened("pane"), pane_window)),
        probe: Some(probe(PANE, 0)),
        ..focus_found(&about, "pane")
    };
    listening.checked(CHECK, pane);
    let told = Tell {
        object: Told::Element {
            token: token_in(0, PANE),
            runtime_id: pane_id,
        },
        checked: Some(Checked {
            probe: Some(probe(PANE, 0)),
            keyboard_focus: Some(Ok(true)),
            kept: none_kept(),
            worked: job_worked(),
        }),
        ..focus_told(&about, KEY, 0, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);

    let edit = listening.uia(EventKind::UiaFocus, "edit");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(CHECK, (&edit, "edit"), &[probe(PANE, 0)], &[]);
    listening.checked(CHECK, focus_found(&edit, "edit"));
    assert_eq!(
        listening.did(),
        [event(focus_told(&edit, KEY, 1, none_kept()))]
    );

    // Both stand for the next check; the answer that comes after their
    // life keeps only the probe it brings.
    let late = listening.uia(EventKind::UiaFocus, "late");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    let both = [probe(EDIT, 0), probe(PANE, 0)];
    listening.check(CHECK, (&late, "late"), &both, &[root(1)]);
    listening.now = 500_001;
    let fresh = probe(EDIT, 500_001);
    let found = CheckedEvent {
        probe: Some(fresh),
        kept: vec![(root(1), Ok(true))],
        ..focus_found(&late, "late")
    };
    listening.checked(CHECK, found);
    let told = Tell {
        checked: Some(Checked {
            probe: Some(fresh),
            keyboard_focus: Some(Ok(true)),
            kept: Kept::from_iter([(token(1), Ok(true))]),
            worked: job_worked(),
        }),
        ..focus_told(&late, KEY, 2, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);
    let last = listening.uia(EventKind::UiaFocus, "last");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(CHECK, (&last, "last"), &[fresh], &[root(1), root(2)]);
    let found = CheckedEvent {
        kept: vec![(root(1), Ok(false)), (root(2), Ok(true))],
        ..focus_found(&last, "last")
    };
    listening.checked(CHECK, found);
    let kept = Kept::from_iter([(token(1), Ok(false)), (token(2), Ok(true))]);
    let told = Tell {
        checked: Some(Checked {
            probe: Some(probe(EDIT, 0)),
            keyboard_focus: Some(Ok(true)),
            kept,
            worked: job_worked(),
        }),
        ..focus_told(&last, KEY, 3, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);
}

/// An event whose program is a later run of its id replaces the record of
/// the one before, with no exit, since only a wait tells one: the first
/// run's workers close, and its check's answer, which comes after, is not
/// told and its element is released where it ran.
#[test]
fn an_event_of_a_process_that_has_ended_is_not_told_as_the_next_ones() {
    let mut listening = Listening::started(&[]);
    let first = listening.uia(EventKind::UiaFocus, "first");
    assert_eq!(listening.did(), first_event(KEY));
    listening.process.1 = Some(running(2));
    listening.now = 100;
    let next = listening.uia(EventKind::UiaFocus, "next");
    let later = running(2).key;
    assert_eq!(
        listening.did(),
        [
            Did::Started(NEXT),
            Did::Started(NEXT + 1),
            process(later),
            Did::Ended(READING),
            Did::Gave(NEXT, Given::Check),
        ]
    );
    listening.check(CHECK, (&first, "first"), &[], &[]);
    listening.checked(CHECK, focus_found(&first, "first"));
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Release(0, 1))]);
    listening.check(NEXT, (&next, "next"), &[], &[]);
    listening.checked(NEXT, focus_found(&next, "next"));
    let told = focus_told(&next, later, 0, none_kept());
    assert_eq!(listening.did(), [event(told)]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), [Did::Ended(CHECK)]);
}

/// A focus's check is lent each element kept for an event with its runtime
/// id, of whatever kind, and none of another runtime id; the focus is told
/// with each one's answer.
#[test]
fn a_focus_event_answers_for_each_kept_element_with_its_runtime_id() {
    let mut listening = focused();
    let selected = listening.uia(EventKind::UiaElementSelected, "selected");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(
        CHECK,
        (&selected, "selected"),
        &[probe(EDIT, 0)],
        &[root(0)],
    );
    // A selection reads no focus.
    let found = CheckedEvent {
        keyboard_focus: None,
        ..focus_found(&selected, "selected")
    };
    listening.checked(CHECK, found);
    let told = Tell {
        checked: Some(Checked {
            probe: Some(probe(EDIT, 0)),
            keyboard_focus: None,
            kept: none_kept(),
            worked: job_worked(),
        }),
        ..focus_told(&selected, KEY, 1, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);

    let other_id = RuntimeId(vec![42, 99]);
    let about = listening.about(EventKind::UiaFocus);
    listening.uia_with(about.clone(), "other", other_id.clone());
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check_of(
        CHECK,
        (&about, "other", other_id.clone()),
        &[probe(EDIT, 0)],
        &[],
    );
    let found = CheckedEvent {
        runtime_id: other_id.clone(),
        ..focus_found(&about, "other")
    };
    listening.checked(CHECK, found);
    let told = Tell {
        object: Told::Element {
            token: token(2),
            runtime_id: other_id,
        },
        ..focus_told(&about, KEY, 2, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);

    let last = listening.uia(EventKind::UiaFocus, "last");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(
        CHECK,
        (&last, "last"),
        &[probe(EDIT, 0)],
        &[root(0), root(1)],
    );
    let found = CheckedEvent {
        kept: vec![(root(0), Ok(true)), (root(1), Ok(false))],
        ..focus_found(&last, "last")
    };
    listening.checked(CHECK, found);
    let kept = Kept::from_iter([(token(0), Ok(true)), (token(1), Ok(false))]);
    assert_eq!(listening.did(), [event(focus_told(&last, KEY, 3, kept))]);
}

/// The first one's check runs as the second arrives: the second's check is
/// lent the first one's element, kept once the first is told, though it
/// was heard before.
#[test]
fn a_repeated_focus_sees_the_element_of_the_one_before() {
    let mut listening = Listening::started(&[]);
    let first = listening.uia(EventKind::UiaFocus, "first");
    assert_eq!(listening.did(), first_event(KEY));
    let second = listening.uia(EventKind::UiaFocus, "second");
    assert_eq!(listening.did(), []);
    listening.check(CHECK, (&first, "first"), &[], &[]);
    listening.checked(CHECK, focus_found(&first, "first"));
    let told = focus_told(&first, KEY, 0, none_kept());
    assert_eq!(
        listening.did(),
        [event(told), Did::Gave(CHECK, Given::Check)]
    );
    // Its probes are those of the moment it was heard, before the first's
    // answer; what it is lent is what the root keeps as it is given.
    listening.check(CHECK, (&second, "second"), &[], &[root(0)]);
    let found = CheckedEvent {
        kept: vec![(root(0), Ok(true))],
        ..focus_found(&second, "second")
    };
    listening.checked(CHECK, found);
    let kept = Kept::from_iter([(token(0), Ok(true))]);
    assert_eq!(listening.did(), [event(focus_told(&second, KEY, 1, kept))]);
}

#[test]
fn elements_are_released_once_core_names_them_no_more() {
    let mut listening = focused();
    // Its messages were the filters' answer, the process and the event.
    listening.hold(2, &[]);
    assert_eq!(listening.did(), []);
    listening.hold(3, &[root(0)]);
    assert_eq!(listening.did(), []);
    listening.hold(3, &[]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(0, 1))]);
    listening.release(READING, (0, 1));
    assert_eq!(listening.did(), []);
}

/// A foreground stop abandons the reading worker to its call; the element
/// the root keeps is lent to the worker that replaces it, and the abandoned
/// worker's late answer ends it.
#[test]
fn a_foreground_stop_loses_no_element_the_root_keeps() {
    let mut listening = focused();
    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut late = listening.steps_job(READING, 2, &[root(0)]);
    listening.cancel(2, CancelReason::ForegroundStop);
    assert_eq!(
        listening.did(),
        [Did::Started(NEXT), Did::Abandoned(READING)]
    );
    listening.steps(3, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(NEXT, Given::Steps(3))]);
    let mut run = listening.steps_job(NEXT, 3, &[root(0)]);
    let done = read_by(&mut run, NEXT, 0);
    listening.ran(NEXT, run);
    assert_eq!(listening.did(), [results(3, vec![done])]);
    read_by(&mut late, READING, 0);
    listening.ran(READING, late);
    assert_eq!(
        listening.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
}

/// A request is answered not there when its process exits: the busy
/// worker releases the element it was lent, and what it read, and ends once
/// its call returns.
#[test]
fn a_request_ends_when_its_process_does() {
    let mut listening = focused();
    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut late = listening.steps_job(READING, 2, &[root(0)]);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    listening.exited(RUN);
    assert_eq!(
        listening.did(),
        [ended(2, Outcome::NotThere), exit(RUN), Did::Ended(CHECK)]
    );
    read_by(&mut late, READING, 0);
    listening.ran(READING, late);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(0, 1))]);
    listening.release(READING, (0, 1));
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(1, 0))]);
    listening.release(READING, (1, 0));
    assert_eq!(listening.did(), [Did::Ended(READING)]);
}

/// MSAA events wait for their foreground window, and are told once it is in
/// front, each judged by what is in front then; a `Barrier` waits for them
/// and a `Ping` for nothing.
#[test]
fn msaa_events_wait_for_their_foreground() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    let foreground = listening.msaa(
        EventKind::Foreground,
        (TERMINAL, -4),
        Ok(Some(behind(TERMINAL, notepad.clone()))),
        notepad.clone(),
    );
    assert_eq!(listening.did(), [process(KEY)]);
    let outside = [Relation::Outside; 3];
    let child = Ok(Some(facts(
        (TERMINAL_CHILD, TERMINAL),
        PROCESS,
        notepad.clone(),
        outside,
        false,
    )));
    let focus = listening.msaa(EventKind::MsaaFocus, (TERMINAL_CHILD, -4), child, notepad);
    assert_eq!(listening.did(), []);
    listening.barrier(2);
    listening.ping(3);
    assert_eq!(listening.did(), [pong(3, 0)]);
    assert_eq!(
        listening.listener.next_due(),
        Some(Time(FOREGROUND_HOLD_US))
    );
    let terminal = front_of(TERMINAL);
    let alert = listening.msaa(
        EventKind::Alert,
        (TERMINAL, -4),
        Ok(Some(in_front(TERMINAL))),
        terminal.clone(),
    );
    let under = [Relation::Under, Relation::Equal, Relation::Under];
    let child = Ok(Some(facts(
        (TERMINAL_CHILD, TERMINAL),
        PROCESS,
        terminal,
        under,
        true,
    )));
    assert_eq!(
        listening.did(),
        [
            event(msaa_told(
                &foreground,
                KEY,
                (TERMINAL, -4),
                Ok(Some(in_front(TERMINAL)))
            )),
            event(msaa_told(&focus, KEY, (TERMINAL_CHILD, -4), child)),
            event(msaa_told(
                &alert,
                KEY,
                (TERMINAL, -4),
                Ok(Some(in_front(TERMINAL)))
            )),
            idle(2),
        ]
    );
    assert_eq!(listening.listener.next_due(), None);
}

#[test]
fn a_barrier_waits_for_a_registration_and_a_check_and_a_ping_for_nothing() {
    let mut listening = Listening::new(&[]);
    listening.set_filters(FILTERS, KINDS);
    listening.barrier(2);
    listening.ping(3);
    assert_eq!(listening.did(), [pong(3, 0)]);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), [filters_set(FILTERS), idle(2)]);
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
    listening.barrier(4);
    listening.ping(5);
    assert_eq!(listening.did(), [pong(5, 0)]);
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, KEY, 0, none_kept());
    assert_eq!(listening.did(), [event(told), idle(4)]);
}

/// A `Barrier` waits for no call Core has cancelled. The late answer of a
/// worker still in use frees what it read; one abandoned ends.
#[test]
fn a_barrier_waits_for_no_call_core_has_cancelled() {
    for reason in [CancelReason::Withdrawn, CancelReason::ForegroundStop] {
        let mut listening = focused();
        listening.steps(2, vec![read(&token(0))]);
        assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
        let mut late = listening.steps_job(READING, 2, &[root(0)]);
        listening.barrier(3);
        assert_eq!(listening.did(), [], "{reason:?}");
        listening.cancel(2, reason);
        let did = match reason {
            CancelReason::Withdrawn => vec![idle(3)],
            CancelReason::ForegroundStop => {
                vec![Did::Started(NEXT), Did::Abandoned(READING), idle(3)]
            }
        };
        assert_eq!(listening.did(), did, "{reason:?}");
        read_by(&mut late, READING, 0);
        listening.ran(READING, late);
        match reason {
            CancelReason::Withdrawn => {
                let release = Did::Gave(READING, Given::Release(1, 0));
                assert_eq!(listening.did(), [release]);
                listening.release(READING, (1, 0));
                assert_eq!(listening.did(), []);
            }
            CancelReason::ForegroundStop => {
                let ended = [
                    Did::Ended(READING),
                    Did::Logged("an abandoned worker's answer"),
                ];
                assert_eq!(listening.did(), ended);
            }
        }
    }
}

#[test]
fn a_foreground_that_never_comes_is_told_after_its_wait() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    let behind_notepad = Ok(Some(behind(TERMINAL, notepad.clone())));
    let foreground = listening.msaa(
        EventKind::Foreground,
        (TERMINAL, -4),
        behind_notepad,
        notepad.clone(),
    );
    assert_eq!(listening.did(), [process(KEY)]);
    listening.now = FOREGROUND_HOLD_US - 1;
    listening.due(notepad.clone());
    assert_eq!(listening.did(), []);
    listening.now = FOREGROUND_HOLD_US;
    listening.due(notepad.clone());
    let told = msaa_told(
        &foreground,
        KEY,
        (TERMINAL, -4),
        Ok(Some(behind(TERMINAL, notepad))),
    );
    assert_eq!(listening.did(), [event(told)]);
    assert_eq!(listening.listener.next_due(), None);
}

/// Events held whose wait ends are told with what is in front as they are
/// released, not as they arrived. Their release by an event is
/// `msaa_events_wait_for_their_foreground`.
#[test]
fn a_held_event_is_told_with_what_is_in_front_as_it_is_released() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    let foreground = listening.msaa(
        EventKind::Foreground,
        (TERMINAL, -4),
        Ok(Some(behind(TERMINAL, notepad.clone()))),
        notepad.clone(),
    );
    let focus = listening.msaa(
        EventKind::MsaaFocus,
        (TERMINAL, -4),
        Ok(Some(behind(TERMINAL, notepad.clone()))),
        notepad,
    );
    assert_eq!(listening.did(), [process(KEY)]);
    listening.now = FOREGROUND_HOLD_US;
    listening.due(front_of(TERMINAL));
    assert_eq!(
        listening.did(),
        [
            event(msaa_told(
                &foreground,
                KEY,
                (TERMINAL, -4),
                Ok(Some(in_front(TERMINAL)))
            )),
            event(msaa_told(
                &focus,
                KEY,
                (TERMINAL, -4),
                Ok(Some(in_front(TERMINAL)))
            )),
        ]
    );
}

/// Nothing but an event or the timer says what is in front.
#[test]
fn no_other_input_ends_a_hold_by_time() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    let behind_notepad = Ok(Some(behind(TERMINAL, notepad.clone())));
    let foreground = listening.msaa(
        EventKind::Foreground,
        (TERMINAL, -4),
        behind_notepad,
        notepad.clone(),
    );
    listening.now = FOREGROUND_HOLD_US;
    listening.ping(2);
    assert_eq!(listening.did(), [process(KEY), pong(2, 0)]);
    listening.due(notepad.clone());
    let told = msaa_told(
        &foreground,
        KEY,
        (TERMINAL, -4),
        Ok(Some(behind(TERMINAL, notepad))),
    );
    assert_eq!(listening.did(), [event(told)]);
}

/// With nothing in front, a foreground event waits for its window, as NVDA
/// defers while `getForegroundWindow` gives 0, which is not the window
/// (`IAccessibleHandler/internalWinEventHandler.py` 234 to 240), and no
/// window stands to what is in front.
#[test]
fn a_foreground_waits_while_nothing_is_in_front() {
    let mut listening = Listening::started(&[]);
    let nothing = Ok(Some(behind(TERMINAL, NOTHING_IN_FRONT)));
    let foreground = listening.msaa(
        EventKind::Foreground,
        (TERMINAL, -4),
        nothing,
        NOTHING_IN_FRONT,
    );
    assert_eq!(listening.did(), [process(KEY)]);
    listening.now = FOREGROUND_HOLD_US - 1;
    listening.due(NOTHING_IN_FRONT);
    assert_eq!(listening.did(), []);
    listening.now = FOREGROUND_HOLD_US;
    listening.due(NOTHING_IN_FRONT);
    let nothing = Ok(Some(behind(TERMINAL, NOTHING_IN_FRONT)));
    let told = msaa_told(&foreground, KEY, (TERMINAL, -4), nothing);
    assert_eq!(listening.did(), [event(told)]);
}

/// With nothing in front, a window's own show is of no window in front: no
/// window Windows names is the missing one.
#[test]
fn a_windows_own_show_is_not_told_with_nothing_in_front() {
    let mut listening = Listening::started(&[]);
    let nothing = Ok(Some(behind(NOTEPAD, NOTHING_IN_FRONT)));
    listening.msaa(EventKind::Show, (NOTEPAD, 0), nothing, NOTHING_IN_FRONT);
    assert_eq!(listening.did(), []);
}

/// A window's own show is taken of the one in front alone, as its client
/// object's; an object's show is taken of its client or a child.
#[test]
fn a_windows_own_show_is_told_of_the_one_in_front() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    listening.msaa(
        EventKind::Show,
        (TERMINAL, 0),
        Ok(Some(behind(TERMINAL, notepad.clone()))),
        notepad.clone(),
    );
    assert_eq!(listening.did(), []);
    let show = listening.msaa(
        EventKind::Show,
        (NOTEPAD, 0),
        Ok(Some(in_front(NOTEPAD))),
        notepad.clone(),
    );
    let told = msaa_told(&show, KEY, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [process(KEY), event(told)]);
    listening.msaa(
        EventKind::Show,
        (TERMINAL, -2),
        Ok(Some(behind(TERMINAL, notepad.clone()))),
        notepad,
    );
    assert_eq!(listening.did(), []);
}

/// An event's window that has gone is no window: an event of it is not
/// taken, but a window's destruction, which is told whatever its window.
#[test]
fn only_a_destruction_is_told_of_a_window_that_has_gone() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    listening.msaa(EventKind::Alert, (NOTEPAD, -4), Ok(None), notepad.clone());
    assert_eq!(listening.did(), []);
    let destroyed = listening.msaa(EventKind::Destroy, (NOTEPAD, 0), Ok(None), notepad);
    let told = msaa_told(&destroyed, KEY, (NOTEPAD, 0), Ok(None));
    assert_eq!(listening.did(), [process(KEY), event(told)]);
}

/// An event's window whose read failed is told with why, so that Core
/// logs it: an event of it is not taken, as of no window, but a window's
/// destruction is told carrying the failure (`books/dev/src/reference/crates/verbatim-model.md`, "The rewrite's messages").
#[test]
fn a_destruction_is_told_with_why_its_window_was_not_read() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    let failed = || Err(NoAnswer::Failed(AppFailure::TimedOut));
    listening.msaa(EventKind::Alert, (NOTEPAD, -4), failed(), notepad.clone());
    assert_eq!(listening.did(), []);
    let destroyed = listening.msaa(EventKind::Destroy, (NOTEPAD, 0), failed(), notepad);
    let told = msaa_told(&destroyed, KEY, (NOTEPAD, 0), failed());
    assert_eq!(listening.did(), [process(KEY), event(told)]);
}

#[test]
fn it_reads_only_what_it_heard() {
    let mut listening = Listening::started(&[]);
    let focus = Op::Read(BatchStep::boxed(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: Vec::new(),
    }));
    listening.steps(2, vec![focus]);
    assert_eq!(listening.did(), [ended(2, Outcome::Refused)]);
}

/// What another reader keeps is not there alone, and beside the listener's
/// own it is not lent to the worker that runs the batch. Core takes both
/// answers alike (`an_old_generations_id_is_sent_as_one_that_names_nothing`).
#[test]
fn what_another_reader_keeps_is_not_there_alone_or_beside_its_own() {
    let mut listening = focused();
    let other = IdRef::sent(Id::mint(Keeper::Elsewhere, 0), None);
    listening.steps(2, vec![read(&other)]);
    assert_eq!(listening.did(), [ended(2, Outcome::NotThere)]);
    listening.steps(3, vec![read(&other), read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    let mut run = listening.steps_job(READING, 3, &[root(0)]);
    let missing = StepOutcome::NotThere(Missing::Id);
    run.answer_kept(StepOutcome::NotThere(Missing::Id), &[], false);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(3, vec![missing, done])]);
}

/// Once a process exits, nothing of it is told: its reading worker ends, its
/// held MSAA events are dropped, its running check's answer is released
/// where it ran, and an event that arrives as it has ended makes it no
/// application again.
#[test]
fn nothing_of_a_process_is_told_after_its_exit() {
    let mut listening = Listening::started(&[]);
    let about = listening.uia(EventKind::UiaFocus, "focus");
    let notepad = front_of(NOTEPAD);
    listening.msaa(
        EventKind::Foreground,
        (TERMINAL, -4),
        Ok(Some(behind(TERMINAL, notepad.clone()))),
        notepad.clone(),
    );
    listening.msaa(
        EventKind::MsaaFocus,
        (TERMINAL, -4),
        Ok(Some(behind(TERMINAL, notepad.clone()))),
        notepad.clone(),
    );
    assert_eq!(listening.did(), first_event(KEY));
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    listening.exited(RUN);
    assert_eq!(listening.did(), [exit(RUN), Did::Ended(READING)]);
    listening.now = FOREGROUND_HOLD_US;
    listening.due(notepad.clone());
    assert_eq!(listening.did(), []);
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Release(0, 1))]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), [Did::Ended(CHECK)]);
    listening.process.1 = None;
    listening.uia(EventKind::UiaFocus, "late");
    listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad,
    );
    assert_eq!(listening.did(), [Did::ReleasesOnRegistration(1)]);
}

/// An element belongs to the process its event came from, though its window
/// is another's, as a web view's host's is: it is read on that process's
/// worker, and released with what was read of it at that process's exit.
#[test]
fn an_element_belongs_to_the_process_its_event_came_from() {
    let web = ProcessRun {
        pid: Pid(7000),
        created: 1,
    };
    let mut listening = Listening::started(&[]);
    let program = Program {
        key: ProcessKey::Run(web),
        name: AppName::of("webview"),
    };
    listening.process = (web.pid, Some(program));
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(ProcessKey::Run(web)));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, ProcessKey::Run(web), 0, none_kept());
    assert_eq!(listening.did(), [process(KEY), event(told)]);
    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut run = listening.steps_job(READING, 2, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(2, vec![done])]);
    listening.watch(&[web]);
    assert_eq!(listening.did(), [Did::Awaits(web)]);
    listening.exited(web);
    assert_eq!(
        listening.did(),
        [
            exit(web),
            Did::Ended(CHECK),
            Did::Gave(READING, Given::Release(1, 0)),
        ]
    );
    let lost = Dump {
        ids: vec![(kept_by(READING, 0), true), (root(0), true)],
        vitals: Vitals {
            stalled: false,
            abandoned: 0,
        },
    };
    assert_eq!(listening.listener.dump(), lost);
    listening.release(READING, (1, 0));
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(0, 1))]);
    listening.release(READING, (0, 1));
    assert_eq!(listening.did(), [Did::Ended(READING)]);
}

/// Core has a new listener watch the runs it holds: one that has gone is
/// told exited as its watch opens, and a second watch of a run asks no
/// second wait.
#[test]
fn a_watched_run_that_has_gone_is_told_exited_once() {
    let mut listening = Listening::started(&[]);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), []);
    // It had gone before the listener started.
    listening.exited(RUN);
    assert_eq!(listening.did(), [exit(RUN)]);
}

/// A listener restarts and the old program's id is reused
/// (`docs/design/protocol.md`, sequence 16): the new run is told and
/// recorded, and Core's watch of the old run tells only its exit, leaving the
/// new run's record and its events.
#[test]
fn a_watch_of_a_run_whose_id_is_reused_tells_its_exit_and_keeps_the_new_run() {
    let mut listening = Listening::started(&[]);
    listening.process = (PROCESS, Some(running(2)));
    let later = running(2).key;
    let notepad = front_of(NOTEPAD);
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad.clone(),
    );
    let told = msaa_told(&alert, later, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [process(later), event(told)]);
    // Core holds the old run: its id names a later process.
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
    listening.exited(RUN);
    assert_eq!(listening.did(), [exit(RUN)]);
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad,
    );
    let told = msaa_told(&alert, later, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [event(told)]);
}

/// A read of a later run of an id replaces its record and is told, with no
/// exit: the run it replaces is told exited by its own wait alone, which
/// leaves the new record (`docs/design/protocol.md`, change 4).
#[test]
fn a_process_with_a_reused_id_replaces_the_one_before_whose_wait_tells_its_exit() {
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad.clone(),
    );
    listening.watch(&[RUN]);
    let told = msaa_told(&alert, KEY, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(
        listening.did(),
        [process(KEY), event(told), Did::Awaits(RUN)]
    );
    listening.process.1 = Some(running(2));
    let later = running(2).key;
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad.clone(),
    );
    let told = msaa_told(&alert, later, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [process(later), event(told)]);
    // An event read of the old run, which has exited, is dropped.
    listening.process.1 = Some(running(1));
    listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad.clone(),
    );
    assert_eq!(listening.did(), []);
    // The old one's exit, told by its wait, is not the new one's.
    listening.exited(RUN);
    assert_eq!(listening.did(), [exit(RUN)]);
    listening.process.1 = Some(running(2));
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad,
    );
    let told = msaa_told(&alert, later, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [event(told)]);
}

/// An unopenable record names an event whose read failed while it holds an
/// opened run of its id, and ends at an opened run's read, with no exit
/// (`docs/design/protocol.md`, changes 4 and 19).
#[test]
fn an_unopenable_record_ends_at_a_process_of_an_opened_run_of_its_id() {
    let unopenable = Program {
        key: ProcessKey::Unopenable(PROCESS),
        name: AppName::NotRead,
    };
    let mut listening = Listening::started(&[]);
    let notepad = front_of(NOTEPAD);
    listening.process = (PROCESS, Some(unopenable.clone()));
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad.clone(),
    );
    let told = msaa_told(
        &alert,
        unopenable.key,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
    );
    assert_eq!(listening.did(), [process(unopenable.key), event(told)]);
    listening.process = (PROCESS, Some(running(2)));
    let later = running(2).key;
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad.clone(),
    );
    let told = msaa_told(&alert, later, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [process(later), event(told)]);
    // A failed read cannot show the opened run to have exited.
    listening.process = (PROCESS, Some(unopenable));
    let alert = listening.msaa(
        EventKind::Alert,
        (NOTEPAD, -4),
        Ok(Some(in_front(NOTEPAD))),
        notepad,
    );
    let told = msaa_told(&alert, later, (NOTEPAD, -4), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [event(told)]);
}

/// An event replaces one of its kind and element whose calls wait, whose
/// element is released on the check worker; a focus replaces none.
#[test]
fn an_event_replaces_one_whose_calls_wait() {
    let mut listening = Listening::started(&[]);
    let selected = EventKind::UiaElementSelected;
    let first = listening.uia(selected, "s1");
    assert_eq!(listening.did(), first_event(KEY));
    for element in ["s2", "s3"] {
        listening.uia(selected, element);
    }
    let last = listening.uia(selected, "s4");
    let focus = listening.uia(EventKind::UiaFocus, "f1");
    let refocus = listening.uia(EventKind::UiaFocus, "f2");
    assert_eq!(listening.did(), []);
    listening.check(CHECK, (&first, "s1"), &[], &[]);
    listening.checked(CHECK, focus_found(&first, "s1"));
    let told = focus_told(&first, KEY, 0, none_kept());
    let release = Did::Gave(CHECK, Given::Release(0, 1));
    assert_eq!(listening.did(), [event(told), release]);
    listening.release(CHECK, (0, 1));
    let release = Did::Gave(CHECK, Given::Release(0, 1));
    assert_eq!(listening.did(), [release]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    // Each was heard before the first's probe came.
    let probes = [];
    listening.check(CHECK, (&last, "s4"), &probes, &[root(0)]);
    listening.checked(CHECK, focus_found(&last, "s4"));
    let told = focus_told(&last, KEY, 1, none_kept());
    assert_eq!(
        listening.did(),
        [event(told), Did::Gave(CHECK, Given::Check)]
    );
    listening.check(CHECK, (&focus, "f1"), &probes, &[root(0), root(1)]);
    listening.checked(CHECK, focus_found(&focus, "f1"));
    let told = focus_told(&focus, KEY, 2, none_kept());
    assert_eq!(
        listening.did(),
        [event(told), Did::Gave(CHECK, Given::Check)]
    );
    let lent = [root(0), root(1), root(2)];
    listening.check(CHECK, (&refocus, "f2"), &probes, &lent);
    listening.checked(CHECK, focus_found(&refocus, "f2"));
    let told = focus_told(&refocus, KEY, 3, none_kept());
    assert_eq!(listening.did(), [event(told)]);
}

/// An event whose window was hung as it arrived is dropped, its element
/// released, and the hang reported in its place.
#[test]
fn a_hung_windows_event_is_dropped_and_reported() {
    let mut listening = Listening::started(&[]);
    let hung = in_front(NOTEPAD);
    let about = About {
        hung: Some(hung.clone()),
        ..listening.about(EventKind::UiaFocus)
    };
    listening.uia_with(about.clone(), "focus", runtime_id());
    let report = Tell {
        kind: EventKind::HungWindow,
        ..msaa_told(&about, KEY, (NOTEPAD, 0), Ok(Some(hung)))
    };
    assert_eq!(
        listening.did(),
        [Did::ReleasesOnRegistration(1), process(KEY), event(report)]
    );
}

/// A window's destruction is told whether or not its window was hung, with
/// no report of the hang, as the kinds that end something are.
#[test]
fn a_destruction_of_a_hung_window_is_told_without_a_hang() {
    let mut listening = Listening::started(&[]);
    let hung = in_front(NOTEPAD);
    let about = About {
        hung: Some(hung),
        ..listening.about(EventKind::Destroy)
    };
    let msaa = Msaa {
        ids: MsaaIds {
            window: NOTEPAD,
            object: 0,
            child: 0,
        },
        window: Ok(Some(in_front(NOTEPAD))),
        front: front_of(NOTEPAD),
    };
    let heard = Heard {
        about: about.clone(),
        object: Object::Msaa(Box::new(msaa)),
    };
    listening.input(Input::Heard(heard));
    let told = msaa_told(&about, KEY, (NOTEPAD, 0), Ok(Some(in_front(NOTEPAD))));
    assert_eq!(listening.did(), [process(KEY), event(told)]);
}

/// An application's reading workers are abandoned to calls that never return
/// at most twice: a third foreground stop leaves its worker to finish, and
/// the request after waits for it.
#[test]
fn two_workers_of_an_application_are_abandoned_at_most() {
    let mut listening = focused();
    for number in 2..5 {
        listening.steps(number, vec![read(&token(0))]);
        listening.cancel(number, CancelReason::ForegroundStop);
    }
    listening.steps(5, vec![read(&token(0))]);
    assert_eq!(
        listening.did(),
        [
            Did::Gave(READING, Given::Steps(2)),
            Did::Started(NEXT),
            Did::Abandoned(READING),
            Did::Gave(NEXT, Given::Steps(3)),
            Did::Started(NEXT + 1),
            Did::Abandoned(NEXT),
            Did::Gave(NEXT + 1, Given::Steps(4)),
        ]
    );
    listening.ping(6);
    assert_eq!(listening.did(), [pong(6, 2)]);
    listening.hang(READING, 2);
    listening.hang(NEXT, 3);
    let late = listening.steps_job(NEXT + 1, 4, &[root(0)]);
    listening.ran(NEXT + 1, late);
    assert_eq!(listening.did(), [Did::Gave(NEXT + 1, Given::Steps(5))]);
    let mut run = listening.steps_job(NEXT + 1, 5, &[root(0)]);
    let done = read_by(&mut run, NEXT + 1, 0);
    listening.ran(NEXT + 1, run);
    assert_eq!(listening.did(), [results(5, vec![done])]);
}

/// A `Barrier` Core cancelled while a read runs is never answered; the read
/// still is.
#[test]
fn a_cancelled_barrier_is_never_answered() {
    let mut listening = focused();
    listening.steps(3, vec![read(&token(0))]);
    listening.barrier(4);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    listening.cancel(4, CancelReason::Withdrawn);
    assert_eq!(listening.did(), []);
    let mut run = listening.steps_job(READING, 3, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(3, vec![done])]);
}

/// The harness's own check: an effect never taken fails the test at its
/// end.
#[test]
#[should_panic(
    expected = "effects never taken: [Sent(Answer(Answer { number: RequestNumber(10), outcome: Result(FiltersSet), spent: NoWorker }))]"
)]
fn an_effect_never_taken_fails_the_test() {
    let mut listening = Listening::new(&[]);
    listening.set_filters(FILTERS, KINDS);
    listening.registered(Ok(()));
}

/// The same for a job given and never taken.
#[test]
#[should_panic(expected = "jobs never answered: 1 never taken, and those of []")]
fn a_job_never_answered_fails_the_test() {
    let mut listening = Listening::started(&[]);
    listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
}

/// The same for a job the test took, as its worker would, and never
/// answered.
#[test]
#[should_panic(expected = "jobs never answered: 0 never taken, and those of [WorkerId(1)]")]
fn a_job_taken_and_never_answered_fails_the_test() {
    let mut listening = focused();
    listening.steps(3, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    drop(listening.steps_job(READING, 3, &[root(0)]));
}

/// The same for an ask of the registration thread never answered.
#[test]
#[should_panic(
    expected = "asks never answered: [Await(ProcessRun { pid: Pid(8120), created: 1 })]"
)]
fn an_ask_never_answered_fails_the_test() {
    let mut listening = Listening::started(&[]);
    listening.watch(&[RUN]);
    assert_eq!(listening.did(), [Did::Awaits(RUN)]);
}

/// An element dropped on its way strays, and fails the step that dropped
/// it.
#[test]
#[should_panic(expected = "unopened elements were dropped on their way")]
fn an_element_dropped_on_its_way_fails_its_step() {
    stepping(|| drop(unopened("dropped")));
}
