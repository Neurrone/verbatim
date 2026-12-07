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

use verbatim_model::request::ProviderAnswer;

use std::num::NonZeroU32;

use verbatim_listener_logic_rewrite::{FOREGROUND_HOLD_US, Input, Listener};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::batch::{
    Ancestors, Barrier, BatchStep, Done, Filters, Follow, Followed, Missing, NodeRead, Op, Ping,
    Read, StepOutcome, Subject, Vitals, WalkEnd,
};
use verbatim_model::peer::fixtures::{ended, request, result, text};
use verbatim_model::peer::{
    Answer, AppName, CancelReason, EndReason, Id, IdRef, Item, ItemSeq, Keeper, NodeWindow,
    NonEmpty, Outcome, Part, ProcessKey, ProcessRun, Program, ProgramOf, Refusal, ServedBy, Tell,
    Time, ToPeer, Token, Told,
};
use verbatim_model::property::{PropertyId, PropertyValues, RuntimeId};
use verbatim_model::request::{FollowGroup, MsaaIds, Probe};
use verbatim_model::tell::{AcceptanceFacts, Payload, Read as Answered, Relation, TellWindow};
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Given, step};
use verbatim_reader_rules_rewrite::event::{
    About, Front, Heard, Msaa, Object, acceptance, named_window,
};
use verbatim_reader_rules_rewrite::platform::{Platform, Transit};
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_reader_rules_rewrite::worker::Outcome as Worked;
use verbatim_reader_rules_rewrite::world::{Element, stepping};

const WORLD: &str = include_str!("../../verbatim-reader-rules-rewrite/tests/worlds/readers.jsonl");

/// The worker that registers, then the first application's.
const REGISTERING: u64 = 0;
const CHECK: u64 = 1;
const READING: u64 = 2;
/// The first to replace one.
const NEXT: u64 = 3;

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

/// A top-level window in front, with no owner.
const fn front_of(window: WindowHandle) -> Front {
    Front {
        window,
        root_owner: window,
        active: window,
    }
}

impl Served {
    fn new() -> Self {
        let mut served = Self {
            listener: Listener::default(),
            bench: Bench::new(WORLD).expect("the world loads"),
            now: 0,
            process: (PROCESS, Some(running(1))),
        };
        served.input(Input::Due(front_of(NOTEPAD)));
        assert_eq!(served.bench.did(), [Did::Started(REGISTERING)]);
        served
    }

    /// One that follows the desktop as request 10.
    fn following(ignored: &[Pid]) -> Self {
        let mut served = Self::new();
        served.send(10, vec![follow(KINDS, ignored)]);
        served.work();
        assert_eq!(
            served.bench.did(),
            [Did::Gave(REGISTERING, Given::Register(10))]
        );
        served
    }

    fn input(&mut self, input: Input<Element>) {
        let effects = stepping(|| self.listener.step(input, Time(self.now)));
        self.bench.take(effects);
    }

    fn work(&mut self) {
        while let Some((worker, outcome)) = self.bench.run(self.now) {
            self.input(Input::Completed(worker, outcome));
        }
    }

    fn send(&mut self, number: u64, steps: Vec<BatchStep>) {
        let batch = self.bench.batch(number, steps);
        self.input(Input::Core(batch));
    }

    /// Core has it watch `runs`.
    fn watch(&mut self, runs: &[ProcessRun]) {
        let runs = NonEmpty::new(runs.to_vec()).expect("a run");
        self.input(Input::Core(ToPeer::Watch(runs)));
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
            thread: NonZeroU32::new(8124),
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
                element: Transit::of(element),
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
            front: front_of(front),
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
                Did::Sent(Answer {
                    part:
                        Part::Item {
                            item: Item::Event(tell),
                            ..
                        },
                    ..
                }) => told.push(*tell),
                did => rest.push(did),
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
            object => panic!("{object:?}"),
        });
        (told.collect(), rest)
    }
}

