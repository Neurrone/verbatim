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

use served::{Served, focus, shape};
use verbatim_model::Pid;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::Time;
use verbatim_model::peer::batch::{
    BatchStep, Done, Missing, Op, Read, Related, Relation, Results, StepOutcome, Subject, Vitals,
    WindowOf,
};
use verbatim_model::peer::fixtures::{ended, outpost, request, result, text};
use verbatim_model::peer::{
    Answer, CancelReason, FromOutpost, Id, IdRef, Keeper, Outcome, OutpostAsk, OutpostResult, Told,
};
use verbatim_model::property::PropertyValues;
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{FollowGroup, MsaaIds};
use verbatim_model::tell::Payload;
use verbatim_model::tell::TellWindow;
use verbatim_model::{Backend, WindowHandle};
use verbatim_outpost_logic_rewrite::Input;
use verbatim_reader_rules_rewrite::bench::{Did, Given};
use verbatim_reader_rules_rewrite::event::{About, CheckedEvent, Programs, acceptance};
use verbatim_reader_rules_rewrite::platform::Transit;
use verbatim_reader_rules_rewrite::platform::{CallError, Platform};
use verbatim_reader_rules_rewrite::registration::Registered;
use verbatim_reader_rules_rewrite::worker::Outcome as WorkerOutcome;

/// The reading worker, and the first to replace it.
const READING: u64 = 0;
const NEXT: u64 = 1;

fn read(node: &IdRef) -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: node.into(),
        set: Vec::new(),
    }))
}

fn vitals(abandoned: u32) -> Vitals {
    Vitals {
        stalled: false,
        abandoned,
    }
}

/// The answer to request `number`, `outcome`.
fn answer(number: u64, outcome: OutpostResult) -> Did<FromOutpost> {
    let outcome = Outcome::Result(outcome);
    Did::Sent(FromOutpost::Answer(Answer {
        number: request(number),
        outcome,
    }))
}

/// A `Ping`'s answer.
fn pong(number: u64, abandoned: u32) -> Did<FromOutpost> {
    answer(number, OutpostResult::Pong(vitals(abandoned)))
}

/// A `Barrier`'s answer.
fn idle(number: u64) -> Did<FromOutpost> {
    answer(number, OutpostResult::Idle)
}

fn not_there(number: u64) -> Did<FromOutpost> {
    let missing = StepOutcome::NotThere(Missing::Id);
    Did::Sent(outpost(result(request(number), missing)))
}

/// A request's ending, other than its result.
fn ending(number: u64, outcome: Outcome<Results>) -> Did<FromOutpost> {
    Did::Sent(outpost(ended(request(number), outcome)))
}

/// Follows the focus, read by request 1, as request 20.
fn following() -> (Served, Id) {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.follow(20, &node);
    assert_eq!(
        shape(&served.bench.did()),
        ["Gave(0, Open(20))", "Registers(20)"]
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
    // The reading worker finds its element, and the registration thread
    // registers it.
    let opened = [Did::Gave(READING, Given::Open(20)), Did::Registers(20)];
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
    // The reading worker finds its element, and the registration thread
    // registers it.
    let opened = [Did::Gave(READING, Given::Open(20)), Did::Registers(20)];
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
        served.core(ack);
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
    served.core(cancel);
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
    served.core(cancel);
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
    served.core(cancel);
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
        // The root answers both, with no job.
        served.ask_for(number, OutpostAsk::Ping);
        served.ask_for(number + 100, OutpostAsk::Barrier);
        served.bench.did()
    };
    assert_eq!(both(&mut served, 4), [pong(4, 1), idle(104)]);
    served.input(Input::Completed(worker, late));
    assert_eq!(
        served.bench.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
    assert_eq!(both(&mut served, 5), [pong(5, 0), idle(105)]);

    let ack = served.bench.hold(1, &[]);
    served.core(ack);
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
        served.core(cancel);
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
        let told = sent.into_iter().map(|sent| match sent {
            FromOutpost::Event { tell, .. } => (tell.kind, tell.object),
            sent @ FromOutpost::Answer(_) => panic!("{sent:?}"),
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
    assert_eq!(rest, ["Gave(0, Release(0, 1))"]);
    let ack = served.bench.hold(64, &[node]);
    served.core(ack);
    let (then, rest) = reports(&mut served);
    assert_eq!(text(&then), text(&[report(), changed()]));
    assert_eq!(rest, [""; 0]);
}

#[test]
fn a_follow_tells_its_events() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    assert_eq!(served.bench.did(), []);
    served.follow(20, &node);
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Open(20)), Did::Registers(20),]
    );
    served.heard(20, EventKind::UiaTextChanged);
    let did = served.bench.did();
    let [Did::Sent(told), Did::Gave(READING, Given::Release(0, 1))] = did.as_slice() else {
        panic!("{did:?}");
    };
    let FromOutpost::Event { follow, tell } = told else {
        panic!("{told:?}");
    };
    assert_eq!(*follow, request(20));
    let runtime_id = RuntimeId(vec![42, 31]);
    assert_eq!(
        text(&(tell.kind, &tell.object)),
        text(&(EventKind::UiaTextChanged, Told::Followed { runtime_id }))
    );
    served.work();
    assert_eq!(served.bench.did(), []);
}

