//! The protocol's rules for the listener, over the readers' world
//! (`verbatim-reader-rules-rewrite`'s `tests/worlds/readers.jsonl`, written
//! by hand, not recorded), each effect asserted.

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

use std::collections::BTreeSet;

use verbatim_listener_logic_rewrite::{FOREGROUND_HOLD_US, Input, Listener, StartFailed};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Ancestors, BatchStep, Done, Filters, Missing, NodeRead, Op, Read, Results, Sealed, StepOutcome,
    Subject, Vitals, WalkEnd,
};
use verbatim_model::peer::fixtures::{self, request, text};
use verbatim_model::peer::window::{TellWindow, WindowFacts};
use verbatim_model::peer::{
    Answer, AppName, Ask, CancelReason, FromListener, Id, IdRef, Keeper, ListenerAsk,
    ListenerResult, NodeWindow, NonEmpty, Outcome, ProcessKey, ProcessRun, Program, ProgramOf,
    RequestNumber, ServedBy, Tell, Time, ToListener, Token, Told,
};
use verbatim_model::property::{PropertyId, PropertyValues, RuntimeId};
use verbatim_model::request::ProviderAnswer;
use verbatim_model::request::{MsaaIds, Probe};
use verbatim_model::tell::{Payload, Read as Answered, Relation};
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::bench::Given;
use verbatim_reader_rules_rewrite::event::{
    About, Front, Heard, Msaa, Object, acceptance, named_window,
};
use verbatim_reader_rules_rewrite::platform::{Platform, UnopenedElement};
use verbatim_reader_rules_rewrite::reader::Reader;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_reader_rules_rewrite::world::{Element, WorldPlatform, stepping};

const WORLD: &str = include_str!("../../verbatim-reader-rules-rewrite/tests/worlds/readers.jsonl");

/// The first application's workers.
const CHECK: u64 = 0;
const READING: u64 = 1;
/// The first to replace one.
const NEXT: u64 = 2;

const NOTEPAD: WindowHandle = WindowHandle(30);
const TERMINAL: WindowHandle = WindowHandle(40);
const PROCESS: Pid = Pid(8120);
const RUN: ProcessRun = ProcessRun {
    pid: PROCESS,
    created: 1,
};
const KEY: ProcessKey = ProcessKey::Run(RUN);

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

/// The bench, as the listener's pair.
type Bench = verbatim_reader_rules_rewrite::bench::Bench<FromListener>;
type Did = verbatim_reader_rules_rewrite::bench::Did<FromListener>;

/// The `SetFilters` that `Served::listening` sends.
const FILTERS: u64 = 10;

struct Served {
    listener: Listener<Element>,
    bench: Bench,
    now: u64,
    /// The process its events come from, and its creation.
    process: (Pid, Option<Program>),
}

impl Drop for Served {
    /// The test's end: every effect was taken and asserted.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        let untaken = self.bench.untaken();
        assert!(
            std::thread::panicking() || untaken.is_empty(),
            "effects never taken: {untaken:?}"
        );
    }
}

/// Notepad's process, run `created`, as a reader reads it.
fn running(created: u64) -> Program {
    Program {
        key: ProcessKey::Run(ProcessRun {
            pid: PROCESS,
            created,
        }),
        name: AppName::of("notepad"),
    }
}

/// Nothing in front, as Windows says when no window is: NVDA's 0 from
/// `getForegroundWindow` and `getAncestor` (`winUser.py` 560 to 562 and 626
/// to 628).
const NOTHING_IN_FRONT: Front = Front {
    window: None,
    root_owner: None,
    active: None,
};

/// A top-level window in front, with no owner.
const fn front_of(window: WindowHandle) -> Front {
    Front {
        window: Some(window),
        root_owner: Some(window),
        active: Some(window),
    }
}

impl Served {
    /// One just started, which ignores `ignored`: it registers its
    /// desktop handlers first.
    fn new(ignored: &[Pid]) -> Self {
        let ignored: BTreeSet<Pid> = ignored.iter().copied().collect();
        let (listener, started) = Listener::new(ignored);
        let mut served = Self {
            listener,
            bench: Bench::new(WORLD).expect("the world loads"),
            now: 0,
            process: (PROCESS, Some(running(1))),
        };
        served.bench.take(started);
        assert_eq!(served.bench.did(), [Did::RegistersDesktop]);
        served
    }

    /// One whose registration is made, and which tells the kinds the tests
    /// send, set by request `FILTERS`.
    fn listening(ignored: &[Pid]) -> Self {
        let mut served = Self::new(ignored);
        served.work();
        assert_eq!(served.bench.did(), []);
        served.set_filters(FILTERS, KINDS);
        assert_eq!(served.bench.did(), [filters_set(FILTERS)]);
        served
    }

    #[track_caller]
    fn input(&mut self, input: Input<Element>) {
        let effects = stepping(|| self.listener.step(input, Time(self.now)));
        self.bench.take(effects.expect("its registration was made"));
    }

    fn ask(&mut self, number: u64, ask: ListenerAsk) {
        let ask = ToListener::Ask(Ask {
            number: request(number),
            deadline: None,
            held: self.bench.held.clone(),
            ask,
        });
        self.input(Input::Core(ask));
    }

    fn set_filters(&mut self, number: u64, kinds: &[EventKind]) {
        self.ask(number, ListenerAsk::SetFilters(filters(kinds)));
    }

    fn ping(&mut self, number: u64) {
        self.ask(number, ListenerAsk::Ping);
    }

    fn barrier(&mut self, number: u64) {
        self.ask(number, ListenerAsk::Barrier);
    }

    /// Runs every job, and has the registration thread make every
    /// registration, until neither is left.
    fn work(&mut self) {
        loop {
            if let Some((worker, outcome)) = self.bench.run(self.now) {
                self.input(Input::Completed(worker, outcome));
            } else if let Some(answer) = self.bench.register(self.now) {
                self.input(match answer {
                    ListenerAnswer::Registered(made) => Input::Registered(made),
                    ListenerAnswer::Exited(run) => Input::Exited(run),
                    ListenerAnswer::Unopenable(run) => Input::Unopenable(run),
                });
            } else {
                break;
            }
        }
    }

    fn send(&mut self, number: u64, steps: Vec<Op>) {
        let batch = self.bench.batch(number, steps);
        self.input(Input::Core(batch));
    }

    /// Core has it watch `runs`.
    fn watch(&mut self, runs: &[ProcessRun]) {
        let runs = NonEmpty::new(runs.to_vec()).expect("a run");
        self.input(Input::Core(ToListener::Watch(runs)));
    }

    fn cancel(&mut self, number: u64, reason: CancelReason) {
        let cancel = self.bench.cancel(number, reason);
        self.input(Input::Core(cancel));
    }

