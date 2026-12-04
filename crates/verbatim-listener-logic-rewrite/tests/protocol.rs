//! The protocol's rules for the listener, over a recorded world
//! (`verbatim-reader-rules-rewrite`'s `tests/worlds/readers.jsonl`), each
//! effect asserted.

use verbatim_listener_logic_rewrite::{FOREGROUND_HOLD_US, Input, Listener};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Barrier, BatchStep, Done, Filters, Follow, Followed, Following, Op, Read, StepOutcome, Subject,
    Vitals,
};
use verbatim_model::peer::fixtures::{ended, request, result};
use verbatim_model::peer::{
    Answer, CancelReason, EndReason, Id, Item, Outcome, Part, Refusal, Tell, Time, Told,
};
use verbatim_model::property::{PropertyValues, RuntimeId};
use verbatim_model::request::{MsaaIds, Probe};
use verbatim_model::tell::{Payload, Read as Answered, TellWindow};
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Given, named, step};
use verbatim_reader_rules_rewrite::event::{About, Heard, Msaa, Object, acceptance};
use verbatim_reader_rules_rewrite::platform::{Platform, Transit};
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_reader_rules_rewrite::worker::Outcome as Worked;
use verbatim_reader_rules_rewrite::world::Element;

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

/// The kinds the tests send.
const KINDS: &[EventKind] = &[
    EventKind::UiaFocus,
    EventKind::MsaaFocus,
    EventKind::Foreground,
    EventKind::Alert,
];

struct Served {
    listener: Listener<Element>,
    bench: Bench,
    now: u64,
}

impl Served {
    fn new() -> Self {
        let mut served = Self {
            listener: Listener::default(),
            bench: Bench::new(WORLD).expect("the world loads"),
            now: 0,
        };
        served.input(Input::Due);
        served.bench.did();
        served
    }

    /// One that follows the desktop as request 10.
    fn following(ignored: &[Pid]) -> Self {
        let mut served = Self::new();
        served.send(1, &[], vec![follow(10, KINDS, ignored)]);
        served.work();
        served.bench.did();
        served
    }

    fn input(&mut self, input: Input<Element>) {
        let effects = self.listener.step(input, Time(self.now));
        self.bench.take(effects);
    }

    fn work(&mut self) {
        while let Some((worker, outcome)) = self.bench.run(self.now) {
            self.input(Input::Completed(worker, outcome));
        }
    }

    fn send(&mut self, number: u64, ids: &[Id], steps: Vec<BatchStep>) {
        let batch = self.bench.batch(number, ids, steps);
        self.input(Input::Core(batch));
    }

    fn cancel(&mut self, number: u64, reason: CancelReason) {
        let cancel = self.bench.cancel(number, reason);
        self.input(Input::Core(cancel));
    }

    fn about(&self, kind: EventKind) -> About {
        About {
            kind,
            process: PROCESS,
            identity: "notepad".to_owned(),
            thread: 8124,
            at: Time(self.now),
            hung: false,
            cached: PropertyValues::default(),
            payload: Payload::None,
        }
    }

    /// A UI Automation event on the document focused in the world.
    fn uia(&mut self, kind: EventKind) {
        let mut platform = self.bench.platform(self.now);
        let element = platform.focused(&[uia::NATIVE_WINDOW]).expect("a focus");
        let heard = Heard {
            about: self.about(kind),
            object: Object::Uia {
                element: Transit::of(element),
                runtime_id: RuntimeId(vec![42, 31]),
            },
        };
        self.input(Input::Heard(heard));
    }

    /// An MSAA event of a window, with the foreground window as it arrived.
    fn msaa(&mut self, kind: EventKind, window: WindowHandle, front: WindowHandle) {
        let mut platform = self.bench.platform(self.now);
        let msaa = Msaa {
            ids: MsaaIds {
                window,
                object: -4,
                child: 0,
            },
            window: acceptance(&mut platform, window),
            owners: Vec::new(),
            front: Some(front),
        };
        let heard = Heard {
            about: self.about(kind),
            object: Object::Msaa(Box::new(msaa)),
        };
        self.input(Input::Heard(heard));
    }

    /// The events told, each with the number of its follow.
    fn told(&mut self) -> Vec<Tell> {
        let told = self.bench.sent().into_iter().filter_map(event);
        told.collect()
    }