#[test]
fn a_cancelled_follow_tells_no_more() {
    let (mut served, _) = following();
    let cancel = served.bench.cancel(20, CancelReason::Withdrawn);
    served.core(cancel);
    assert_eq!(served.bench.did(), [Did::Unregisters(20)]);
    served.heard(20, EventKind::UiaTextChanged);
    // Its element is released on the reading worker.
    assert_eq!(
        served.bench.did(),
        [
            Did::Logged("an event of a follow that has ended"),
            Did::Gave(READING, Given::Release(0, 1))
        ]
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
        served.core(cancel);
    }
    served.follow_unworked(20, &node);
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
        Stage::Finds => vec![reads(Given::Open(20))],
        Stage::Registers | Stage::Open => {
            vec![reads(Given::Open(20)), Did::Registers(20)]
        }
    };
    assert_eq!(served.bench.did(), given, "{stage:?}");
    served
}

/// A job given to the reading worker.
const fn reads(job: Given) -> Did<FromOutpost> {
    Did::Gave(READING, job)
}

#[test]
fn a_follow_goes_on_from_each_stage_until_it_is_open() {
    let stages = [
        vec![
            reads(Given::Open(20)),
            Did::Registers(20),
            // What the call for no one had read.
            reads(Given::Release(1, 0)),
        ],
        vec![Did::Registers(20)],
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
            ["sent 20 item", "Gave(0, Release(0, 1))"],
            "{stage:?}"
        );
    }
}

/// What is asked of its process as a follow is let go of, and then as each
/// job ends.
type LetGo = (Vec<Did<FromOutpost>>, Vec<Did<FromOutpost>>);

#[test]
fn a_dropped_follow_sends_nothing_at_any_stage() {
    let unregister = || Did::Unregisters(20);
    // A follow not yet registered owes no `Unregister`; one being
    // registered owes it at once, which the registration thread makes after
    // the registration.
    let dropped = |finding: LetGo| -> [LetGo; 4] {
        [
            (vec![], vec![reads(Given::Release(1, 0))]),
            finding,
            (vec![unregister()], vec![]),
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
            served.core(cancel);
            assert_eq!(served.bench.did(), at_once, "{reason:?} {stage:?}");
            served.work();
            assert_eq!(served.bench.did(), then, "{reason:?} {stage:?}");
        }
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
    assert_eq!(shape(&served.bench.did()), ["Gave(0, Open(20))"]);
    let cancel = served.bench.cancel(20, CancelReason::Withdrawn);
    served.core(cancel);
    served.work();
    assert_eq!(served.bench.did(), []);
}

/// The desktop's registration answer, which the outpost never asks for, is
/// a defect, logged and dropped, and the follow's registration stays owed.
#[test]
fn the_desktops_registration_is_a_defect() {
    let mut served = come_to(Stage::Registers);
    served.input(Input::Registered(Registered::Desktop(Ok(()))));
    assert_eq!(
        served.bench.did(),
        [Did::Defect("the desktop's registration")]
    );
    served.work();
    assert_eq!(served.bench.did(), []);
    served.heard(20, EventKind::UiaTextChanged);
    let told = ["sent 20 item", "Gave(0, Release(0, 1))"];
    assert_eq!(shape(&served.bench.did()), told);
}

/// An event check's outcome, the listener's, which the outpost gives no job
/// for, is a defect, logged and dropped, its element released.
#[test]
fn the_listeners_outcome_is_a_defect() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    served.send(2, vec![read(&node)]);
    let (worker, _) = served.bench.run(0).expect("a read");
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut platform = served.bench.platform(0);
    let element = platform.focused(&[]).expect("a focus");
    let checked = CheckedEvent {
        about: About {
            kind: EventKind::UiaFocus,
            process: Pid(8120),
            program: platform.program(Pid(8120)),
            at: Time(0),
            hung: None,
            cached: PropertyValues::default(),
            payload: Payload::None,
        },
        runtime_id: RuntimeId(vec![42, 31]),
        element: Transit::of(element),
        place: None,
        programs: Programs::new(),
        window: TellWindow::NoWindow,
        probe: None,
        keyboard_focus: None,
        kept: Vec::new(),
    };
    served.input(Input::Completed(
        worker,
        WorkerOutcome::Checked(Box::new(checked)),
    ));
    let listeners = Did::Defect("the listener's outcome");
    // Its element is released off the root's thread.
    let released = Did::ReleasesOnRegistration(1);
    assert_eq!(served.bench.did(), [listeners, released]);
}