    fn about(&self, kind: EventKind) -> About {
        About {
            kind,
            process: self.process.0,
            program: self.process.1.clone(),
            at: Time(self.now),
            hung: None,
            cached: PropertyValues::default(),
            payload: Payload::None,
        }
    }

    /// A UI Automation event on the document focused in the world.
    fn uia(&mut self, kind: EventKind) {
        let mut platform = self.bench.platform(self.now);
        let element = platform.focused(&[uia::NATIVE_WINDOW]).expect("a focus");
        self.uia_of(kind, element);
    }

    /// The same on `element`, which has the document's runtime id.
    fn uia_of(&mut self, kind: EventKind, element: Element) {
        let heard = Heard {
            about: self.about(kind),
            object: Object::Uia {
                element: UnopenedElement::of::<WorldPlatform>(element),
                runtime_id: RuntimeId(vec![42, 31]),
            },
        };
        self.input(Input::Heard(heard));
    }

    /// An MSAA event of a window's client area, with the foreground window as
    /// it arrived.
    fn msaa(&mut self, kind: EventKind, window: WindowHandle, front: WindowHandle) {
        self.object(kind, (window, -4), front);
    }

    /// An MSAA event of an object of a window.
    fn object(
        &mut self,
        kind: EventKind,
        (window, object): (WindowHandle, i32),
        front: WindowHandle,
    ) {
        self.object_before(kind, (window, object), front_of(front));
    }

    /// An MSAA event of an object of a window, with `front` in front as it
    /// arrived.
    fn object_before(
        &mut self,
        kind: EventKind,
        (window, object): (WindowHandle, i32),
        front: Front,
    ) {
        let mut platform = self.bench.platform(self.now);
        let named = named_window(&mut platform, kind, Some(window));
        let (window, facts) = named.expect("a desktop");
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
            about: self.about(kind),
            object: Object::Msaa(Box::new(msaa)),
        };
        self.input(Input::Heard(heard));
    }

    /// The events told, and the shape of every other effect in order, for
    /// the test to assert.
    #[must_use = "a test asserts every effect"]
    fn told_and(&mut self) -> (Vec<Tell>, Vec<String>) {
        let mut told = Vec::new();
        let mut rest = Vec::new();
        for did in self.bench.did() {
            match did {
                Did::Sent(FromListener::Event(tell)) => told.push(*tell),
                did @ (Did::Sent(_)
                | Did::Started(_)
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
        (told, shape(&rest))
    }

    /// The one event told, beside effects of these shapes.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    fn tell(&mut self, rest: &[&str]) -> Tell {
        let (mut told, others) = self.told_and();
        assert_eq!(others, rest);
        assert_eq!(told.len(), 1, "{told:?}");
        told.remove(0)
    }

    /// The MSAA events told, each by its kind and window, and the shape of
    /// every other effect in order, for the test to assert.
    #[must_use = "a test asserts every effect"]
    fn kinds_and(&mut self) -> (Vec<(EventKind, u64)>, Vec<String>) {
        let (told, rest) = self.told_and();
        let told = told.into_iter().map(|tell| match tell.object {
            Told::Msaa(ids) => (tell.kind, ids.window.0),
            object @ (Told::Element { .. } | Told::Followed { .. } | Told::Node(_)) => {
                panic!("{object:?}")
            }
        });
        (told.collect(), rest)
    }
}

/// What the first event of Notepad's process brings beside its tell: the
/// application's two workers start, the process is told, and the event's
/// calls are given. Its exit is awaited only once Core has it watched.
const FIRST_EVENT: [&str; 4] = [
    "Started(0)",
    "Started(1)",
    "process 8120 created 1",
    "Gave(0, Check)",
];

/// Each effect: an answer by its request's number, an event by its kind
/// and when it was heard, a process by its id and creation, and any other
/// effect as its `Debug` text.
fn shape(did: &[Did]) -> Vec<String> {
    let did = did.iter().map(|did| match did {
        Did::Sent(FromListener::Event(tell)) => format!("event {:?} at {}", tell.kind, tell.at.0),
        Did::Sent(FromListener::Process(key)) => format!("process {}", key_text(*key)),
        Did::Sent(FromListener::ProcessExited(run)) => format!("exited {}", run.pid.0),
        Did::Sent(FromListener::Answer(answer)) => format!("answered {}", answer.number.0),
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
        | Did::Defect(_)) => format!("{did:?}"),
    });
    did.collect()
}

/// A process by its id and its creation, or as unopenable.
fn key_text(key: ProcessKey) -> String {
    match key {
        ProcessKey::Run(run) => format!("{} created {}", run.pid.0, run.created),
        ProcessKey::Unopenable(pid) => format!("{} unopenable", pid.0),
    }
}

fn event(message: FromListener) -> Option<Tell> {
    match message {
        FromListener::Event(tell) => Some(*tell),
        FromListener::Answer(_) | FromListener::Process(_) | FromListener::ProcessExited(_) => None,
    }
}

fn filters(kinds: &[EventKind]) -> Filters {
    Filters {
        kinds: kinds.iter().copied().collect(),
    }
}

/// A request's ending, as the listener writes it.
fn ended(number: RequestNumber, outcome: Outcome<Results>) -> FromListener {
    fixtures::listener(fixtures::ended(number, outcome))
}

fn answer(number: u64, result: ListenerResult) -> Did {
    let outcome = Outcome::Result(result);
    let number = request(number);
    Did::Sent(FromListener::Answer(Answer { number, outcome }))
}

fn filters_set(number: u64) -> Did {
    answer(number, ListenerResult::FiltersSet)
}

fn pong(number: u64) -> Did {
    answer(number, ListenerResult::Pong(VITALS))
}

fn idle(number: u64) -> Did {
    answer(number, ListenerResult::Idle)
}

/// The element an event names.
fn token(tell: &Tell) -> IdRef<Token> {
    match &tell.object {
        Told::Element { token, .. } => token.clone(),
        object @ (Told::Followed { .. } | Told::Node(_) | Told::Msaa(_)) => {
            panic!("{object:?}")
        }
    }
}

fn read(token: &IdRef<Token>) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: Subject::Token(token.clone(), Sealed::fixture()),
        set: Vec::new(),
    }))
}

/// The listener tells Core of Notepad's process, created at `created`.
fn told_process(created: u64) -> Did {
    Did::Sent(FromListener::Process(running(created).key))
}

const VITALS: Vitals = Vitals {
    stalled: false,
    abandoned: 0,
};

