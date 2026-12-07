//! The protocol's rules for an outpost, each effect asserted.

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

mod served;

use served::{Served, focus, follow, shape};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Barrier, BatchStep, Done, Filters, Follow, Followed, Missing, Op, Ping, Read, Related,
    Relation, StepOutcome, StepRefusal, Subject, Vitals, WindowOf,
};
use verbatim_model::peer::fixtures::{ended, request, result, text};
use verbatim_model::peer::{
    Answer, CancelReason, EndReason, Id, IdRef, Item, Keeper, Outcome, Part, Refusal, Told,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{FollowGroup, MsaaIds};
use verbatim_model::tell::TellWindow;
use verbatim_model::{Backend, WindowHandle};
use verbatim_outpost_logic_rewrite::Input;
use verbatim_reader_rules_rewrite::bench::{Did, Given};
use verbatim_reader_rules_rewrite::event::acceptance;
use verbatim_reader_rules_rewrite::platform::{CallError, Platform};
use verbatim_reader_rules_rewrite::worker::Outcome as Worked;

/// The reading worker, the registering one, and the first to replace one.
const READING: u64 = 0;
const REGISTERING: u64 = 1;
const NEXT: u64 = 2;

fn read(node: &IdRef) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: node.into(),
        set: Vec::new(),
    }))
}

fn vitals(abandoned: u32) -> Done {
    Done::Ping(Vitals {
        stalled: false,
        abandoned,
    })
}

fn answered(number: u64, done: Done) -> Did {
    Did::Sent(result(request(number), StepOutcome::Done(done)))
}

fn not_there(number: u64) -> Did {
    let missing = StepOutcome::NotThere(Missing::Id);
    Did::Sent(result(request(number), missing))
}

/// Follows the focus, read by request 1, as request 20.
fn following() -> (Served, Id) {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.follow(20, &node);
    assert_eq!(
        shape(&served.bench.did()),
        ["Gave(0, Steps(20))", "Gave(1, Register(20))"]
    );
    (served, node.id())
}

/// A follow registers its element with the nearest window the worker read,
/// which its callbacks judge its events by, so that they make no call into
/// the application to find it.
#[test]
fn a_follow_registers_its_element_with_the_window_its_read_found() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.follow(20, &node);
    // The reading worker finds its element, and the registering one
    // registers it.
    let opened = [
        Did::Gave(READING, Given::Steps(20)),
        Did::Gave(REGISTERING, Given::Register(20)),
    ];
    assert_eq!(served.bench.did(), opened);
    // The document's own window, its nearest.
    let window = WindowHandle(31);
    let registered: Vec<_> = served
        .bench
        .registered()
        .map(|(element, number, window, group)| (element.0.clone(), number, window, group))
        .collect();
    assert_eq!(
        registered,
        [(
            "document".to_owned(),
            request(20),
            window,
            FollowGroup::Base
        )]
    );
}

/// A followed element with no window of its own, the pane's "Save" button,
/// is registered with its nearest window, the pane's, so that its events
/// are judged by that window with no call to find it.
#[test]
fn a_follow_of_an_element_with_no_window_registers_its_nearest() {
    let mut served = Served::new(0);
    let pane = WindowHandle(34);
    let first_child = Op::Related(BatchStep::boxed(Related {
        subject: Subject::Window {
            which: WindowOf::Handle(pane),
            backend: Backend::Uia,
            visible: false,
        },
        relation: Relation::FirstChild,
        set: Vec::new(),
    }));
    let done = served.ask(1, vec![first_child]);
    let [Done::Related(reached)] = done.as_slice() else {
        panic!("{done:?}");
    };
    let [save] = reached.as_slice() else {
        panic!("{reached:?}");
    };
    served.follow(20, &save.node);
    // The reading worker finds its element, and the registering one
    // registers it.
    let opened = [
        Did::Gave(READING, Given::Steps(20)),
        Did::Gave(REGISTERING, Given::Register(20)),
    ];
    assert_eq!(served.bench.did(), opened);
    let registered: Vec<_> = served
        .bench
        .registered()
        .map(|(element, _, window, _)| (element.0.clone(), window))
        .collect();
    assert_eq!(registered, [("save".to_owned(), pane)]);
}