/// What the first event of Notepad's process brings beside its tell: the
/// application's two workers start, the process is told, and the event's
/// calls are given. Its exit is awaited only once Core has it watched.
const FIRST_EVENT: [&str; 4] = [
    "Started(1)",
    "Started(2)",
    "sent 10 process 8120 created 1",
    "Gave(1, Check)",
];

/// Each effect: a message by its request's number and what it is, an
/// event by its kind and when it was heard, a process by its id and
/// creation, and any other effect as its `Debug` text.
fn shape(did: &[Did]) -> Vec<String> {
    let did = did.iter().map(|did| match did {
        Did::Sent(answer) => {
            let part = match &answer.part {
                Part::Item {
                    item: Item::Event(tell),
                    ..
                } => format!("event {:?} at {}", tell.kind, tell.at.0),
                Part::Item {
                    item: Item::Process(key),
                    ..
                } => format!("process {}", key_text(*key)),
                Part::Item {
                    item: Item::ProcessExited(run),
                    ..
                } => format!("exited {}", run.pid.0),
                Part::Item { .. } => "item".to_owned(),
                Part::Final(_) => "final".to_owned(),
            };
            format!("sent {} {part}", answer.number.0)
        }
        did => format!("{did:?}"),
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

fn event(answer: Answer) -> Option<Tell> {
    match answer.part {
        Part::Item {
            item: Item::Event(tell),
            ..
        } => Some(*tell),
        _ => None,
    }
}

fn filters(kinds: &[EventKind], ignored: &[Pid]) -> Filters {
    Filters {
        kinds: kinds.iter().copied().collect(),
        ignored: ignored.iter().copied().collect(),
    }
}

fn follow(kinds: &[EventKind], ignored: &[Pid]) -> BatchStep {
    let of = Followed::Desktop {
        filters: filters(kinds, ignored),
    };
    step(Op::Follow(Box::new(Follow { of })))
}

/// Changes the kinds of event followed.
fn change(kinds: &[EventKind]) -> BatchStep {
    let of = Followed::Filters(filters(kinds, &[]));
    step(Op::Follow(Box::new(Follow { of })))
}

/// The element an event names.
fn token(tell: &Tell) -> IdRef<Token> {
    match &tell.object {
        Told::Element { token, .. } => token.clone(),
        object => panic!("{object:?}"),
    }
}

fn read(token: &IdRef<Token>) -> BatchStep {
    step(Op::Read(Box::new(Read {
        subject: Subject::Token(token.clone(), Sealed::fixture()),
        set: Vec::new(),
    })))
}

/// The listener tells its follow of the desktop, as item `seq`, of the
/// process it watches, created at `created`.
fn told_process(seq: u32, created: u64) -> Did {
    Did::Sent(Answer {
        number: request(10),
        part: Part::Item {
            seq: ItemSeq(NonZeroU32::new(seq).expect("not zero")),
            item: Item::Process(running(created).key),
        },
    })
}

fn answered(number: u64, done: Done) -> Did {
    Did::Sent(result(request(number), StepOutcome::Done(done)))
}

/// What a change of filters answers with nothing followed.
const fn missing() -> StepOutcome {
    StepOutcome::NotThere(Missing::Object)
}

const VITALS: Vitals = Vitals {
    stalled: false,
    abandoned: 0,
};

#[test]
fn the_desktops_follow_is_updated_in_place() {
    let mut served = Served::new();
    served.send(10, vec![follow(&[EventKind::UiaFocus], &[])]);
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Register(10))]
    );
    // A change before the registration is made waits for it.
    served.send(2, vec![change(&[EventKind::Alert])]);
    assert_eq!(served.bench.did(), []);
    served.work();
    assert_eq!(served.bench.did(), [answered(2, Done::Follow(()))]);
    served.send(3, vec![change(&[EventKind::SystemCaret])]);
    assert_eq!(served.bench.did(), [answered(3, Done::Follow(()))]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
    served.msaa(EventKind::SystemCaret, NOTEPAD, NOTEPAD);
    assert_eq!(
        shape(&served.bench.did()),
        [
            "sent 10 process 8120 created 1",
            "sent 10 event SystemCaret at 0"
        ]
    );
    served.cancel(10, CancelReason::Withdrawn);
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Unregister(10))]
    );
    served.msaa(EventKind::SystemCaret, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
}