/// A `SetFilters` is answered once the start's registration is made, and
/// its filters apply from the step that answers it; one after that is
/// answered at once (`docs/design/protocol.md`, change 4).
#[test]
fn filters_are_set_once_the_desktop_is_registered() {
    let mut served = Served::new(&[]);
    served.set_filters(2, &[EventKind::Alert]);
    assert_eq!(served.bench.did(), []);
    served.work();
    assert_eq!(served.bench.did(), [filters_set(2)]);
    served.set_filters(3, &[EventKind::SystemCaret]);
    assert_eq!(served.bench.did(), [filters_set(3)]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
    served.msaa(EventKind::SystemCaret, NOTEPAD, NOTEPAD);
    assert_eq!(
        shape(&served.bench.did()),
        ["process 8120 created 1", "event SystemCaret at 0"]
    );
}

/// A `Barrier` waits for the start's registration, as for any work left.
#[test]
fn a_barrier_waits_for_the_desktop_registration() {
    let mut served = Served::new(&[]);
    served.barrier(2);
    assert_eq!(served.bench.did(), []);
    served.work();
    assert_eq!(served.bench.did(), [idle(2)]);
}

/// Filters waiting for the registration are applied in the order they came,
/// each answered, and one Core cancelled is neither applied nor answered.
#[test]
fn a_cancelled_set_filters_is_not_applied() {
    let mut served = Served::new(&[]);
    served.set_filters(2, &[EventKind::Alert]);
    served.set_filters(3, &[EventKind::SystemCaret]);
    served.set_filters(4, &[EventKind::Alert]);
    served.cancel(4, CancelReason::Withdrawn);
    assert_eq!(served.bench.did(), []);
    served.work();
    assert_eq!(served.bench.did(), [filters_set(2), filters_set(3)]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
}

/// The start's registration failed: the listener cannot hear, and its step
/// says so, for the shell to end it `StartFailed`. The `SetFilters` waiting
/// is answered by the pipe's end alone.
#[test]
fn a_failed_desktop_registration_fails_the_start() {
    let mut served = Served::new(&[]);
    served.set_filters(2, KINDS);
    let made = served.bench.register(0);
    assert_eq!(made, Some(ListenerAnswer::Registered(Ok(()))));
    assert_eq!(served.bench.did(), []);
    let failed = Err(verbatim_reader_rules_rewrite::platform::CallError::Failed);
    let step = stepping(|| {
        let registered = Input::Registered(failed);
        served.listener.step(registered, Time(0))
    });
    assert_eq!(step.err(), Some(StartFailed));
}

/// Before the first `SetFilters` no event is told but a window's
/// destruction, with the process it names; a watched run's exit is told too
/// (`docs/design/protocol.md`, change 4).
#[test]
fn only_destruction_and_programs_are_told_before_any_filters() {
    let mut served = Served::new(&[]);
    served.work();
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
    served.object(EventKind::Destroy, (NOTEPAD, 0), NOTEPAD);
    assert_eq!(
        shape(&served.bench.did()),
        ["process 8120 created 1", "event Destroy at 0"]
    );
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.input(Input::Exited(RUN));
    assert_eq!(shape(&served.bench.did()), ["exited 8120"]);
}

#[test]
fn an_ignored_process_is_never_told() {
    let mut served = Served::listening(&[PROCESS]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
    served.object(EventKind::Destroy, (NOTEPAD, 0), NOTEPAD);
    assert_eq!(served.bench.did(), []);
    // Its element is released on a worker.
    served.uia(EventKind::UiaFocus);
    assert_eq!(served.bench.did(), [Did::ReleasesOnRegistration(1)]);
}

/// An event of a process not ignored, in a window whose top-level window is
/// an ignored process's, is not told; its process is
/// (`docs/design/protocol.md`, change 5).
#[test]
fn an_event_in_an_ignored_processs_window_is_not_told() {
    let mut served = Served::listening(&[PROCESS]);
    served.process = conhost();
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(shape(&served.bench.did()), ["process 9000 created 1"]);
}

/// The same for a UI Automation event: its element is released by the
/// worker that checked it, never kept for a message not sent.
#[test]
fn an_element_in_an_ignored_processs_window_is_released() {
    let mut served = Served::listening(&[PROCESS]);
    served.process = conhost();
    served.uia(EventKind::UiaFocus);
    assert_eq!(
        shape(&served.bench.did()),
        [
            "Started(0)",
            "Started(1)",
            "process 9000 created 1",
            "Gave(0, Check)"
        ]
    );
    served.work();
    let did = shape(&served.bench.did());
    assert_eq!(did, ["Gave(0, Release(0, 1))"]);
}

/// A watched run that cannot be opened to wait on is watched no more, as
/// an `Unopenable` program is not: its exit is never told, and a later
/// `Watch` of it asks its wait again.
#[test]
fn a_run_that_cannot_be_waited_on_is_watched_no_more() {
    let mut served = Served::listening(&[]);
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.input(Input::Unopenable(RUN));
    served.input(Input::Exited(RUN));
    assert_eq!(served.bench.did(), []);
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
}

#[test]
fn a_process_is_told_before_its_first_event() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    assert_eq!(
        served.bench.did(),
        [
            Did::Started(CHECK),
            Did::Started(READING),
            Did::Sent(FromListener::Process(KEY)),
            Did::Gave(CHECK, Given::Check),
        ]
    );
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.input(Input::Exited(RUN));
    // The reading worker, whose application it was, ends with it.
    assert_eq!(summary(served.bench.did()), ["exited 8120", "Ended(1)"]);
}

/// What was done, with each process and event told named by its pid or kind.
fn summary(did: Vec<Did>) -> Vec<String> {
    let did = did.into_iter().map(|did| match did {
        Did::Sent(FromListener::Process(key)) => format!("told {}", key_text(key)),
        Did::Sent(FromListener::Event(tell)) => format!("told {:?}", tell.kind),
        Did::Sent(FromListener::ProcessExited(run)) => format!("exited {}", run.pid.0),
        Did::Sent(FromListener::Answer(answer)) => format!("answered {}", answer.number.0),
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
        | Did::Defect(_)) => format!("{did:?}"),
    });
    did.collect()
}

/// What a worker numbered `worker` answers a read of the document focused
/// in the world, which reads no property.
fn edit_read(worker: u64) -> String {
    text(&[Done::Read(edit_node_read(worker))])
}

/// The same read, as the node it reads.
fn edit_node_read(worker: u64) -> NodeRead {
    let window = NodeWindow {
        handle: WindowHandle(31),
        top_level: NOTEPAD,
        root_owner: NOTEPAD,
        process: ServedBy::Process(KEY),
        program: ProgramOf::Owner(running(1)),
        thread: verbatim_model::peer::fixtures::thread(8124),
        desktop: false,
    };
    let node = IdRef::sent(
        Id::mint(
            Keeper::Worker(verbatim_model::peer::WorkerId::mint(worker)),
            0,
        ),
        Some(window.clone()),
    );
    let values = PropertyValues::default();
    NodeRead {
        node,
        window,
        values,
    }
}

/// A console's host, whose events name its client's windows.
fn conhost() -> (Pid, Option<Program>) {
    let program = Program {
        key: HOST,
        name: AppName::of("conhost"),
    };
    (Pid(9000), Some(program))
}

const HOST: ProcessKey = ProcessKey::Run(ProcessRun {
    pid: Pid(9000),
    created: 1,
});

/// A console's window names its client as its owner, while its events come
/// from its console host: the client is told before the first window that
/// names it, though it was never an event's process.
#[test]
fn a_windows_owner_is_told_before_the_first_event_that_names_it() {
    let mut served = Served::listening(&[]);
    served.process = conhost();
    // The focused element's window is owned by the world's notepad.
    served.uia(EventKind::UiaFocus);
    served.work();
    assert_eq!(
        summary(served.bench.did()),
        [
            format!("{:?}", Did::Started(CHECK)),
            format!("{:?}", Did::Started(READING)),
            "told 9000 created 1".to_owned(),
            format!("{:?}", Did::Gave(CHECK, Given::Check)),
            "told 8120 created 1".to_owned(),
            "told UiaFocus".to_owned(),
        ]
    );
}

/// The same holds of an answer: an owner the listener holds no record of,
/// here since its record ended at its watch's report, is told before the
/// first answer that names one of its windows.
#[test]
fn a_windows_owner_is_told_before_the_first_answer_that_names_it() {
    let mut served = Served::listening(&[]);
    served.process = conhost();
    served.uia(EventKind::UiaFocus);
    served.work();
    let told = served.tell(&[
        "Started(0)",
        "Started(1)",
        "process 9000 created 1",
        "Gave(0, Check)",
        "process 8120 created 1",
    ]);
    served.watch(&[RUN]);
    served.input(Input::Exited(RUN));
    assert_eq!(
        shape(&served.bench.did()),
        [
            "Awaits(ProcessRun { pid: Pid(8120), created: 1 })",
            "exited 8120"
        ]
    );
    served.send(3, vec![read(&token(&told))]);
    served.work();
    assert_eq!(
        summary(served.bench.did()),
        [
            format!("{:?}", Did::Gave(READING, Given::Steps(3))),
            "told 8120 created 1".to_owned(),
            "answered 3".to_owned(),
        ]
    );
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
        let mut served = Served::listening(&[]);
        served.process = (PROCESS, Some(running(created)));
        served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
        served.process = conhost();
        assert_eq!(
            summary(served.bench.did()),
            [
                format!("told 8120 created {created}"),
                "told Alert".to_owned()
            ],
            "{created}"
        );
        served.uia(EventKind::UiaFocus);
        served.work();
        let mut told = vec![
            format!("{:?}", Did::Started(CHECK)),
            format!("{:?}", Did::Started(READING)),
            "told 9000 created 1".to_owned(),
            format!("{:?}", Did::Gave(CHECK, Given::Check)),
        ];
        if replaces {
            told.push("told 8120 created 1".to_owned());
        }
        told.push("told UiaFocus".to_owned());
        assert_eq!(summary(served.bench.did()), told, "{created}");
    }
}