#[test]
fn an_element_is_kept_until_core_has_its_id_and_names_it_no_more() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    // Core has not stepped the answer that brought it.
    let hold = |served: &mut Served, stepped, ids: &[Id]| {
        let ack = served.bench.hold(stepped, ids);
        served.input(Input::Core(ack));
        served.bench.did()
    };
    assert_eq!(hold(&mut served, 0, &[]), []);
    assert_eq!(hold(&mut served, 1, &[node.id()]), []);
    let released = [Did::Gave(READING, Given::Release(1, 0))];
    assert_eq!(hold(&mut served, 1, &[]), released);
    served.work();
    served.send(2, vec![read(&node)]);
    served.work();
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Steps(2)), not_there(2)]
    );
}

#[test]
fn a_cancelled_batch_that_waits_is_dropped() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    served.send(2, vec![focus()]);
    let cancel = served.bench.cancel(2, CancelReason::Withdrawn);
    served.input(Input::Core(cancel));
    served.work();
    // Only the first batch is given to a worker and answered.
    let did = ["Gave(0, Steps(1))", "sent 1 final"];
    assert_eq!(shape(&served.bench.did()), did);
}

#[test]
fn a_cancelled_batch_that_runs_releases_what_it_brought_and_is_not_answered() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    let cancel = served.bench.cancel(1, CancelReason::Withdrawn);
    served.input(Input::Core(cancel));
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(1))]);
    served.work();
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Release(1, 0))]
    );
}

#[test]
fn a_foreground_stop_abandons_the_worker_and_loses_its_elements() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.send(2, vec![read(&node)]);
    let (worker, late) = served.bench.run(0).expect("a job");
    assert_eq!(shape(&served.bench.did()), ["Gave(0, Steps(2))"]);
    served.send(3, vec![read(&node)]);
    let cancel = served.bench.cancel(2, CancelReason::ForegroundStop);
    served.input(Input::Core(cancel));
    // What waited goes to the new worker, which has no such element.
    assert_eq!(
        served.bench.did(),
        [
            Did::Started(NEXT),
            Did::Abandoned(READING),
            Did::Gave(NEXT, Given::Steps(3))
        ]
    );
    assert_eq!(served.outpost.dump().ids, [(node.id(), true)]);
    served.work();
    assert_eq!(served.bench.did(), [not_there(3)]);

    let both = |served: &mut Served, number| {
        let steps = vec![Ping {}.into(), Barrier {}.into()];
        // The root answers both, with no job.
        let (done, rest) = served.ask_and(number, steps);
        assert_eq!(rest, []);
        text(&done)
    };
    assert_eq!(both(&mut served, 4), text(&[vitals(1), Done::Barrier(())]));
    served.input(Input::Completed(worker, late));
    assert_eq!(
        served.bench.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
    assert_eq!(both(&mut served, 5), text(&[vitals(0), Done::Barrier(())]));

    let ack = served.bench.hold(1, &[]);
    served.input(Input::Core(ack));
    // Its record goes, and no worker is asked to release it.
    assert_eq!(served.bench.did(), []);
    assert_eq!(served.outpost.dump().ids, []);
}

#[test]
fn a_foreground_stop_abandons_the_worker_of_a_request_withdrawn_before() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    served.send(2, vec![focus()]);
    for (number, reason) in [
        (1, CancelReason::Withdrawn),
        (2, CancelReason::ForegroundStop),
        (1, CancelReason::ForegroundStop),
    ] {
        let cancel = served.bench.cancel(number, reason);
        served.input(Input::Core(cancel));
    }
    served.send(3, vec![focus()]);
    assert_eq!(
        served.bench.did(),
        [
            Did::Gave(READING, Given::Steps(1)),
            Did::Started(NEXT),
            Did::Abandoned(READING),
            Did::Gave(NEXT, Given::Steps(3)),
        ]
    );
}