    fn kinds(&mut self) -> Vec<(EventKind, u64)> {
        let told = self.told().into_iter().map(|tell| match tell.object {
            Told::Msaa(ids) => (tell.kind, ids.window.0),
            object => panic!("{object:?}"),
        });
        told.collect()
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

fn follow(number: u64, kinds: &[EventKind], ignored: &[Pid]) -> BatchStep {
    step(Op::Follow(Box::new(Follow {
        number: request(number),
        of: Followed::Desktop(Filters {
            kinds: kinds.to_vec(),
            ignored: ignored.to_vec(),
        }),
    })))
}

fn read(token: &Id) -> BatchStep {
    step(Op::Read(Box::new(Read {
        subject: Subject::Token(named(token)),
        set: Vec::new(),
    })))
}

fn answered(number: u64, done: Done) -> Did {
    Did::Sent(result(request(number), Vec::new(), StepOutcome::Done(done)))
}

const VITALS: Vitals = Vitals {
    stalled: false,
    abandoned: 0,
};

#[test]
fn the_desktops_follow_is_updated_in_place() {
    let mut served = Served::new();
    served.send(1, &[], vec![follow(10, &[EventKind::UiaFocus], &[])]);
    assert_eq!(
        served.bench.did(),
        [
            answered(1, Done::Follow(Following::Opened)),
            Did::Gave(REGISTERING, Given::Register(10)),
        ]
    );
    // An update before the registration is made waits for it.
    served.send(2, &[], vec![follow(11, &[EventKind::Alert], &[])]);
    assert_eq!(served.bench.did(), []);
    served.work();
    let updated = || Done::Follow(Following::Updated);
    assert_eq!(served.bench.did(), [answered(2, updated())]);
    served.send(3, &[], vec![follow(12, &[EventKind::SystemCaret], &[])]);
    assert_eq!(served.bench.did(), [answered(3, updated())]);
    served.msaa(EventKind::Alert, NOTEPAD, NOTEPAD);
    assert_eq!(served.bench.did(), []);
    served.msaa(EventKind::SystemCaret, NOTEPAD, NOTEPAD);
    let sent = served.bench.sent();
    let of: Vec<_> = sent.iter().map(|answer| answer.number).collect();
    assert_eq!(of, [request(10), request(10)]);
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
    served.send(1, &[], vec![follow(10, KINDS, &[])]);
    let (worker, _) = served.bench.run(0).expect("a registration");
    served.send(2, &[], vec![follow(11, KINDS, &[])]);
    served.bench.did();
    let failed = Err(verbatim_reader_rules_rewrite::platform::CallError::Failed);
    let outcome = Worked::Registered(request(10), failed);
    served.input(Input::Completed(worker, outcome));
    let over = Outcome::Ended(EndReason::FollowEnded);
    assert_eq!(
        served.bench.did(),
        [
            Did::Sent(ended(request(10), over)),
            Did::Sent(result(request(2), Vec::new(), StepOutcome::Failed)),
            Did::Gave(REGISTERING, Given::Unregister(10)),
        ]
    );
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
    let process = Item::Process {
        pid: PROCESS,
        identity: "notepad".to_owned(),
    };
    assert_eq!(
        served.bench.did(),
        [
            Did::Started(CHECK),
            Did::Started(READING),
            Did::Awaits(PROCESS),
            Did::Sent(verbatim_model::peer::fixtures::item(
                request(10),
                1,
                process
            )),
            Did::Gave(CHECK, Given::Check),
        ]
    );
    served.input(Input::Exited(PROCESS));
    let gone = Item::ProcessExited { pid: PROCESS };
    let Some(Did::Sent(told)) = served.bench.did().into_iter().next() else {
        panic!("nothing was told");
    };
    assert!(matches!(told.part, Part::Item { item, .. } if item == gone));
}

#[test]
fn a_focus_event_is_told_with_its_element_and_what_nvdas_handler_reads() {
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let told = served.told().pop().expect("a tell");
    let token = told.ids[0].id;
    let TellWindow::Found(facts) = &told.window else {
        panic!("{told:?}");
    };
    assert_eq!(facts.window.handle, WindowHandle(31));
    assert_eq!((told.thread, &told.cached.0), (8124, &Vec::new()));
    let checked = told.checked.expect("its calls");
    let probe = Probe {
        window: WindowHandle(31),
        thread: 8124,
        provider: true,
        began_us: 0,
    };
    assert_eq!(checked.probe, Some(probe));
    assert_eq!(checked.keyboard_focus, Some(Answered::Answered(true)));
    assert_eq!(checked.kept, []);

    // The next one reads the kept element's focus too, and takes the probe.
    served.now = 500_000;
    served.uia(EventKind::UiaFocus);
    served.work();
    let next = served.told().pop().expect("a tell");
    let again: Vec<_> = next.ids.iter().map(|minted| minted.id).collect();
    assert_eq!((again.len(), again[1]), (2, token));
    let checked = next.checked.expect("its calls");
    assert_eq!(checked.probe, Some(probe));
    let [(kept, focused)] = checked.kept.as_slice() else {
        panic!("{:?}", checked.kept);
    };
    assert_eq!((kept.place().at, *focused), (1, Answered::Answered(true)));

    // Core reads an element it was told, on the application's own worker.
    served.send(2, &[token], vec![read(&token)]);
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(2))]);
    served.work();
    let (_, done) = served.bench.result(2);
    assert!(matches!(done.as_slice(), [Done::Read(_)]), "{done:?}");
    served.bench.no_misses();
}