#[test]
fn a_focus_event_is_told_with_its_element_and_what_nvdas_handler_reads() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let told = served.tell(&FIRST_EVENT);
    let first = token(&told);
    let TellWindow::Found(facts) = &told.window else {
        panic!("{told:?}");
    };
    assert_eq!(facts.window.handle, WindowHandle(31));
    // Its element is kept in the window its check found it in.
    let window = IdRef::<Token>::sent(first.id(), Some(edit_node_read(0).window));
    assert_eq!(format!("{first:?}"), format!("{window:?}"));
    assert_eq!(told.cached.0, Vec::new());
    let checked = told.checked.expect("its calls");
    let probe = Probe {
        window: WindowHandle(31),
        thread: 8124,
        answer: ProviderAnswer::Provider,
        began_us: 0,
    };
    assert_eq!(checked.probe, Some(probe));
    assert_eq!(checked.keyboard_focus, Some(Answered::Answered(true)));
    assert_eq!(checked.kept.of(&first), None);

    // The next one reads the kept element's focus too, and takes the probe.
    served.now = 500_000;
    served.uia(EventKind::UiaFocus);
    served.work();
    let next = served.tell(&["Gave(0, Check)"]);
    let checked = next.checked.expect("its calls");
    assert_eq!(checked.probe, Some(probe));
    assert_eq!(checked.kept.of(&first), Some(Answered::Answered(true)));

    // Core reads an element it was told, on the application's own worker.
    served.send(2, vec![read(&first)]);
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(2))]);
    served.work();
    let done = served.bench.result(2);
    assert_eq!(text(&done), edit_read(READING));
    served.bench.no_misses();
}

#[test]
fn a_probe_of_one_window_decides_no_others() {
    let mut served = Served::listening(&[]);
    let mut platform = served.bench.platform(0);
    let pane = platform.window_element(WindowHandle(34), &[uia::NATIVE_WINDOW]);
    served.uia_of(EventKind::UiaFocus, pane.expect("a pane"));
    served.work();
    served.uia(EventKind::UiaFocus);
    served.work();
    let (told, rest) = served.told_and();
    assert_eq!(
        rest,
        [
            "Started(0)",
            "Started(1)",
            "process 8120 created 1",
            "Gave(0, Check)",
            "Gave(0, Check)"
        ]
    );
    let probed = told.into_iter().map(|tell| {
        let probe = tell.checked.and_then(|checked| checked.probe);
        probe.map(|probe| probe.window.0)
    });
    assert_eq!(probed.collect::<Vec<_>>(), [Some(34), Some(31)]);
}

#[test]
fn an_event_of_a_process_that_has_ended_is_not_told_as_the_next_ones() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.process.1 = Some(running(2));
    served.now = 100;
    served.uia(EventKind::UiaFocus);
    served.work();
    // The first process is told, then the next one's start, which replaces
    // it with no exit, since only a wait tells one; the one event told comes
    // after them, the next process's, heard at 100.
    assert_eq!(
        shape(&served.bench.did()),
        [
            "Started(0)",
            "Started(1)",
            "process 8120 created 1",
            "Gave(0, Check)",
            "Started(2)",
            "Started(3)",
            "process 8120 created 2",
            "Ended(1)",
            "Gave(2, Check)",
            "Gave(0, Release(0, 1))",
            "event UiaFocus at 100",
            "Ended(0)"
        ]
    );
}