#[test]
fn a_hung_window_is_reported_and_its_event_told() {
    let (mut served, node) = following();
    let mut platform = served.bench.platform(0);
    let window = WindowHandle(31);
    let TellWindow::Found(hung) = acceptance(&mut platform, window) else {
        panic!("the window is there");
    };
    // Core has stepped nothing, so the reports past the first few wait.
    for _ in 0..70 {
        let element = platform.focused(&[]).expect("a focus");
        let (kind, hung) = (EventKind::UiaTextChanged, Some(hung.clone()));
        served.heard_of(20, kind, element, hung);
    }
    // The events told, and every other effect.
    let reports = |served: &mut Served| {
        let (sent, rest) = served.bench.sent_and();
        let told = sent.into_iter().map(|answer| match answer.part {
            Part::Item {
                item: Item::Event(tell),
                ..
            } => (tell.kind, tell.object),
            part => panic!("{part:?}"),
        });
        (told.collect::<Vec<_>>(), shape(&rest))
    };
    let report = || {
        let ids = MsaaIds {
            window,
            object: 0,
            child: 0,
        };
        (EventKind::HungWindow, Told::Msaa(ids))
    };
    let changed = || {
        let runtime_id = RuntimeId(vec![42, 31]);
        (EventKind::UiaTextChanged, Told::Followed { runtime_id })
    };
    let (first, rest) = reports(&mut served);
    // Each event is told after its window's report, as far as room allows.
    let told = std::iter::repeat_with(|| [report(), changed()]).take(32);
    let mut told: Vec<_> = told.flatten().collect();
    told.pop();
    assert_eq!(text(&first), text(&told));
    assert_eq!(rest, ["Gave(1, Release(0, 1))"]);
    let ack = served.bench.hold(64, &[node]);
    served.input(Input::Core(ack));
    let (then, rest) = reports(&mut served);
    assert_eq!(text(&then), text(&[report(), changed()]));
    assert_eq!(rest, [""; 0]);
}

#[test]
fn a_follow_tells_its_events_until_its_window_goes() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    assert_eq!(served.bench.did(), []);
    served.follow(20, &node);
    assert_eq!(
        served.bench.did(),
        [
            Did::Gave(READING, Given::Steps(20)),
            Did::Gave(REGISTERING, Given::Register(20)),
        ]
    );
    served.heard(20, EventKind::UiaTextChanged);
    let did = served.bench.did();
    let [
        Did::Sent(told),
        Did::Gave(REGISTERING, Given::Release(0, 1)),
    ] = did.as_slice()
    else {
        panic!("{did:?}");
    };
    let Part::Item {
        item: Item::Event(tell),
        ..
    } = &told.part
    else {
        panic!("{told:?}");
    };
    assert_eq!(told.number, request(20));
    let runtime_id = RuntimeId(vec![42, 31]);
    assert_eq!(
        text(&(tell.kind, &tell.object)),
        text(&(EventKind::UiaTextChanged, Told::Followed { runtime_id }))
    );
    served.work();
    served.input(Input::Destroyed(WindowHandle(31)));
    let over = Outcome::Ended(EndReason::FollowEnded);
    assert_eq!(
        served.bench.did(),
        [
            Did::Sent(ended(request(20), over)),
            Did::Gave(READING, Given::Release(1, 0)),
            Did::Gave(REGISTERING, Given::Unregister(20)),
        ]
    );
    served.heard(20, EventKind::UiaTextChanged);
    assert_eq!(
        served.bench.did(),
        [Did::Logged("an event of a follow that has ended")]
    );
}

#[test]
fn a_cancelled_follow_tells_no_more() {
    let (mut served, _) = following();
    let cancel = served.bench.cancel(20, CancelReason::Withdrawn);
    served.input(Input::Core(cancel));
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Unregister(20))]
    );
    served.heard(20, EventKind::UiaTextChanged);
    assert_eq!(
        served.bench.did(),
        [Did::Logged("an event of a follow that has ended")]
    );
}

/// How far a follow has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// It waits for the reading worker, which is in a call for no one.
    Waits,
    /// The reading worker finds its elements.
    Finds,
    /// It is being registered.
    Registers,
    Open,
}

const STAGES: [Stage; 4] = [Stage::Waits, Stage::Finds, Stage::Registers, Stage::Open];