#[test]
fn elements_are_released_once_core_names_them_no_more() {
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = served.told().pop().expect("a tell").ids[0].id;
    // Its messages were the batch's answer, the process and the event.
    let ack = served.bench.hold(2, &[]);
    served.input(Input::Core(ack));
    assert_eq!(served.bench.did(), []);
    let ack = served.bench.hold(3, &[token]);
    served.input(Input::Core(ack));
    assert_eq!(served.bench.did(), []);
    let ack = served.bench.hold(3, &[]);
    served.input(Input::Core(ack));
    assert_eq!(served.bench.did(), [Did::Gave(CHECK, Given::Release(0, 1))]);
}

#[test]
fn a_foreground_stop_loses_no_element_the_root_keeps() {
    let mut served = Served::following(&[]);
    served.uia(EventKind::UiaFocus);
    served.work();
    let token = served.told().pop().expect("a tell").ids[0].id;
    served.send(2, &[token], vec![read(&token)]);
    served.bench.did();
    let late = served.bench.run(0).expect("a job");
    served.cancel(2, CancelReason::ForegroundStop);
    assert_eq!(served.bench.did(), [Did::Started(NEXT)]);
    served.send(3, &[token], vec![read(&token)]);
    assert_eq!(served.bench.did(), [Did::Gave(NEXT, Given::Steps(3))]);
    served.work();
    let (_, done) = served.bench.result(3);
    assert!(matches!(done.as_slice(), [Done::Read(_)]), "{done:?}");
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
    let token = served.told().pop().expect("a tell").ids[0].id;
    served.send(2, &[token], vec![read(&token)]);
    let late = served.bench.run(0).expect("a job");
    served.bench.did();
    served.input(Input::Exited(PROCESS));
    let did = served.bench.did();
    let [Did::Sent(answer), Did::Sent(exited), rest @ ..] = did.as_slice() else {
        panic!("{did:?}");
    };
    assert_eq!(*answer, ended(request(2), Outcome::NotThere));
    let gone = Item::ProcessExited { pid: PROCESS };
    assert!(matches!(&exited.part, Part::Item { item, .. } if *item == gone));
    // The busy worker ends once its call returns.
    assert_eq!(rest, [Did::Gave(CHECK, Given::Release(0, 1))]);
    served.input(Input::Completed(late.0, late.1));
    served.work();
    let did = served.bench.did();
    assert!(did.contains(&Did::Ended(READING)), "{did:?}");
    assert!(did.contains(&Did::Ended(CHECK)), "{did:?}");
}

#[test]
fn msaa_events_wait_for_their_foreground() {
    let mut served = Served::following(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.msaa(EventKind::MsaaFocus, TERMINAL, NOTEPAD);
    let barrier = step(Op::Barrier(Box::new(Barrier {})));
    served.send(2, &[], vec![barrier]);
    assert_eq!(served.kinds(), []);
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
    assert_eq!(*last, answered(2, Done::Barrier(VITALS)));
    assert_eq!(served.listener.next_due(), None);
}

#[test]
fn a_foreground_that_never_comes_is_told_after_its_wait() {
    let mut served = Served::following(&[]);
    served.msaa(EventKind::Foreground, TERMINAL, NOTEPAD);
    served.now = FOREGROUND_HOLD_US - 1;
    served.input(Input::Due);
    assert_eq!(served.kinds(), []);
    served.now = FOREGROUND_HOLD_US;
    served.input(Input::Due);
    assert_eq!(served.kinds(), [(EventKind::Foreground, 40)]);
}

#[test]
fn it_reads_only_what_it_heard() {
    let mut served = Served::following(&[]);
    let focus = step(Op::Read(Box::new(Read {
        subject: Subject::Focus,
        set: Vec::new(),
    })));
    served.send(2, &[], vec![focus]);
    let refused = Outcome::Refused(Refusal::Unsupported);
    assert_eq!(served.bench.did(), [Did::Sent(ended(request(2), refused))]);
}