/// A registration's answer is given once, while it is made: a second, for
/// a follow open already, is a defect, logged and dropped.
#[test]
fn a_second_answer_to_a_registration_is_a_defect() {
    let mut served = come_to(Stage::Open);
    served.input(Input::Registered(Registered::Follow(request(20), Ok(()))));
    let twice = "a registration's answer for no registration";
    assert_eq!(served.bench.did(), [Did::Defect(twice)]);
}

#[test]
fn a_follow_that_cannot_be_registered_ends() {
    let mut served = come_to(Stage::Registers);
    let made = served.bench.register(0);
    assert_eq!(made, Some(Registered::Follow(request(20), Ok(()))));
    let failed = Registered::Follow(request(20), Err(CallError::Failed));
    served.input(Input::Registered(failed));
    let over = Outcome::Ended;
    assert_eq!(served.bench.did(), [Did::Unregisters(20), ending(20, over)]);
}

/// The document's element, gone with its window half a second on.
const DOCUMENT_GONE: &str = r#"{"gone":{"t":500000,"what":{"element":"document"}}}"#;

/// An element gone with its window answers "not there" at its next call,
/// and is released once Core's held view leaves it out
/// (`docs/design/protocol.md`, change 8).
#[test]
fn an_element_gone_with_its_window_is_not_there_and_released_by_the_held_view() {
    let mut served = Served::over(DOCUMENT_GONE, 0);
    let node = served.focus(1);
    served.now = 500_000;
    served.send(2, vec![read(&node)]);
    served.work();
    let missing = StepOutcome::NotThere(Missing::Object);
    let not_there = Did::Sent(outpost(result(request(2), missing)));
    assert_eq!(served.bench.did(), [reads(Given::Steps(2)), not_there]);
    let ack = served.bench.hold(2, &[]);
    served.core(ack);
    assert_eq!(served.bench.did(), [reads(Given::Release(1, 0))]);
}

/// A follow of an element gone with its window lasts until Core
/// withdraws it, as Core's next focus does: the outpost hears nothing of
/// the window's end (`docs/design/protocol.md`, change 8).
#[test]
fn a_follow_lasts_past_its_windows_end_until_it_is_withdrawn() {
    let mut served = Served::over(DOCUMENT_GONE, 0);
    let node = served.focus(1);
    served.follow(20, &node);
    assert_eq!(
        served.bench.did(),
        [reads(Given::Open(20)), Did::Registers(20)]
    );
    served.now = 500_000;
    served.due();
    assert_eq!(served.bench.did(), []);
    let cancel = served.bench.cancel(20, CancelReason::Withdrawn);
    served.core(cancel);
    assert_eq!(served.bench.did(), [Did::Unregisters(20)]);
}