/// Follows the focus as request 20, as far as `stage`.
fn come_to(stage: Stage) -> Served {
    let mut served = Served::new(0);
    let node = served.focus(1);
    if stage == Stage::Waits {
        served.send(2, vec![read(&node)]);
        let cancel = served.bench.cancel(2, CancelReason::Withdrawn);
        served.input(Input::Core(cancel));
    }
    served.send(20, vec![follow(&node)]);
    if matches!(stage, Stage::Registers | Stage::Open) {
        let (worker, found) = served.bench.run(0).expect("a search");
        served.input(Input::Completed(worker, found));
    }
    if stage == Stage::Open {
        served.work();
    }
    // The batch the reading worker is given, and the follow's registration
    // once it has found its element.
    let given = match stage {
        Stage::Waits => vec![reads(Given::Steps(2))],
        Stage::Finds => vec![reads(Given::Steps(20))],
        Stage::Registers | Stage::Open => {
            vec![reads(Given::Steps(20)), registers(Given::Register(20))]
        }
    };
    assert_eq!(served.bench.did(), given, "{stage:?}");
    served
}

/// A job given to the reading worker, or to the registering one.
const fn reads(job: Given) -> Did {
    Did::Gave(READING, job)
}

const fn registers(job: Given) -> Did {
    Did::Gave(REGISTERING, job)
}

#[test]
fn a_follow_goes_on_from_each_stage_until_it_is_open() {
    let stages = [
        vec![
            reads(Given::Steps(20)),
            // What the call for no one had read.
            reads(Given::Release(1, 0)),
            registers(Given::Register(20)),
        ],
        vec![registers(Given::Register(20))],
        vec![],
        vec![],
    ];
    for (stage, did) in STAGES.into_iter().zip(stages) {
        let mut served = come_to(stage);
        served.work();
        assert_eq!(served.bench.did(), did, "{stage:?}");
        served.heard(20, EventKind::UiaTextChanged);
        assert_eq!(
            shape(&served.bench.did()),
            ["sent 20 item", "Gave(1, Release(0, 1))"],
            "{stage:?}"
        );
    }
}

/// What is asked of its process as a follow is let go of, and then as each
/// job ends.
type LetGo = (Vec<Did>, Vec<Did>);

#[test]
fn a_dropped_follow_sends_nothing_at_any_stage() {
    let unregister = || registers(Given::Unregister(20));
    // A follow not yet registered owes no `Unregister`.
    let dropped = |finding: LetGo| -> [LetGo; 4] {
        [
            (vec![], vec![reads(Given::Release(1, 0))]),
            finding,
            (vec![], vec![unregister()]),
            (vec![unregister()], vec![]),
        ]
    };
    let withdrawn = (vec![], vec![reads(Given::Release(0, 1))]);
    let abandoned = Did::Logged("an abandoned worker's answer");
    let stopped = (
        vec![Did::Started(NEXT), Did::Abandoned(READING)],
        vec![Did::Ended(READING), abandoned],
    );
    for (reason, finding) in [
        (CancelReason::Withdrawn, withdrawn),
        (CancelReason::ForegroundStop, stopped),
    ] {
        for (stage, (at_once, then)) in STAGES.into_iter().zip(dropped(finding)) {
            let mut served = come_to(stage);
            let cancel = served.bench.cancel(20, reason);
            served.input(Input::Core(cancel));
            assert_eq!(served.bench.did(), at_once, "{reason:?} {stage:?}");
            served.work();
            assert_eq!(served.bench.did(), then, "{reason:?} {stage:?}");
        }
    }
}

#[test]
fn a_follow_ends_once_as_its_window_goes_at_any_stage() {
    let over = || {
        let over = Outcome::Ended(EndReason::FollowEnded);
        Did::Sent(ended(request(20), over))
    };
    let unregister = || registers(Given::Unregister(20));
    let node = || reads(Given::Release(1, 0));
    let found = || reads(Given::Release(0, 1));
    // A follow not yet registered owes no `Unregister`.
    let stages: [LetGo; 4] = [
        (
            vec![over()],
            // The first is what the call for no one had read.
            vec![reads(Given::Steps(20)), node(), node(), found()],
        ),
        (vec![over()], vec![node(), found()]),
        (vec![over(), node()], vec![unregister()]),
        (vec![over(), node(), unregister()], vec![]),
    ];
    for (stage, (at_once, then)) in STAGES.into_iter().zip(stages) {
        let mut served = come_to(stage);
        served.input(Input::Destroyed(WindowHandle(31)));
        assert_eq!(served.bench.did(), at_once, "{stage:?}");
        served.work();
        assert_eq!(served.bench.did(), then, "{stage:?}");
    }
}