#[test]
fn a_follow_that_cannot_be_registered_ends() {
    let mut served = Served::new();
    served.send(10, vec![follow(KINDS, &[])]);
    let (worker, _) = served.bench.run(0).expect("a registration");
    served.send(2, vec![change(KINDS)]);
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Register(10))]
    );
    let failed = Err(verbatim_reader_rules_rewrite::platform::CallError::Failed);
    let outcome = Worked::Registered(request(10), failed);
    served.input(Input::Completed(worker, outcome));
    let over = Outcome::Ended(EndReason::FollowEnded);
    assert_eq!(
        served.bench.did(),
        [
            Did::Sent(ended(request(10), over)),
            Did::Sent(result(request(2), missing())),
            Did::Gave(REGISTERING, Given::Unregister(10)),
        ]
    );
    served.work();
    assert_eq!(served.bench.did(), []);
    // One that comes later registers nothing.
    served.send(3, vec![change(KINDS)]);
    assert_eq!(
        served.bench.did(),
        [Did::Sent(result(request(3), missing()))]
    );
}

#[test]
fn a_second_follow_of_the_desktop_is_refused_and_the_first_goes_on() {
    let mut served = Served::following(&[]);
    served.send(11, vec![follow(&[EventKind::Show], &[])]);
    let refused = Outcome::Refused(Refusal::Unsupported);
    assert_eq!(served.bench.did(), [Did::Sent(ended(request(11), refused))]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    let did = served.bench.did();
    let numbers = did.iter().map(|did| match did {
        Did::Sent(answer) => Some(answer.number),
        _ => None,
    });
    assert_eq!(
        numbers.collect::<Vec<_>>(),
        [Some(request(10)), Some(request(10))]
    );
    assert_eq!(summary(did), ["told 8120 created 1", "told Alert"]);
}

#[test]
fn an_ignored_process_is_never_told() {
    let mut served = Served::following(&[PROCESS]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
    // Its element is released on a worker.
    served.uia(EventKind::UiaFocus);
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Release(0, 1))]
    );
}

#[test]
fn a_process_is_told_before_its_first_event() {
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    let process = Item::Process(KEY);
    assert_eq!(
        served.bench.did(),
        [
            Did::Started(CHECK),
            Did::Started(READING),
            Did::Sent(verbatim_model::peer::fixtures::item(
                request(10),
                1,
                process
            )),
            Did::Gave(CHECK, Given::Check),
        ]
    );
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.input(Input::Exited(RUN));
    // The reading worker, whose application it was, ends with it.
    assert_eq!(summary(served.bench.did()), ["exited 8120", "Ended(2)"]);
}

