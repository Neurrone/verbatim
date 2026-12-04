//! The protocol's rules for an outpost, each effect asserted.

mod served;

use served::{Served, focus, follow};
use verbatim_model::WindowHandle;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Barrier, Done, Following, Missing, Op, Ping, Read, Results, StepOutcome, Subject, Vitals,
};
use verbatim_model::peer::fixtures::{ended, request, result};
use verbatim_model::peer::{Answer, CancelReason, EndReason, Id, Item, Outcome, Part, Told};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::MsaaIds;
use verbatim_model::tell::TellWindow;
use verbatim_outpost_logic_rewrite::Input;
use verbatim_reader_rules_rewrite::bench::{Did, Given, named, place, step};
use verbatim_reader_rules_rewrite::event::acceptance;
use verbatim_reader_rules_rewrite::platform::Platform;

/// The reading worker, the registering one, and the first to replace one.
const READING: u64 = 0;
const REGISTERING: u64 = 1;
const NEXT: u64 = 2;

fn read(node: &Id) -> Op {
    Op::Read(Box::new(Read {
        subject: Subject::Node(named(node)),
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
    Did::Sent(result(request(number), Vec::new(), StepOutcome::Done(done)))
}

fn not_there(number: u64, node: Id) -> Did {
    Did::Sent(result(
        request(number),
        Vec::new(),
        StepOutcome::NotThere(Missing::Id(place(node))),
    ))
}

/// Follows the focus as request 20, told in a batch of number 1.
fn following() -> (Served, Id) {
    let mut served = Served::new(0);
    let steps = vec![step(focus()), step(follow(Subject::Focus, 20))];
    let (ids, done) = served.ask(1, &[], steps);
    assert_eq!(done[1], Done::Follow(Following::Opened));
    served.bench.did();
    (served, ids[0].id)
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
    assert_eq!(hold(&mut served, 1, &[node]), []);
    let released = [Did::Gave(READING, Given::Release(1, 0))];
    assert_eq!(hold(&mut served, 1, &[]), released);
    served.work();
    served.send(2, &[node], vec![step(read(&node))]);
    served.work();
    assert_eq!(
        served.bench.did(),
        [Did::Gave(READING, Given::Steps(2)), not_there(2, node)]
    );
}

#[test]
fn a_cancelled_batch_that_waits_is_dropped() {
    let mut served = Served::new(0);
    served.send(1, &[], vec![step(focus())]);
    served.send(2, &[], vec![step(focus())]);
    let cancel = served.bench.cancel(2, CancelReason::Withdrawn);
    served.input(Input::Core(cancel));
    served.work();
    let did = served.bench.did();
    let gave = |did: &Did| matches!(did, Did::Gave(_, Given::Steps(2)));
    assert!(!did.iter().any(gave), "{did:?}");
    let sent = did.iter().filter(|did| matches!(did, Did::Sent(_)));
    assert_eq!(sent.count(), 1);
}

#[test]
fn a_cancelled_batch_that_runs_releases_what_it_brought_and_is_not_answered() {
    let mut served = Served::new(0);
    served.send(1, &[], vec![step(focus())]);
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
    served.send(2, &[node], vec![step(read(&node))]);
    let (worker, late) = served.bench.run(0).expect("a job");
    served.bench.did();
    served.send(3, &[node], vec![step(read(&node))]);
    let cancel = served.bench.cancel(2, CancelReason::ForegroundStop);
    served.input(Input::Core(cancel));
    // What waited goes to the new worker, which has no such element.
    assert_eq!(
        served.bench.did(),
        [Did::Started(NEXT), Did::Gave(NEXT, Given::Steps(3))]
    );
    assert_eq!(served.outpost.dump().ids, [(node, true)]);
    served.work();
    assert_eq!(served.bench.did(), [not_there(3, node)]);

    let both = |served: &mut Served, number| {
        let steps = vec![step(Ping {}.into()), step(Barrier {}.into())];
        served.ask(number, &[], steps).1
    };
    assert_eq!(both(&mut served, 4), [vitals(1), Done::Barrier(())]);
    served.input(Input::Completed(worker, late));
    assert_eq!(
        served.bench.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
    assert_eq!(both(&mut served, 5), [vitals(0), Done::Barrier(())]);

    let ack = served.bench.hold(1, &[]);
    served.input(Input::Core(ack));
    // Its record goes, and no worker is asked to release it.
    assert_eq!(served.bench.did(), []);
    assert_eq!(served.outpost.dump().ids, []);
}

#[test]
fn a_foreground_stop_abandons_the_worker_of_a_request_withdrawn_before() {
    let mut served = Served::new(0);
    served.send(1, &[], vec![step(focus())]);
    served.send(2, &[], vec![step(focus())]);
    for (number, reason) in [
        (1, CancelReason::Withdrawn),
        (2, CancelReason::ForegroundStop),
        (1, CancelReason::ForegroundStop),
    ] {
        let cancel = served.bench.cancel(number, reason);
        served.input(Input::Core(cancel));
    }
    served.send(3, &[], vec![step(focus())]);
    assert_eq!(
        served.bench.did(),
        [
            Did::Gave(READING, Given::Steps(1)),
            Did::Started(NEXT),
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
    let reports = |served: &mut Served| {
        let sent = served.bench.sent().into_iter();
        let told = sent.filter_map(|answer| match answer.part {
            Part::Item {
                item: Item::Event(tell),
                ..
            } => Some((tell.kind, tell.object)),
            _ => None,
        });
        told.collect::<Vec<_>>()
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
    let first = reports(&mut served);
    assert_eq!(first.len(), 63);
    assert_eq!(first[..2], [report(), changed()]);
    let ack = served.bench.hold(64, &[node]);
    served.input(Input::Core(ack));
    assert_eq!(reports(&mut served), [report(), changed()]);
}

#[test]
fn a_follow_tells_its_events_until_its_window_goes() {
    let mut served = Served::new(0);
    let steps = vec![step(follow(Subject::Focus, 20))];
    served.send(1, &[], steps);
    served.work();
    let opened = StepOutcome::Done(Done::Follow(Following::Opened));
    assert_eq!(
        served.bench.did(),
        [
            Did::Gave(READING, Given::Steps(1)),
            Did::Sent(result(request(1), Vec::new(), opened)),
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
    assert_eq!(
        (tell.kind, &tell.object, tell.ids.as_slice()),
        (
            EventKind::UiaTextChanged,
            &Told::Followed {
                runtime_id: RuntimeId(vec![42, 31])
            },
            [].as_slice()
        )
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
}

#[test]
fn sixty_four_messages_wait_to_be_stepped_at_most() {
    let (mut served, node) = following();
    // The batch that opened the follow was the first.
    for _ in 1..64 {
        served.heard(20, EventKind::UiaPropertyChanged);
    }
    assert_eq!(served.bench.sent().len(), 63);
    served.heard(20, EventKind::UiaTextChanged);
    served.heard(20, EventKind::UiaTextSelectionChanged);
    // The newer of a kind replaces the older, and comes last.
    served.heard(20, EventKind::UiaTextChanged);
    assert_eq!(served.bench.sent(), []);
    let ack = served.bench.hold(1, &[node]);
    served.input(Input::Core(ack));
    let kind = |answer: &Answer| match &answer.part {
        Part::Item {
            item: Item::Event(tell),
            ..
        } => tell.kind,
        part => panic!("{part:?}"),
    };
    let kinds = |sent: Vec<Answer>| sent.iter().map(kind).collect::<Vec<_>>();
    let selection = EventKind::UiaTextSelectionChanged;
    assert_eq!(kinds(served.bench.sent()), [selection]);
    let ack = served.bench.hold(3, &[node]);
    served.input(Input::Core(ack));
    assert_eq!(kinds(served.bench.sent()), [EventKind::UiaTextChanged]);
}

#[test]
fn a_barrier_waits_for_a_read_and_a_registration_and_a_ping_for_nothing() {
    let mut served = Served::new(0);
    served.send(1, &[], vec![step(follow(Subject::Focus, 20))]);
    served.bench.did();
    served.send(2, &[], vec![step(Barrier {}.into())]);
    served.send(3, &[], vec![step(Ping {}.into())]);
    assert_eq!(served.bench.did(), [answered(3, vitals(0))]);
    let (worker, read) = served.bench.run(0).expect("a read");
    served.input(Input::Completed(worker, read));
    assert_eq!(
        served.bench.did(),
        [
            answered(1, Done::Follow(Following::Opened)),
            Did::Gave(REGISTERING, Given::Register(20)),
        ]
    );
    served.work();
    assert_eq!(served.bench.did(), [answered(2, Done::Barrier(()))]);
}

#[test]
fn a_barrier_waits_for_no_cancelled_call_and_releases_what_it_held_once_cancelled() {
    let mut served = Served::new(0);
    served.send(1, &[], vec![step(focus()), step(Barrier {}.into())]);
    served.send(2, &[], vec![step(focus())]);
    let (worker, read) = served.bench.run(0).expect("a read");
    served.input(Input::Completed(worker, read));
    served.send(3, &[], vec![step(Barrier {}.into())]);
    served.bench.did();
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
    let steps = vec![step(Ping {}.into()), step(follow(Subject::Focus, 20))];
    served.send(1, &[], steps);
    served.input(Input::Stalled(true));
    assert_eq!(served.bench.did(), [Did::Gave(READING, Given::Steps(1))]);
    served.work();
    let steps = vec![
        StepOutcome::Done(vitals(0)),
        StepOutcome::Done(Done::Follow(Following::Opened)),
    ];
    let results = Outcome::Result(Results {
        ids: Vec::new(),
        steps,
    });
    let sent = served.bench.sent();
    assert_eq!(sent, [ended(request(1), results)]);
}