/// A follow of an MSAA object registers nothing, since the listener hears
/// its events, so its cancel owes no `Unregister`.
#[test]
fn a_cancelled_follow_of_an_msaa_object_unregisters_nothing() {
    let mut served = Served::new(0);
    let window = Op::Read(BatchStep::boxed(Read {
        subject: Subject::Window {
            which: WindowOf::Handle(WindowHandle(31)),
            backend: Backend::Msaa,
            visible: false,
        },
        set: Vec::new(),
    }));
    let done = served.ask(1, vec![window]);
    let [Done::Read(read)] = done.as_slice() else {
        panic!("{done:?}");
    };
    served.follow(20, &read.node);
    assert_eq!(served.bench.registered().count(), 0);
    // Open: it was sent no ending.
    assert_eq!(shape(&served.bench.did()), ["Gave(0, Steps(20))"]);
    let cancel = served.bench.cancel(20, CancelReason::Withdrawn);
    served.input(Input::Core(cancel));
    served.work();
    assert_eq!(served.bench.did(), []);
}

#[test]
fn a_follow_that_cannot_be_registered_ends() {
    let mut served = come_to(Stage::Registers);
    let (worker, _) = served.bench.run(0).expect("a registration");
    let failed = Worked::Registered(request(20), Err(CallError::Failed));
    served.input(Input::Completed(worker, failed));
    let over = Outcome::Ended(EndReason::FollowEnded);
    assert_eq!(
        served.bench.did(),
        [
            Did::Sent(ended(request(20), over)),
            registers(Given::Unregister(20))
        ]
    );
}

#[test]
fn a_follow_whose_node_has_gone_ends_as_not_there() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.input(Input::Destroyed(WindowHandle(31)));
    served.work();
    assert_eq!(shape(&served.bench.did()), ["Gave(0, Release(1, 0))"]);
    served.follow(20, &node);
    let gone = Did::Sent(ended(request(20), Outcome::NotThere));
    assert_eq!(served.bench.did(), [reads(Given::Steps(20)), gone]);
    // It has no record left to end.
    served.input(Input::Destroyed(WindowHandle(31)));
    assert_eq!(served.bench.did(), []);
}

#[test]
fn an_outpost_follows_no_desktop() {
    let desktop = Followed::Desktop {
        filters: Filters::default(),
    };
    let follow = |of| vec![Op::Follow(BatchStep::boxed(Follow { of }))];
    let mut served = Served::new(0);
    served.send(1, follow(desktop));
    let refused = Outcome::Refused(Refusal::Unsupported);
    assert_eq!(served.bench.did(), [Did::Sent(ended(request(1), refused))]);
    served.send(2, follow(Followed::Filters(Filters::default())));
    let refused = StepOutcome::Refused(StepRefusal::Unsupported);
    assert_eq!(served.bench.did(), [Did::Sent(result(request(2), refused))]);
}

#[test]
fn sixty_four_messages_wait_to_be_stepped_at_most() {
    let (mut served, node) = following();
    // The read of the node was answered first.
    for _ in 1..64 {
        served.heard(20, EventKind::UiaPropertyChanged);
    }
    let did = [
        &["sent 20 item"][..],
        &["Gave(1, Release(0, 1))"][..],
        &["sent 20 item"; 62][..],
    ]
    .concat();
    assert_eq!(shape(&served.bench.did()), did);
    served.heard(20, EventKind::UiaTextChanged);
    served.heard(20, EventKind::UiaTextSelectionChanged);
    // The newer of a kind replaces the older, and comes last.
    served.heard(20, EventKind::UiaTextChanged);
    assert_eq!(shape(&served.bench.did()), [""; 0]);
    let ack = served.bench.hold(1, &[node]);
    served.input(Input::Core(ack));
    let kind = |answer: &Answer| match &answer.part {
        Part::Item {
            item: Item::Event(tell),
            ..
        } => tell.kind,
        part => panic!("{part:?}"),
    };
    // The kinds told, and every other effect.
    let kinds = |served: &mut Served| {
        let (sent, rest) = served.bench.sent_and();
        (sent.iter().map(kind).collect::<Vec<_>>(), shape(&rest))
    };
    let selection = EventKind::UiaTextSelectionChanged;
    assert_eq!(kinds(&mut served), (vec![selection], Vec::new()));
    let ack = served.bench.hold(3, &[node]);
    served.input(Input::Core(ack));
    let changed = EventKind::UiaTextChanged;
    assert_eq!(kinds(&mut served), (vec![changed], Vec::new()));
}