#[test]
fn a_focus_event_answers_for_each_kept_element_with_its_runtime_id() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    let mut platform = served.bench.platform(0);
    let pane = platform.window_element(WindowHandle(34), &[uia::NATIVE_WINDOW]);
    served.uia_of(EventKind::UiaElementSelected, pane.expect("a pane"));
    served.work();
    served.uia(EventKind::UiaFocus);
    served.work();
    let (told, rest) = served.told_and();
    assert_eq!(
        rest,
        [
            "Started(0)",
            "Started(1)",
            "process 8120 created 1",
            "Gave(0, Check)",
            "Gave(0, Check)",
            "Gave(0, Check)"
        ]
    );
    let [focused, selected, last] = told.as_slice() else {
        panic!("{told:?}");
    };
    let kept = &last.checked.as_ref().expect("its calls").kept;
    assert_eq!(kept.of(&token(focused)), Some(Answered::Answered(true)));
    assert_eq!(kept.of(&token(selected)), Some(Answered::Answered(false)));
    assert_eq!(kept.of(&token(last)), None);
}

#[test]
fn elements_are_released_once_core_names_them_no_more() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    // Its messages were the filters' answer, the process and the event.
    let ack = served.bench.hold(2, &[]);
    served.input(Input::Core(ack));
    assert_eq!(served.bench.did(), []);
    let ack = served.bench.hold(3, &[token.id()]);
    served.input(Input::Core(ack));
    assert_eq!(served.bench.did(), []);
    let ack = served.bench.hold(3, &[]);
    served.input(Input::Core(ack));
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Release(0, 1))]
    );
}

#[test]
fn a_foreground_stop_loses_no_element_the_root_keeps() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    served.send(2, vec![read(&token)]);
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(2))]);
    let late = served.bench.run(0).expect("a job");
    served.cancel(2, CancelReason::ForegroundStop);
    assert_eq!(
        served.bench.did(),
        [Did::Started(NEXT), Did::Abandoned(READING)]
    );
    served.send(3, vec![read(&token)]);
    assert_eq!(served.bench.did(), [Did::Gave(NEXT, Given::Steps(3))]);
    served.work();
    let done = served.bench.result(3);
    assert_eq!(text(&done), edit_read(NEXT));
    served.input(Input::Completed(late.0, late.1));
    assert_eq!(
        served.bench.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
}

#[test]
fn a_request_ends_when_its_process_does() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    served.send(2, vec![read(&token)]);
    let late = served.bench.run(0).expect("a job");
    served.watch(&[RUN]);
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Steps(2)), Did::Awaits(RUN)]
    );
    served.input(Input::Exited(RUN));
    // The request is answered not there, and the busy worker releases its
    // element, and what it read, and ends once its call returns.
    let did = served.bench.did();
    assert_eq!(
        text(&did[0]),
        text(&Did::Sent(ended(request(2), Outcome::NotThere)))
    );
    assert_eq!(summary(did), ["answered 2", "exited 8120", "Ended(0)"]);
    served.input(Input::Completed(late.0, late.1));
    served.work();
    assert_eq!(
        served.bench.did(),
        [
            Did::Gave(READING, Given::Release(0, 1)),
            Did::Gave(READING, Given::Release(1, 0)),
            Did::Ended(READING)
        ]
    );
}

#[test]
fn msaa_events_wait_for_their_foreground() {
    let mut served = Served::listening(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.msaa(EventKind::MsaaFocus, TERMINAL, NOTEPAD);
    served.barrier(2);
    served.ping(3);
    let process = [told_process(1), pong(3)];
    assert_eq!(served.bench.did(), process);
    assert_eq!(served.listener.next_due(), Some(Time(FOREGROUND_HOLD_US)));
    served.msaa(EventKind::Alert, TERMINAL, TERMINAL);
    let did = served.bench.did();
    let [Did::Sent(one), Did::Sent(two), Did::Sent(three), last] = did.as_slice() else {
        panic!("{did:?}");
    };
    let kinds = [one, two, three].map(|message| match message {
        FromListener::Event(tell) => tell.kind,
        message @ (FromListener::Answer(_)
        | FromListener::Process(_)
        | FromListener::ProcessExited(_)) => panic!("{message:?}"),
    });
    assert_eq!(
        kinds,
        [
            EventKind::Foreground,
            EventKind::MsaaFocus,
            EventKind::Alert
        ]
    );
    assert_eq!(*last, idle(2));
    assert_eq!(served.listener.next_due(), None);
}

#[test]
fn a_barrier_waits_for_a_registration_and_a_check_and_a_ping_for_nothing() {
    let mut served = Served::new(&[]);
    served.set_filters(FILTERS, KINDS);
    assert_eq!(served.bench.did(), []);
    let both = |served: &mut Served, number| {
        served.barrier(number);
        served.ping(number + 1);
        let ping = pong(number + 1);
        assert_eq!(served.bench.did(), [ping]);
        served.work();
    };
    both(&mut served, 2);
    assert_eq!(served.bench.did(), [filters_set(FILTERS), idle(2)]);
    served.uia(EventKind::UiaFocus);
    let checks = [
        Did::Started(CHECK),
        Did::Started(READING),
        told_process(1),
        Did::Gave(CHECK, Given::Check),
    ];
    assert_eq!(served.bench.did(), checks);
    both(&mut served, 4);
    let did = served.bench.did();
    assert_eq!(did.get(1), Some(&idle(4)));
    assert_eq!(summary(did), ["told UiaFocus", "answered 4"]);
}

#[test]
fn a_barrier_waits_for_no_call_core_has_cancelled() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    for (number, reason) in [
        (2, CancelReason::Withdrawn),
        (4, CancelReason::ForegroundStop),
    ] {
        served.send(number, vec![read(&token)]);
        let (worker, late) = served.bench.run(0).expect("a read");
        assert_eq!(
            served.bench.did(),
            [Did::Gave(READING, Given::Steps(number))]
        );
        served.barrier(number + 1);
        assert_eq!(served.bench.did(), []);
        served.cancel(number, reason);
        // A foreground stop also starts the worker that replaces the one
        // stopped, and abandons that one.
        let stopped = [Did::Started(NEXT), Did::Abandoned(READING)];
        let stopped = (reason == CancelReason::ForegroundStop).then_some(stopped);
        let barrier = idle(number + 1);
        let did: Vec<_> = stopped.into_iter().flatten().chain([barrier]).collect();
        assert_eq!(served.bench.did(), did);
        served.input(Input::Completed(worker, late));
        served.work();
        // The late answer of a worker still in use frees what it read; one
        // abandoned ends.
        let late = if reason == CancelReason::Withdrawn {
            vec![Did::Gave(READING, Given::Release(1, 0))]
        } else {
            vec![
                Did::Ended(READING),
                Did::Logged("an abandoned worker's answer"),
            ]
        };
        assert_eq!(served.bench.did(), late, "{reason:?}");
    }
}