/// A follow of a node whose element went with its window is registered as
/// any other, since UI Automation registers on a gone element with no
/// error (the API matrix's `ask_follow::gone`).
#[test]
fn a_follow_of_a_node_gone_with_its_window_is_registered() {
    let mut served = Served::over(DOCUMENT_GONE, 0);
    let node = served.focus(1);
    served.now = 500_000;
    served.follow(20, &node);
    assert_eq!(
        served.bench.did(),
        [reads(Given::Open(20)), Did::Registers(20)]
    );
    assert_eq!(served.bench.registered().count(), 1);
}

/// A follow of a node Core's held view has let go of ends "not there".
#[test]
fn a_follow_of_a_released_node_ends_as_not_there() {
    let mut served = Served::new(0);
    let node = served.focus(1);
    let ack = served.bench.hold(1, &[]);
    served.core(ack);
    assert_eq!(served.bench.did(), [reads(Given::Release(1, 0))]);
    served.work();
    served.follow(20, &node);
    let gone = ending(20, Outcome::NotThere);
    assert_eq!(served.bench.did(), [reads(Given::Open(20)), gone]);
    // It has no record left to end.
    let cancel = served.bench.cancel(20, CancelReason::Withdrawn);
    served.core(cancel);
    assert_eq!(served.bench.did(), []);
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
        &["Gave(0, Release(0, 1))"][..],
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
    served.core(ack);
    let kind = |sent: &FromOutpost| match sent {
        FromOutpost::Event { tell, .. } => tell.kind,
        sent @ FromOutpost::Answer(_) => panic!("{sent:?}"),
    };
    // The kinds told, and every other effect.
    let kinds = |served: &mut Served| {
        let (sent, rest) = served.bench.sent_and();
        (sent.iter().map(kind).collect::<Vec<_>>(), shape(&rest))
    };
    let selection = EventKind::UiaTextSelectionChanged;
    assert_eq!(kinds(&mut served), (vec![selection], Vec::new()));
    let ack = served.bench.hold(3, &[node]);
    served.core(ack);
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
    served.ask_for(2, OutpostAsk::Barrier);
    served.heard(20, EventKind::UiaTextChanged);
    let did = [
        &["sent 20 item"][..],
        &["Gave(0, Release(0, 1))"][..],
        &["sent 20 item"; 62][..],
        &["Gave(0, Release(0, 1))"; 64][..],
    ]
    .concat();
    assert_eq!(shape(&served.bench.did()), did);
    let ack = served.bench.hold(64, &[node]);
    served.core(ack);
    let sent = served.bench.sent().into_iter();
    let numbers: Vec<_> = sent.map(|sent| served::number_of(&sent)).collect();
    assert_eq!(numbers, [20, 2, 20].map(request));
}

#[test]
fn a_barrier_waits_for_a_read_and_a_registration_and_a_ping_for_nothing() {
    let mut served = Served::new(0);
    let node = served.focus(5);
    served.follow_unworked(20, &node);
    assert_eq!(shape(&served.bench.did()), ["Gave(0, Open(20))"]);
    served.ask_for(2, OutpostAsk::Barrier);
    served.ask_for(3, OutpostAsk::Ping);
    assert_eq!(served.bench.did(), [pong(3, 0)]);
    let (worker, read) = served.bench.run(0).expect("a read");
    served.input(Input::Completed(worker, read));
    assert_eq!(served.bench.did(), [Did::Registers(20)]);
    served.work();
    assert_eq!(served.bench.did(), [idle(2)]);
}

#[test]
fn a_barrier_waits_for_no_cancelled_call_and_releases_what_it_held_once_cancelled() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    served.send(2, vec![focus()]);
    served.ask_for(3, OutpostAsk::Barrier);
    assert_eq!(shape(&served.bench.did()), ["Gave(0, Steps(1))"]);
    let cancel = |served: &mut Served, number| {
        let cancel = served.bench.cancel(number, CancelReason::Withdrawn);
        served.core(cancel);
        served.bench.did()
    };
    assert_eq!(cancel(&mut served, 2), []);
    // The first runs, so the barrier waits for it until it is cancelled.
    assert_eq!(cancel(&mut served, 1), [idle(3)]);
    served.work();
    // What it had read.
    let released = || Did::Gave(READING, Given::Release(1, 0));
    assert_eq!(served.bench.did(), [released()]);
}