/// A barrier's answer says that all before it is sent.
#[test]
fn an_event_replaces_none_from_before_a_barriers_answer() {
    let (mut served, node) = following();
    for _ in 1..64 {
        served.heard(20, EventKind::UiaPropertyChanged);
    }
    served.heard(20, EventKind::UiaTextChanged);
    served.work();
    served.send(2, vec![Barrier {}.into()]);
    served.heard(20, EventKind::UiaTextChanged);
    let did = [
        &["sent 20 item"][..],
        &["Gave(1, Release(0, 1))"][..],
        &["sent 20 item"; 62][..],
        &["Gave(1, Release(0, 1))"; 64][..],
    ]
    .concat();
    assert_eq!(shape(&served.bench.did()), did);
    let ack = served.bench.hold(64, &[node]);
    served.input(Input::Core(ack));
    let sent = served.bench.sent().into_iter();
    let numbers: Vec<_> = sent.map(|answer| answer.number).collect();
    assert_eq!(numbers, [20, 2, 20].map(request));
}

#[test]
fn a_barrier_waits_for_a_read_and_a_registration_and_a_ping_for_nothing() {
    let mut served = Served::new(0);
    let node = served.focus(5);
    served.send(20, vec![follow(&node)]);
    assert_eq!(shape(&served.bench.did()), ["Gave(0, Steps(20))"]);
    served.send(2, vec![Barrier {}.into()]);
    served.send(3, vec![Ping {}.into()]);
    assert_eq!(served.bench.did(), [answered(3, vitals(0))]);
    let (worker, read) = served.bench.run(0).expect("a read");
    served.input(Input::Completed(worker, read));
    assert_eq!(
        served.bench.did(),
        [Did::Gave(REGISTERING, Given::Register(20))]
    );
    served.work();
    assert_eq!(served.bench.did(), [answered(2, Done::Barrier(()))]);
}

#[test]
fn a_barrier_waits_for_no_cancelled_call_and_releases_what_it_held_once_cancelled() {
    let mut served = Served::new(0);
    served.send(1, vec![focus(), Barrier {}.into()]);
    served.send(2, vec![focus()]);
    let (worker, read) = served.bench.run(0).expect("a read");
    served.input(Input::Completed(worker, read));
    served.send(3, vec![Barrier {}.into()]);
    assert_eq!(
        shape(&served.bench.did()),
        ["Gave(0, Steps(1))", "Gave(0, Steps(2))"]
    );
    let cancel = |served: &mut Served, number| {
        let cancel = served.bench.cancel(number, CancelReason::Withdrawn);
        served.input(Input::Core(cancel));
        served.bench.did()
    };
    assert_eq!(cancel(&mut served, 1), []);
    assert_eq!(cancel(&mut served, 2), [answered(3, Done::Barrier(()))]);
    served.work();
    // What each had read.
    let released = || Did::Gave(READING, Given::Release(1, 0));
    assert_eq!(served.bench.did(), [released(), released()]);
}

#[test]
fn a_batch_answers_once_its_steps_are_done() {
    let mut served = Served::new(0);
    let node = served.focus(5);
    assert_eq!(served.bench.did(), []);
    let steps = vec![Ping {}.into(), read(&node)];
    served.send(1, steps);
    served.input(Input::Stalled(true));
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(1))]);
    served.work();
    let done = served.bench.result(1);
    let [pinged, Done::Read(read)] = done.as_slice() else {
        panic!("{done:?}");
    };
    assert_eq!(text(pinged), text(&vitals(0)));
    // The reading worker names the object again, by its next number.
    assert_eq!(
        node.id(),
        Id::mint(
            Keeper::Worker(verbatim_model::peer::WorkerId::mint(READING)),
            0
        )
    );
    assert_eq!(
        read.node.id(),
        Id::mint(
            Keeper::Worker(verbatim_model::peer::WorkerId::mint(READING)),
            1
        )
    );
}

/// The rig's own check: an effect never taken fails the test at its end.
/// One taken and discarded is refused when the test is built, since the
/// bench's `did` must be used.
#[test]
#[should_panic(expected = "effects never taken: [Gave(0, Steps(1))]")]
fn an_effect_never_taken_fails_the_test() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
}