/// What was done, with each process and event told named by its pid or kind.
fn summary(did: Vec<Did>) -> Vec<String> {
    let did = did.into_iter().map(|did| match did {
        Did::Sent(answer) => match answer.part {
            Part::Item {
                item: Item::Process(key),
                ..
            } => format!("told {}", key_text(key)),
            Part::Item {
                item: Item::Event(tell),
                ..
            } => format!("told {:?}", tell.kind),
            Part::Item {
                item: Item::ProcessExited(run),
                ..
            } => format!("exited {}", run.pid.0),
            Part::Final(_) => format!("answered {}", answer.number.0),
            part @ Part::Item { .. } => format!("{part:?}"),
        },
        did => format!("{did:?}"),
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
        thread: 8124,
        desktop: false,
    };
    let node = IdRef::sent(Id::mint(Keeper::Worker(worker), 0), Some(window.clone()));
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
    let mut served = Served::following(&[]);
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

/// The same holds of an answer: an owner left out while Core ignored it is
/// told before the first answer that names one of its windows.
#[test]
fn a_windows_owner_is_told_before_the_first_answer_that_names_it() {
    let mut served = Served::following(&[PROCESS]);
    served.process = conhost();
    served.uia(EventKind::UiaFocus);
    served.work();
    let told = served.tell(&[
        "Started(1)",
        "Started(2)",
        "sent 10 process 9000 created 1",
        "Gave(1, Check)",
    ]);
    served.send(2, vec![change(KINDS)]);
    assert_eq!(served.bench.did(), [answered(2, Done::Follow(()))]);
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
        let mut served = Served::following(&[]);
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
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let told = served.tell(&FIRST_EVENT);
    let first = token(&told);
    let TellWindow::Found(facts) = &told.window else {
        panic!("{told:?}");
    };
    assert_eq!(facts.window.handle, WindowHandle(31));
    assert_eq!(
        (told.thread, &told.cached.0),
        (NonZeroU32::new(8124), &Vec::new())
    );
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
    let next = served.tell(&["Gave(1, Check)"]);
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
    let mut served = Served::following(&[]);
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
            "Started(1)",
            "Started(2)",
            "sent 10 process 8120 created 1",
            "Gave(1, Check)",
            "Gave(1, Check)"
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
    let mut served = Served::following(&[]);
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
            "Started(1)",
            "Started(2)",
            "sent 10 process 8120 created 1",
            "Gave(1, Check)",
            "Started(3)",
            "Started(4)",
            "sent 10 process 8120 created 2",
            "Ended(2)",
            "Gave(3, Check)",
            "Gave(1, Release(0, 1))",
            "sent 10 event UiaFocus at 100",
            "Ended(1)"
        ]
    );
}

#[test]
fn a_focus_event_answers_for_each_kept_element_with_its_runtime_id() {
    let mut served = Served::following(&[]);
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
            "Started(1)",
            "Started(2)",
            "sent 10 process 8120 created 1",
            "Gave(1, Check)",
            "Gave(1, Check)",
            "Gave(1, Check)"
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
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    // Its messages were the process and the event.
    let ack = served.bench.hold(1, &[]);
    served.input(Input::Core(ack));
    assert_eq!(served.bench.did(), []);
    let ack = served.bench.hold(2, &[token.id()]);
    served.input(Input::Core(ack));
    assert_eq!(served.bench.did(), []);
    let ack = served.bench.hold(2, &[]);
    served.input(Input::Core(ack));
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Release(0, 1))]
    );
}

#[test]
fn a_foreground_stop_loses_no_element_the_root_keeps() {
    let mut served = Served::following(&[]);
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
    let mut served = Served::following(&[]);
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
    assert_eq!(summary(did), ["answered 2", "exited 8120", "Ended(1)"]);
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
    let mut served = Served::following(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.msaa(EventKind::MsaaFocus, TERMINAL, NOTEPAD);
    served.send(2, vec![step(Barrier {}.into())]);
    served.send(3, vec![step(Ping {}.into())]);
    let process = [told_process(1, 1), answered(3, Done::Ping(VITALS))];
    assert_eq!(served.bench.did(), process);
    assert_eq!(served.listener.next_due(), Some(Time(FOREGROUND_HOLD_US)));
    served.msaa(EventKind::Alert, TERMINAL, TERMINAL);
    let did = served.bench.did();
    let [Did::Sent(one), Did::Sent(two), Did::Sent(three), last] = did.as_slice() else {
        panic!("{did:?}");
    };
    let kinds = [one, two, three].map(|answer| match &answer.part {
        Part::Item {
            item: Item::Event(tell),
            ..
        } => tell.kind,
        part => panic!("{part:?}"),
    });
    assert_eq!(
        kinds,
        [
            EventKind::Foreground,
            EventKind::MsaaFocus,
            EventKind::Alert
        ]
    );
    assert_eq!(*last, answered(2, Done::Barrier(())));
    assert_eq!(served.listener.next_due(), None);
}

#[test]
fn a_barrier_waits_for_a_registration_and_a_check_and_a_ping_for_nothing() {
    let mut served = Served::new();
    served.send(10, vec![follow(KINDS, &[])]);
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Register(10))]
    );
    let both = |served: &mut Served, number| {
        served.send(number, vec![step(Barrier {}.into())]);
        served.send(number + 1, vec![step(Ping {}.into())]);
        let ping = answered(number + 1, Done::Ping(VITALS));
        assert_eq!(served.bench.did(), [ping]);
        served.work();
    };
    both(&mut served, 2);
    assert_eq!(served.bench.did(), [answered(2, Done::Barrier(()))]);
    served.uia(EventKind::UiaFocus);
    let checks = [
        Did::Started(CHECK),
        Did::Started(READING),
        told_process(1, 1),
        Did::Gave(CHECK, Given::Check),
    ];
    assert_eq!(served.bench.did(), checks);
    both(&mut served, 4);
    let did = served.bench.did();
    assert_eq!(did.get(1), Some(&answered(4, Done::Barrier(()))));
    assert_eq!(summary(did), ["told UiaFocus", "answered 4"]);
}