#[test]
fn a_foreground_that_never_comes_is_told_after_its_wait() {
    let mut served = Served::listening(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.now = FOREGROUND_HOLD_US - 1;
    served.input(Input::Due(front_of(NOTEPAD)));
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, Vec::new());
    assert_eq!(rest, ["process 8120 created 1"]);
    served.now = FOREGROUND_HOLD_US;
    served.input(Input::Due(front_of(NOTEPAD)));
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, [(EventKind::Foreground, 40)]);
    assert_eq!(rest, [""; 0]);
}

/// How each event told stands to the window in front, and its root owner to
/// it, by the window in front as it was told, beside effects of these
/// shapes.
#[track_caller]
#[must_use = "a test asserts every effect"]
fn judged(served: &mut Served, others: &[&str]) -> Vec<(Option<WindowHandle>, Relation, Relation)> {
    let (told, rest) = served.told_and();
    assert_eq!(rest, others);
    let told = told.into_iter().map(|tell| match tell.window {
        TellWindow::Found(facts) => {
            let relations = (facts.window_to_foreground, facts.root_owner_to_foreground);
            (facts.foreground, relations.0, relations.1)
        }
        window @ (TellWindow::NoWindow | TellWindow::Failed) => {
            panic!("{window:?}")
        }
    });
    told.collect()
}

#[test]
fn a_held_event_is_told_with_what_is_in_front_as_it_is_released() {
    let in_terminal = (Some(TERMINAL), Relation::Equal, Relation::Equal);
    for by_event in [true, false] {
        let mut served = Served::listening(&[]);
        served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
        served.msaa(EventKind::MsaaFocus, TERMINAL, NOTEPAD);
        // Notepad's process is told as the first event names it.
        let process = ["process 8120 created 1"];
        assert_eq!(judged(&mut served, &process), []);
        if by_event {
            served.msaa(EventKind::Alert, TERMINAL, TERMINAL);
            assert_eq!(judged(&mut served, &[]), [in_terminal; 3]);
        } else {
            served.now = FOREGROUND_HOLD_US;
            served.input(Input::Due(front_of(TERMINAL)));
            assert_eq!(judged(&mut served, &[]), [in_terminal; 2]);
        }
    }
}

/// Nothing but an event or the timer says what is in front.
#[test]
fn no_other_input_ends_a_hold_by_time() {
    let mut served = Served::listening(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.now = FOREGROUND_HOLD_US;
    served.ping(2);
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, Vec::new());
    assert_eq!(rest, ["process 8120 created 1", "answered 2"]);
}

/// The document's root is the window in front, and a pop-up's owner is not
/// under the pop-up.
#[test]
fn a_window_is_under_the_one_in_front_that_is_its_root() {
    let bench = Bench::new(WORLD).expect("the world loads");
    let TellWindow::Found(mut facts) = acceptance(&mut bench.platform(0), WindowHandle(31)) else {
        panic!("the window is there");
    };
    let relations = |facts: &WindowFacts| {
        let to_front = (facts.window_to_foreground, facts.root_owner_to_foreground);
        (to_front.0, to_front.1, facts.window_to_active)
    };
    let (equal, under, outside) = (Relation::Equal, Relation::Under, Relation::Outside);
    assert_eq!(relations(&facts), (under, equal, under));
    facts.root_owner.handle = TERMINAL;
    front_of(NOTEPAD).judge(&mut facts);
    assert_eq!(relations(&facts), (under, outside, under));
    front_of(TERMINAL).judge(&mut facts);
    assert_eq!(relations(&facts), (outside, equal, outside));
    assert!(facts.root_owner_is_foregrounds);
    // With nothing in front, no window stands to it, as none does to
    // NVDA's 0 (`eventHandler.py` 537 and 544 to 553).
    NOTHING_IN_FRONT.judge(&mut facts);
    assert_eq!(relations(&facts), (outside, outside, outside));
    assert!(!facts.root_owner_is_foregrounds);
}

/// With nothing in front, a foreground event waits for its window, as NVDA
/// defers while `getForegroundWindow` gives 0, which is not the window
/// (`IAccessibleHandler/internalWinEventHandler.py` 234 to 240).
#[test]
fn a_foreground_waits_while_nothing_is_in_front() {
    let mut served = Served::listening(&[]);
    served.object_before(EventKind::Foreground, (TERMINAL, -4), NOTHING_IN_FRONT);
    served.now = FOREGROUND_HOLD_US - 1;
    served.input(Input::Due(NOTHING_IN_FRONT));
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, Vec::new());
    assert_eq!(rest, ["process 8120 created 1"]);
    served.now = FOREGROUND_HOLD_US;
    served.input(Input::Due(NOTHING_IN_FRONT));
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, [(EventKind::Foreground, 40)]);
    assert_eq!(rest, [""; 0]);
}

/// With nothing in front, a window's own show is of no window in front: no
/// window Windows names is the missing one.
#[test]
fn a_windows_own_show_is_not_told_with_nothing_in_front() {
    let mut served = Served::listening(&[]);
    served.object_before(EventKind::Show, (NOTEPAD, 0), NOTHING_IN_FRONT);
    assert_eq!(served.bench.did(), []);
}

/// The first one's check runs as the second arrives.
#[test]
fn a_repeated_focus_sees_the_element_of_the_one_before() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.uia(EventKind::UiaFocus);
    served.work();
    let (told, rest) = served.told_and();
    assert_eq!(
        rest,
        [
            "Started(0)",
            "Started(1)",
            "process 8120 created 1",
            "Gave(0, Check)",
            "Gave(0, Check)"
        ]
    );
    let [first, second] = told.as_slice() else {
        panic!("{told:?}");
    };
    let kept = &second.checked.as_ref().expect("its calls").kept;
    assert_eq!(kept.of(&token(first)), Some(Answered::Answered(true)));
}

#[test]
fn it_reads_only_what_it_heard() {
    let mut served = Served::listening(&[]);
    let focus = Op::Read(BatchStep::boxed(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: Vec::new(),
    }));
    served.send(2, vec![focus]);
    let refused = Outcome::Refused;
    assert_eq!(served.bench.did(), [Did::Sent(ended(request(2), refused))]);
}

/// Core takes both answers alike
/// (`an_old_generations_id_is_sent_as_one_that_names_nothing`).
#[test]
fn what_another_reader_keeps_is_not_there_alone_or_beside_its_own() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let own = token(&served.tell(&FIRST_EVENT));
    let other = IdRef::sent(Id::mint(Keeper::Elsewhere, 0), None);
    served.send(2, vec![read(&other)]);
    let not_there = ended(request(2), Outcome::NotThere);
    assert_eq!(served.bench.did(), [Did::Sent(not_there)]);
    served.send(3, vec![read(&other), read(&own)]);
    served.work();
    let (mut sent, rest) = served.bench.sent_and();
    assert_eq!(shape(&rest), ["Gave(1, Steps(3))"]);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let sent = sent.remove(0);
    let FromListener::Answer(Answer {
        number,
        outcome: Outcome::Result(ListenerResult::Steps(results)),
    }) = sent
    else {
        panic!("{sent:?}");
    };
    assert_eq!(number, request(3));
    let expected = [
        StepOutcome::NotThere(Missing::Id),
        StepOutcome::Done(Done::Read(edit_node_read(READING))),
    ];
    assert_eq!(text(&results.steps), text(&expected));
}