#[test]
fn a_batch_answers_once_its_steps_are_done() {
    let mut served = Served::new(0);
    let node = served.focus(5);
    assert_eq!(served.bench.did(), []);
    served.send(1, vec![read(&node)]);
    served.input(Input::Stalled(true));
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(1))]);
    served.work();
    let done = served.bench.result(1);
    let [Done::Read(read)] = done.as_slice() else {
        panic!("{done:?}");
    };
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

/// An unassigned outpost answers more `Ping`s than its outbox's window of
/// 64 holds, as Core tells it how far it has handled its answers, since a
/// pool outpost waits for its program the whole run
/// (`docs/design/protocol.md`, change 3).
#[test]
fn an_unassigned_outpost_answers_more_pings_than_its_window_holds() {
    use std::num::NonZeroU64;
    use verbatim_model::peer::{Handled, Position, Time, ToUnassignedOutpost};
    use verbatim_outpost_logic_rewrite::Outpost;
    use verbatim_reader_rules_rewrite::reader::Effect;
    use verbatim_reader_rules_rewrite::world::Element;

    let mut outpost = Outpost::<Element>::default();
    drop(outpost.step(Input::Due, Time(0)));
    let mut handled = Handled::NoneYet;
    for number in 1..=200 {
        let ping = ToUnassignedOutpost::Ping {
            number: request(number),
            deadline: None,
            handled,
        };
        let effects = outpost.unassigned(&ping, Time(0));
        let answer = FromOutpost::Answer(Answer {
            number: request(number),
            outcome: Outcome::Result(OutpostResult::Pong(vitals(0))),
        });
        let sent = [Effect::<Element, FromOutpost>::Send(answer)];
        let effects = effects.expect("it takes a ping");
        assert_eq!(text(&effects), text(&sent), "ping {number}");
        // Core handled each answer as it came.
        handled = Handled::Through(Position(NonZeroU64::new(number).expect("not 0")));
    }
}

/// An outpost takes each message by its state, and none its state cannot
/// take (`docs/design/protocol.md`, change 3): before its program only a
/// `Ping`, the window's acknowledgement and `Assign`, once; after it, only
/// requests, cancels and held views.
#[test]
fn an_outpost_takes_only_what_its_state_can() {
    use verbatim_model::peer::{
        Ask, Assignment, Handled, HeldView, Time, ToAssignedOutpost, ToUnassignedOutpost,
    };
    use verbatim_outpost_logic_rewrite::{Outpost, Stage, Untaken};
    use verbatim_reader_rules_rewrite::reader::Effect;
    use verbatim_reader_rules_rewrite::world::Element;

    let mut outpost = Outpost::<Element>::default();
    drop(outpost.step(Input::Due, Time(0)));
    let ping = || {
        ToAssignedOutpost::Ask(Ask {
            number: request(1),
            deadline: None,
            held: HeldView {
                handled: Handled::NoneYet,
                ids: std::collections::BTreeSet::new(),
            },
            ask: OutpostAsk::Ping,
        })
    };
    assert_eq!(
        outpost.assigned(ping(), Time(0)).map(|_| ()),
        Err(Untaken(Stage::Unassigned))
    );
    let unassigned_ping = ToUnassignedOutpost::Ping {
        number: request(2),
        deadline: None,
        handled: Handled::NoneYet,
    };
    let replies = outpost.unassigned(&unassigned_ping, Time(0));
    let answer = FromOutpost::Answer(Answer {
        number: request(2),
        outcome: Outcome::Result(OutpostResult::Pong(vitals(0))),
    });
    let sent = [Effect::<Element, FromOutpost>::Send(answer)];
    assert_eq!(text(&replies.expect("it takes a ping")), text(&sent));
    let assign = || {
        ToUnassignedOutpost::Assign(Assignment {
            program: served::PROGRAM,
        })
    };
    assert_eq!(outpost.unassigned(&assign(), Time(0)).map(|_| ()), Ok(()));
    assert_eq!(outpost.stage(), Stage::Assigned);
    assert_eq!(
        outpost.unassigned(&assign(), Time(0)).map(|_| ()),
        Err(Untaken(Stage::Assigned))
    );
    assert_eq!(outpost.assigned(ping(), Time(0)).map(|_| ()), Ok(()));
}