#[test]
fn a_barrier_waits_for_no_call_core_has_cancelled() {
    let mut served = Served::following(&[]);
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
        served.send(number + 1, vec![step(Barrier {}.into())]);
        assert_eq!(served.bench.did(), []);
        served.cancel(number, reason);
        // A foreground stop also starts the worker that replaces the one
        // stopped, and abandons that one.
        let stopped = [Did::Started(NEXT), Did::Abandoned(READING)];
        let stopped = (reason == CancelReason::ForegroundStop).then_some(stopped);
        let barrier = answered(number + 1, Done::Barrier(()));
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
    let mut served = Served::following(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.now = FOREGROUND_HOLD_US - 1;
    served.input(Input::Due(front_of(NOTEPAD)));
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, Vec::new());
    assert_eq!(rest, ["sent 10 process 8120 created 1"]);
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
fn judged(served: &mut Served, others: &[&str]) -> Vec<(WindowHandle, Relation, Relation)> {
    let (told, rest) = served.told_and();
    assert_eq!(rest, others);
    let told = told.into_iter().map(|tell| match tell.window {
        TellWindow::Found(facts) => {
            let relations = (facts.window_to_foreground, facts.root_owner_to_foreground);
            (facts.foreground, relations.0, relations.1)
        }
        window => panic!("{window:?}"),
    });
    told.collect()
}

#[test]
fn a_held_event_is_told_with_what_is_in_front_as_it_is_released() {
    let in_terminal = (TERMINAL, Relation::Equal, Relation::Equal);
    for by_event in [true, false] {
        let mut served = Served::following(&[]);
        served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
        served.msaa(EventKind::MsaaFocus, TERMINAL, NOTEPAD);
        // Notepad's process is told as the first event names it.
        let process = ["sent 10 process 8120 created 1"];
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
    let mut served = Served::following(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.now = FOREGROUND_HOLD_US;
    served.send(2, vec![step(Ping {}.into())]);
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, Vec::new());
    assert_eq!(rest, ["sent 10 process 8120 created 1", "sent 2 final"]);
}

/// The document's root is the window in front, and a pop-up's owner is not
/// under the pop-up.
#[test]
fn a_window_is_under_the_one_in_front_that_is_its_root() {
    let bench = Bench::new(WORLD).expect("the world loads");
    let TellWindow::Found(mut facts) = acceptance(&mut bench.platform(0), WindowHandle(31)) else {
        panic!("the window is there");
    };
    let relations = |facts: &AcceptanceFacts| {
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
}

/// The first one's check runs as the second arrives.
#[test]
fn a_repeated_focus_sees_the_element_of_the_one_before() {
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.uia(EventKind::UiaFocus);
    served.work();
    let (told, rest) = served.told_and();
    assert_eq!(
        rest,
        [
            "Started(1)",
            "Started(2)",
            "sent 10 process 8120 created 1",
            "Gave(1, Check)",
            "Gave(1, Check)"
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
    let mut served = Served::following(&[]);
    let focus = step(Op::Read(Box::new(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: Vec::new(),
    })));
    served.send(2, vec![focus]);
    let refused = Outcome::Refused(Refusal::Unsupported);
    assert_eq!(served.bench.did(), [Did::Sent(ended(request(2), refused))]);
}

/// Core takes both answers alike
/// (`an_old_generations_id_is_sent_as_one_that_names_nothing`).
#[test]
fn what_another_reader_keeps_is_not_there_alone_or_beside_its_own() {
    let mut served = Served::following(&[]);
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
    assert_eq!(shape(&rest), ["Gave(2, Steps(3))"]);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let sent = sent.remove(0);
    assert_eq!(sent.number, request(3));
    let Part::Final(Outcome::Result(results)) = sent.part else {
        panic!("{sent:?}");
    };
    let expected = [
        StepOutcome::NotThere(Missing::Id),
        StepOutcome::Done(Done::Read(edit_node_read(READING))),
    ];
    assert_eq!(text(&results.steps), text(&expected));
}

fn gone() -> Item {
    Item::ProcessExited(RUN)
}

/// The items sent, and no other message.
/// The items sent, which were every message, and the shape of every other
/// effect, for the test to assert.
#[must_use = "a test asserts every effect"]
fn items(served: &mut Served) -> (Vec<Item>, Vec<String>) {
    let (sent, rest) = served.bench.sent_and();
    let items = sent.into_iter().map(|answer| match answer.part {
        Part::Item { item, .. } => item,
        part @ Part::Final(_) => panic!("{part:?}"),
    });
    (items.collect(), shape(&rest))
}

#[test]
fn nothing_of_a_process_is_told_after_its_exit() {
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.msaa(EventKind::MsaaFocus, TERMINAL, NOTEPAD);
    let checks = [
        Did::Started(CHECK),
        Did::Started(READING),
        told_process(1, 1),
        Did::Gave(CHECK, Given::Check),
    ];
    assert_eq!(served.bench.did(), checks);
    served.watch(&[RUN]);
    assert_eq!(served.bench.did(), [Did::Awaits(RUN)]);
    served.input(Input::Exited(RUN));
    let (items, rest) = items(&mut served);
    assert_eq!(text(&items), text(&[gone()]));
    assert_eq!(rest, ["Ended(2)"]);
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
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Release(0, 1))]
    );
}

#[test]
fn an_element_belongs_to_the_process_its_event_came_from() {
    // Its window is another process's, as a web view's host's is.
    let mut served = Served::following(&[]);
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
        "Started(1)",
        "Started(2)",
        "sent 10 process 7000 created 1",
        "Gave(1, Check)",
        "sent 10 process 8120 created 1",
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
    let exited = Answer {
        number: request(10),
        part: Part::Item {
            seq: ItemSeq(NonZeroU32::new(4).expect("not zero")),
            item: Item::ProcessExited(web),
        },
    };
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
    let mut served = Served::following(&[]);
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
    let mut served = Served::following(&[]);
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
    let mut served = Served::following(&[]);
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
    let mut served = Served::following(&[]);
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
    let mut served = Served::following(&[]);
    let gone = WindowHandle(999);
    served.msaa(EventKind::PopupEnd, gone, NOTEPAD);
    // Of the desktop, as NVDA takes it.
    let (kinds, rest) = served.kinds_and();
    assert_eq!(kinds, [(EventKind::PopupEnd, 10)]);
    assert_eq!(rest, ["sent 10 process 8120 created 1"]);
    served.msaa(EventKind::Alert, gone, NOTEPAD);
    assert_eq!(served.bench.did(), []);
}

#[test]
fn a_windows_own_show_is_told_of_the_one_in_front() {
    let mut served = Served::following(&[]);
    served.object(EventKind::Show, (TERMINAL, 0), NOTEPAD);
    assert_eq!(served.bench.did(), []);
    served.object(EventKind::Show, (NOTEPAD, 0), NOTEPAD);
    let ids = MsaaIds {
        window: NOTEPAD,
        object: -4,
        child: 0,
    };
    let told = served.tell(&["sent 10 process 8120 created 1"]);
    assert_eq!(text(&told.object), text(&Told::Msaa(ids)));
    served.object(EventKind::Show, (TERMINAL, -2), NOTEPAD);
    assert_eq!(served.bench.did(), []);
}

#[test]
fn an_event_replaces_one_whose_calls_wait() {
    let mut served = Served::following(&[]);
    for _ in 0..4 {
        served.uia(EventKind::UiaElementSelected);
    }
    served.uia(EventKind::UiaFocus);
    served.uia(EventKind::UiaFocus);
    let checks = [
        Did::Started(CHECK),
        Did::Started(READING),
        told_process(1, 1),
        Did::Gave(CHECK, Given::Check),
    ];
    assert_eq!(served.bench.did(), checks);
    served.work();
    let (told, rest) = served.told_and();
    assert_eq!(
        rest,
        [
            "Gave(1, Release(0, 1))",
            "Gave(1, Release(0, 1))",
            "Gave(1, Check)",
            "Gave(1, Check)",
            "Gave(1, Check)"
        ]
    );
    let kinds: Vec<_> = told.into_iter().map(|tell| tell.kind).collect();
    let selected = EventKind::UiaElementSelected;
    let focus = EventKind::UiaFocus;
    assert_eq!(kinds, [selected, selected, focus, focus]);
}

#[test]
fn a_hung_windows_event_is_dropped_and_reported() {
    let mut served = Served::following(&[]);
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
            element: Transit::of(element),
            runtime_id: RuntimeId(vec![42, 31]),
        },
    };
    served.input(Input::Heard(heard));
    let did = served.bench.did();
    let last = Did::Gave(REGISTERING, Given::Release(0, 1));
    assert_eq!(did.last(), Some(&last));
    let told = did.into_iter().filter_map(|did| match did {
        Did::Sent(answer) => event(answer),
        _ => None,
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
    let mut served = Served::following(&[]);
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

#[test]
fn it_follows_no_object_and_drops_a_cancelled_barrier() {
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = token(&served.tell(&FIRST_EVENT));
    let object = step(Op::Follow(Box::new(Follow {
        of: Followed::Object {
            node: verbatim_model::peer::fixtures::sent(0, 1),
            group: FollowGroup::Base,
            extra: None,
        },
    })));
    served.send(2, vec![object]);
    let refused = Outcome::Refused(Refusal::Unsupported);
    assert_eq!(served.bench.did(), [Did::Sent(ended(request(2), refused))]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.send(3, vec![read(&token), step(Barrier {}.into())]);
    served.work();
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(3))]);
    served.cancel(3, CancelReason::Withdrawn);
    // The read made an object of its own.
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Release(1, 0))]
    );
}

/// The second half of uia-bugs' "A new connection fails while another
/// process's remote operation is queued": only an application's outpost
/// connects to it anew, so the listener's walk up from an element it heard
/// makes no `ElementFromHandle`.
#[test]
fn the_focus_walk_from_a_token_makes_no_new_connection() {
    let mut served = Served::following(&[]);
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
    served.send(2, vec![step(walk.into())]);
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

/// The rig's own check: an effect never taken fails the test at its end.
/// One taken and discarded is refused when the test is built, since the
/// bench's `did` must be used.
#[test]
#[should_panic(expected = "effects never taken: [Gave(0, Register(10))]")]
fn an_effect_never_taken_fails_the_test() {
    let mut served = Served::new();
    served.send(10, vec![follow(KINDS, &[])]);
    served.work();
}