const fn gone() -> FromListener {
    FromListener::ProcessExited(RUN)
}

/// The messages sent, none an answer, and the shape of every other effect,
/// for the test to assert.
#[must_use = "a test asserts every effect"]
fn items(served: &mut Served) -> (Vec<FromListener>, Vec<String>) {
    let (sent, rest) = served.bench.sent_and();
    let answer = sent
        .iter()
        .find(|sent| matches!(sent, FromListener::Answer(_)));
    assert!(answer.is_none(), "{answer:?}");
    (sent, shape(&rest))
}

#[test]
fn nothing_of_a_process_is_told_after_its_exit() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.msaa(EventKind::MsaaFocus, TERMINAL, NOTEPAD);
    let checks = [
        Did::Started(CHECK),
        Did::Started(READING),
        told_process(1),
        Did::Gave(CHECK, Given::Check),
    ];
    assert_eq!(served.bench.did(), checks);
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.input(Input::Exited(RUN));
    let (items, rest) = items(&mut served);
    assert_eq!(text(&items), text(&[gone()]));
    assert_eq!(rest, ["Ended(1)"]);
    // Its check was running, and its element is released where it ran.
    served.now = FOREGROUND_HOLD_US;
    served.work();
    assert_eq!(
        served.bench.did(),
        [Did::Gave(CHECK, Given::Release(0, 1)), Did::Ended(CHECK)]
    );
    // An event that arrives as it has ended makes it no application again.
    served.process.1 = None;
    served.uia(EventKind::UiaFocus);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), [Did::ReleasesOnRegistration(1)]);
}

#[test]
fn an_element_belongs_to_the_process_its_event_came_from() {
    // Its window is another process's, as a web view's host's is.
    let mut served = Served::listening(&[]);
    let web = ProcessRun {
        pid: Pid(7000),
        created: 1,
    };
    let program = Program {
        key: ProcessKey::Run(web),
        name: AppName::of("webview"),
    };
    served.process = (web.pid, Some(program));
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&[
        "Started(0)",
        "Started(1)",
        "process 7000 created 1",
        "Gave(0, Check)",
        "process 8120 created 1",
    ]));
    served.send(2, vec![read(&token)]);
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(2))]);
    served.work();
    let done = served.bench.result(2);
    let [Done::Read(read)] = done.as_slice() else {
        panic!("{done:?}");
    };
    served.watch(&[web]);
    assert_eq!(served.bench.did(), [Did::Awaits(web)]);
    served.input(Input::Exited(web));
    let exited = FromListener::ProcessExited(web);
    let ended = [
        Did::Sent(exited),
        Did::Ended(CHECK),
        Did::Gave(READING, Given::Release(1, 0)),
    ];
    assert_eq!(served.bench.did(), ended);
    let lost = [(read.node.id(), true), (token.id(), true)];
    assert_eq!(served.listener.dump().ids, lost);
}

/// Core has a new listener watch the runs it holds: one that has gone is
/// told exited as its watch opens, once, and a second watch of a run does
/// nothing.
#[test]
fn a_watched_run_that_has_gone_is_told_exited_once() {
    let mut served = Served::listening(&[]);
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), []);
    // It had gone before the listener started.
    served.input(Input::Exited(RUN));
    let (items, rest) = items(&mut served);
    assert_eq!(text(&items), text(&[gone()]));
    assert_eq!(rest, [""; 0]);
    served.input(Input::Exited(RUN));
    assert_eq!(served.bench.did(), []);
}

/// A listener restarts and the old program's id is reused
/// (`docs/design/protocol.md`, sequence 16): the new run is told and
/// recorded, and Core's watch of the old run tells only its exit, leaving the
/// new run's record and its events.
#[test]
fn a_watch_of_a_run_whose_id_is_reused_tells_its_exit_and_keeps_the_new_run() {
    let mut served = Served::listening(&[]);
    served.process = (PROCESS, Some(running(2)));
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(
        summary(served.bench.did()),
        ["told 8120 created 2", "told Alert"]
    );
    // Core holds the old run: its id names a later process.
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.input(Input::Exited(RUN));
    assert_eq!(summary(served.bench.did()), ["exited 8120"]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(summary(served.bench.did()), ["told Alert"]);
}

/// A read of a later run of an id replaces its record and is told, with no
/// exit: the run it replaces is told exited by its own wait alone, which
/// leaves the new record (`docs/design/protocol.md`, change 4).
#[test]
fn a_process_with_a_reused_id_replaces_the_one_before_whose_wait_tells_its_exit() {
    let mut served = Served::listening(&[]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    served.watch(&[RUN]);
    assert_eq!(
        summary(served.bench.did()),
        [
            "told 8120 created 1",
            "told Alert",
            "Awaits(ProcessRun { pid: Pid(8120), created: 1 })"
        ]
    );
    served.process.1 = Some(running(2));
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(
        summary(served.bench.did()),
        ["told 8120 created 2", "told Alert"]
    );
    // An event read of the old run, which has exited, is dropped.
    served.process.1 = Some(running(1));
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
    // The old one's exit, told by its wait, is not the new one's.
    served.input(Input::Exited(RUN));
    assert_eq!(summary(served.bench.did()), ["exited 8120"]);
    served.process.1 = Some(running(2));
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(summary(served.bench.did()), ["told Alert"]);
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
    let mut served = Served::listening(&[]);
    served.process = (PROCESS, Some(unopenable.clone()));
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(
        summary(served.bench.did()),
        ["told 8120 unopenable", "told Alert"]
    );
    served.process = (PROCESS, Some(running(2)));
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(
        summary(served.bench.did()),
        ["told 8120 created 2", "told Alert"]
    );
    // A failed read cannot show the opened run to have exited.
    served.process = (PROCESS, Some(unopenable));
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    let (told, rest) = served.told_and();
    assert_eq!(rest, [""; 0]);
    assert_eq!(
        told.iter().map(|tell| tell.process).collect::<Vec<_>>(),
        [running(2).key]
    );
}

#[test]
fn a_popups_end_is_told_once_its_window_has_gone() {
    let mut served = Served::listening(&[]);
    let gone = WindowHandle(999);
    served.msaa(EventKind::PopupEnd, gone, NOTEPAD);
    // Of the desktop, as NVDA takes it.
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, [(EventKind::PopupEnd, 10)]);
    assert_eq!(rest, ["process 8120 created 1"]);
    served.msaa(EventKind::Alert, gone, NOTEPAD);
    assert_eq!(served.bench.did(), []);
}

#[test]
fn a_windows_own_show_is_told_of_the_one_in_front() {
    let mut served = Served::listening(&[]);
    served.object(EventKind::Show, (TERMINAL, 0), NOTEPAD);
    assert_eq!(served.bench.did(), []);
    served.object(EventKind::Show, (NOTEPAD, 0), NOTEPAD);
    let ids = MsaaIds {
        window: NOTEPAD,
        object: -4,
        child: 0,
    };
    let told = served.tell(&["process 8120 created 1"]);
    assert_eq!(text(&told.object), text(&Told::Msaa(ids)));
    served.object(EventKind::Show, (TERMINAL, -2), NOTEPAD);
    assert_eq!(served.bench.did(), []);
}

#[test]
fn an_event_replaces_one_whose_calls_wait() {
    let mut served = Served::listening(&[]);
    for _ in 0..4 {
        served.uia(EventKind::UiaElementSelected);
    }
    served.uia(EventKind::UiaFocus);
    served.uia(EventKind::UiaFocus);
    let checks = [
        Did::Started(CHECK),
        Did::Started(READING),
        told_process(1),
        Did::Gave(CHECK, Given::Check),
    ];
    assert_eq!(served.bench.did(), checks);
    served.work();
    let (told, rest) = served.told_and();
    assert_eq!(
        rest,
        [
            "Gave(0, Release(0, 1))",
            "Gave(0, Release(0, 1))",
            "Gave(0, Check)",
            "Gave(0, Check)",
            "Gave(0, Check)"
        ]
    );
    let kinds: Vec<_> = told.into_iter().map(|tell| tell.kind).collect();
    let selected = EventKind::UiaElementSelected;
    let focus = EventKind::UiaFocus;
    assert_eq!(kinds, [selected, selected, focus, focus]);
}

#[test]
fn a_hung_windows_event_is_dropped_and_reported() {
    let mut served = Served::listening(&[]);
    let mut platform = served.bench.platform(0);
    let TellWindow::Found(facts) = acceptance(&mut platform, NOTEPAD) else {
        panic!("the window is there");
    };
    let element = platform.focused(&[]).expect("a focus");
    let heard = Heard {
        about: About {
            hung: Some(facts.clone()),
            ..served.about(EventKind::UiaFocus)
        },
        object: Object::Uia {
            element: UnopenedElement::of::<WorldPlatform>(element),
            runtime_id: RuntimeId(vec![42, 31]),
        },
    };
    served.input(Input::Heard(heard));
    let did = served.bench.did();
    let released = Did::ReleasesOnRegistration(1);
    assert_eq!(did.first(), Some(&released));
    let told = did.into_iter().filter_map(|did| match did {
        Did::Sent(answer) => event(answer),
        Did::Started(_)
        | Did::Gave(..)
        | Did::Ended(_)
        | Did::Abandoned(_)
        | Did::Awaits(_)
        | Did::RegistersDesktop
        | Did::Registers(_)
        | Did::Unregisters(_)
        | Did::ReleasesOnRegistration(_)
        | Did::Logged(_)
        | Did::Defect(_) => None,
    });
    let told: Vec<_> = told.collect();
    let [report] = told.as_slice() else {
        panic!("{told:?}");
    };
    assert_eq!(report.kind, EventKind::HungWindow);
    assert_eq!(report.window, TellWindow::Found(facts));
}

#[test]
fn two_workers_of_an_application_are_abandoned_at_most() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    for number in 2..5 {
        served.send(number, vec![read(&token)]);
        served.cancel(number, CancelReason::ForegroundStop);
    }
    served.send(5, vec![read(&token)]);
    assert_eq!(
        served.bench.did(),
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
}

/// The second half of uia-bugs' "A new connection fails while another
/// process's remote operation is queued": only an application's outpost
/// connects to it anew, so the listener's walk up from an element it heard
/// makes no `ElementFromHandle`.
#[test]
fn the_focus_walk_from_a_token_makes_no_new_connection() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    let before = served.bench.connections();
    let walk = Ancestors {
        subject: Subject::Token(token, Sealed::fixture()),
        until: Vec::new(),
        depth: 20,
        include_subject: true,
        verdicts: Vec::new(),
        set: vec![PropertyId::Name],
    };
    served.send(2, vec![walk.into()]);
    served.work();
    // It runs on the application's reading worker.
    let (done, rest) = served.bench.result_and(2);
    assert_eq!(rest, [Did::Gave(READING, Given::Steps(2))]);
    let [Done::Ancestors(walked)] = done.as_slice() else {
        panic!("{done:?}");
    };
    // The document, then Notepad's window, which the walk reached through
    // UI Automation from the element it heard.
    let windows = walked.ancestors.iter().map(|read| read.window.handle.0);
    assert_eq!(windows.collect::<Vec<_>>(), [31, 30]);
    assert_eq!(walked.end, WalkEnd::Top);
    assert_eq!(served.bench.connections(), before);
}

/// A `Barrier` Core cancelled while a read runs is never answered; the read
/// still is.
#[test]
fn a_cancelled_barrier_is_never_answered() {
    let mut served = Served::listening(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    served.send(3, vec![read(&token)]);
    served.barrier(4);
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(3))]);
    served.cancel(4, CancelReason::Withdrawn);
    assert_eq!(served.bench.did(), []);
    served.work();
    assert_eq!(shape(&served.bench.did()), ["answered 3"]);
}

/// The rig's own check: an effect never taken fails the test at its end.
/// One taken and discarded is refused when the test is built, since the
/// bench's `did` must be used.
#[test]
#[should_panic(
    expected = "effects never taken: [Sent(Answer(Answer { number: RequestNumber(10), outcome: Result(FiltersSet) }))]"
)]
fn an_effect_never_taken_fails_the_test() {
    let mut served = Served::new(&[]);
    served.set_filters(FILTERS, KINDS);
    served.work();
}

/// A kept element bound to a name and dropped before the message that tells
/// it is sent strays, as an element dropped on its way does, and the world
/// fails the step that dropped it.
#[test]
#[should_panic(expected = "unopened elements were dropped on their way")]
fn a_kept_element_dropped_untold_fails_its_step() {
    let bench = Bench::new(WORLD).expect("the world loads");
    let mut platform = bench.platform(0);
    let element = platform.focused(&[uia::NATIVE_WINDOW]).expect("a focus");
    let mut reader = Reader::<Element, FromListener>::default();
    let slot = reader.crew.open();
    stepping(|| {
        let lent = Lent {
            element: UnopenedElement::of::<WorldPlatform>(element),
            window: fixtures::window(1),
        };
        let kept = reader.ids.keep(slot, lent, RuntimeId(vec![42, 31]));
        drop(kept);
    });
}
