//! The protocol's rules for an outpost, each effect asserted: the test is
//! its Core, its workers and its registration thread.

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

use served::{
    Did, Given, NEXT, NODE_WINDOW, READING, Served, answered, element, ending, ending_worked,
    failed, focus, followed, found, gave, hang, idle, kept_by, kept_by_root, missing, node_read,
    pong, read, told,
};
use verbatim_model::WindowHandle;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Missing, StepOutcome, StepRefusal};
use verbatim_model::peer::fixtures::{request, text, window_of_class};
use verbatim_model::peer::{
    Answer, AppFailure, CancelReason, Failure, FromOutpost, IdRef, Node, Outcome, OutpostAsk,
    OutpostResult,
};
use verbatim_model::request::FollowGroup;
use verbatim_outpost_logic_rewrite::Input;
use verbatim_reader_rules_rewrite::execute::Unanswered;
use verbatim_reader_rules_rewrite::platform::CallError;
use verbatim_reader_rules_rewrite::rig::Element;

/// The focus, read by request 1 as the reading worker's first object,
/// followed as request 20.
fn following() -> (Served, IdRef<Node>) {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.followed(20, &node);
    (served, node)
}

/// A caret event's element is kept in the window of the node its follow
/// follows, in which Core may read its caret.
#[test]
fn a_caret_events_element_is_kept_in_its_nodes_window() {
    let (mut served, node) = following();
    let caret = EventKind::UiaTextSelectionChanged;
    served.heard(20, caret);
    // The token's reference carries the node's window.
    assert_eq!(served.did(), [told(20, caret, 0, element(0))]);
    let ids = [(node.id(), false), (kept_by_root(0), false)];
    assert_eq!(served.outpost.dump().ids, ids);
}

/// A follow registers each element its opening found with the nearest
/// window the worker read, which its callbacks judge its events by, so
/// that they make no call into the application to find it: here a window
/// other than the node's own.
#[test]
fn a_follow_registers_each_element_with_the_window_its_opening_found() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.follow(20, &node);
    assert_eq!(served.did(), [gave(READING, Given::Open(20))]);
    served.open(20, Ok(vec![("save", 34)]));
    assert_eq!(served.did(), [Did::Registers(20)]);
    let registration = served.registration(20);
    let save = ("save", WindowHandle(34), FollowGroup::Base);
    assert_eq!(registration, [save]);
    served.registered(20, Ok(()));
    assert_eq!(served.did(), []);
}

/// An object an answer brought is kept until Core has stepped that answer
/// and names it no more, then released by the worker that keeps it.
#[test]
fn an_element_is_kept_until_core_has_its_id_and_names_it_no_more() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    // Core has not stepped the answer that brought it.
    served.hold(0, &[]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.dump().ids, [(node.id(), false)]);
    served.hold(1, &[node.id()]);
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.dump().ids, [(node.id(), false)]);
    served.hold(1, &[]);
    assert_eq!(served.did(), [gave(READING, Given::Release(1, 0))]);
    assert_eq!(served.outpost.dump().ids, []);
    assert_eq!(served.release(), (vec![node.id()], vec![]));
    assert_eq!(served.did(), []);
}

/// A step whose call into the application failed is answered on the pipe
/// with the failure's kind, which Core logs with the job that gives up
/// (`books/dev/src/reference/crates/verbatim-model.md`, "The rewrite's messages").
#[test]
fn a_failed_step_is_answered_with_its_kind() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let why = Failure::Call(AppFailure::TimedOut);
    served.steps(1, vec![failed(why)]);
    assert_eq!(served.did(), [answered(1, vec![StepOutcome::Failed(why)])]);
}

#[test]
fn a_cancelled_batch_that_waits_is_dropped() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    served.send(2, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    served.cancel(2, CancelReason::Withdrawn);
    assert_eq!(served.did(), []);
    // Only the first batch is given to a worker and answered.
    served.steps(1, vec![found(kept_by(READING, 0))]);
    let read = StepOutcome::Done(Done::Read(node_read(kept_by(READING, 0))));
    assert_eq!(served.did(), [answered(1, vec![read])]);
    assert_eq!(served.desk.waiting(), 0);
}

#[test]
fn a_cancelled_batch_that_runs_releases_what_it_brought_and_is_not_answered() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    served.cancel(1, CancelReason::Withdrawn);
    assert_eq!(served.did(), []);
    served.steps(1, vec![found(kept_by(READING, 0))]);
    assert_eq!(served.did(), [gave(READING, Given::Release(1, 0))]);
    assert_eq!(served.release(), (vec![kept_by(READING, 0)], vec![]));
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.dump().ids, []);
}

#[test]
fn a_foreground_stop_abandons_the_worker_and_loses_its_elements() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.send(2, vec![read(&node)]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(2))]);
    let late = served.job();
    served.send(3, vec![read(&node)]);
    assert_eq!(served.did(), []);
    served.cancel(2, CancelReason::ForegroundStop);
    // What waited goes to the new worker, which has no such element.
    assert_eq!(
        served.did(),
        [
            Did::Started(NEXT),
            Did::Abandoned(READING),
            gave(NEXT, Given::Steps(3))
        ]
    );
    assert_eq!(served.outpost.dump().ids, [(node.id(), true)]);
    served.steps(3, vec![missing(Missing::Id)]);
    let not_there = StepOutcome::NotThere(Missing::Id);
    assert_eq!(served.did(), [answered(3, vec![not_there])]);

    let both = |served: &mut Served, number| {
        // The root answers both, with no job.
        served.ask_for(number, OutpostAsk::Ping);
        served.ask_for(number + 100, OutpostAsk::Barrier);
        served.did()
    };
    assert_eq!(both(&mut served, 4), [pong(4, false, 1), idle(104)]);
    served.ran(late, 2, vec![found(kept_by(READING, 1))]);
    assert_eq!(
        served.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
    assert_eq!(both(&mut served, 5), [pong(5, false, 0), idle(105)]);

    served.hold(1, &[]);
    // Its record goes, and no worker is asked to release it.
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.dump().ids, []);
}

#[test]
fn a_foreground_stop_abandons_the_worker_of_a_request_withdrawn_before() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    served.send(2, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let late = served.job();
    served.cancel(1, CancelReason::Withdrawn);
    assert_eq!(served.did(), []);
    // The waiting batch is taken back, and abandons nothing.
    served.cancel(2, CancelReason::ForegroundStop);
    assert_eq!(served.did(), []);
    served.cancel(1, CancelReason::ForegroundStop);
    assert_eq!(served.did(), [Did::Started(NEXT), Did::Abandoned(READING)]);
    served.send(3, vec![focus()]);
    assert_eq!(served.did(), [gave(NEXT, Given::Steps(3))]);
    served.steps(3, vec![found(kept_by(NEXT, 0))]);
    let read = StepOutcome::Done(Done::Read(node_read(kept_by(NEXT, 0))));
    assert_eq!(served.did(), [answered(3, vec![read])]);
    served.ran(late, 1, vec![found(kept_by(READING, 0))]);
    assert_eq!(
        served.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
}

/// Each event of a hung window is told after its window's report, as far
/// as Core's window of 64 unstepped messages allows; those that wait are
/// replaced by newer ones of their kind.
#[test]
fn a_hung_window_is_reported_and_its_event_told() {
    let (mut served, node) = following();
    let facts = window_of_class(NODE_WINDOW, "RICHEDIT50W");
    let changed = EventKind::UiaTextChanged;
    // The read's answer was the first message; 63 more fit.
    for heard in 1..=70 {
        served.heard_of(20, changed, Some(facts.clone()));
        let mut did = Vec::new();
        if heard <= 32 {
            did.push(hang(20, 0, &facts));
        }
        if heard <= 31 {
            did.push(told(20, changed, 0, followed()));
        }
        // Its element is released on the reading worker.
        did.push(gave(READING, Given::Release(0, 1)));
        assert_eq!(served.did(), did, "event {heard}");
        assert_eq!(served.release(), (vec![], vec!["document"]));
        assert_eq!(served.did(), []);
    }
    served.hold(64, &[node.id()]);
    let last = [hang(20, 0, &facts), told(20, changed, 0, followed())];
    assert_eq!(served.did(), last);
}

#[test]
fn a_follow_tells_its_events() {
    let (mut served, _) = following();
    let changed = EventKind::UiaTextChanged;
    served.heard(20, changed);
    let release = gave(READING, Given::Release(0, 1));
    assert_eq!(served.did(), [told(20, changed, 0, followed()), release]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
    assert_eq!(served.did(), []);
}

#[test]
fn a_cancelled_follow_tells_no_more() {
    let (mut served, _) = following();
    served.cancel(20, CancelReason::Withdrawn);
    assert_eq!(served.did(), [Did::Unregisters(20)]);
    served.unregistered(20);
    served.heard(20, EventKind::UiaTextChanged);
    // Its element is released on the reading worker.
    assert_eq!(
        served.did(),
        [
            Did::Logged("an event of a follow that has ended"),
            gave(READING, Given::Release(0, 1))
        ]
    );
    assert_eq!(served.release(), (vec![], vec!["document"]));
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

/// A follow, as request 20, of the focus read by request 1, as far as
/// `stage`, with the job of request 2 its reading worker runs for no one
/// when it waits.
fn come_to(
    stage: Stage,
) -> (
    Served,
    Option<verbatim_reader_rules_rewrite::rig::Taken<FromOutpost>>,
) {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    let mut running = None;
    if stage == Stage::Waits {
        served.send(2, vec![read(&node)]);
        assert_eq!(served.did(), [gave(READING, Given::Steps(2))]);
        running = Some(served.job());
        served.cancel(2, CancelReason::Withdrawn);
        assert_eq!(served.did(), []);
    }
    served.follow(20, &node);
    let given = match stage {
        Stage::Waits => vec![],
        Stage::Finds | Stage::Registers | Stage::Open => {
            vec![gave(READING, Given::Open(20))]
        }
    };
    assert_eq!(served.did(), given, "{stage:?}");
    if matches!(stage, Stage::Finds | Stage::Registers | Stage::Open) {
        running = Some(served.job());
    }
    if matches!(stage, Stage::Registers | Stage::Open) {
        let taken = running.take().expect("the opening");
        let outcome = Served::opened(taken.job, 20, Ok(vec![("document", NODE_WINDOW)]));
        served.complete(taken.worker, outcome);
        assert_eq!(served.did(), [Did::Registers(20)], "{stage:?}");
    }
    if stage == Stage::Open {
        served.register(20);
        assert_eq!(served.did(), [], "{stage:?}");
    }
    (served, running)
}

#[test]
fn a_follow_goes_on_from_each_stage_until_it_is_open() {
    for stage in STAGES {
        let (mut served, running) = come_to(stage);
        match stage {
            Stage::Waits => {
                let running = running.expect("the call for no one");
                served.ran(running, 2, vec![found(kept_by(READING, 1))]);
                assert_eq!(served.did(), [gave(READING, Given::Open(20))]);
                served.open(20, Ok(vec![("document", NODE_WINDOW)]));
                // What the call for no one had read is released next.
                let release = gave(READING, Given::Release(1, 0));
                assert_eq!(served.did(), [Did::Registers(20), release]);
                assert_eq!(served.release(), (vec![kept_by(READING, 1)], vec![]));
                served.register(20);
            }
            Stage::Finds => {
                let running = running.expect("the opening");
                let outcome = Served::opened(running.job, 20, Ok(vec![("document", NODE_WINDOW)]));
                served.complete(running.worker, outcome);
                assert_eq!(served.did(), [Did::Registers(20)]);
                served.register(20);
            }
            Stage::Registers => served.register(20),
            Stage::Open => {}
        }
        assert_eq!(served.did(), [], "{stage:?}");
        let changed = EventKind::UiaTextChanged;
        served.heard(20, changed);
        let release = gave(READING, Given::Release(0, 1));
        let did = [told(20, changed, 0, followed()), release];
        assert_eq!(served.did(), did, "{stage:?}");
        assert_eq!(served.release(), (vec![], vec!["document"]));
    }
}

#[test]
fn a_dropped_follow_sends_nothing_at_any_stage() {
    let abandoned = || Did::Logged("an abandoned worker's answer");
    for reason in [CancelReason::Withdrawn, CancelReason::ForegroundStop] {
        for stage in STAGES {
            let (mut served, running) = come_to(stage);
            served.cancel(20, reason);
            let at_once = match (stage, reason) {
                // A follow not yet registered owes no `Unregister`, and its
                // opening that waits is taken back.
                (Stage::Waits, _) | (Stage::Finds, CancelReason::Withdrawn) => vec![],
                // The opening runs, so a foreground stop abandons it.
                (Stage::Finds, CancelReason::ForegroundStop) => {
                    vec![Did::Started(NEXT), Did::Abandoned(READING)]
                }
                // One being registered owes it at once, which the
                // registration thread makes after the registration.
                (Stage::Registers | Stage::Open, _) => vec![Did::Unregisters(20)],
            };
            assert_eq!(served.did(), at_once, "{reason:?} {stage:?}");
            match stage {
                Stage::Waits => {
                    let running = running.expect("the call for no one");
                    served.ran(running, 2, vec![found(kept_by(READING, 1))]);
                    let release = gave(READING, Given::Release(1, 0));
                    assert_eq!(served.did(), [release], "{reason:?}");
                    assert_eq!(served.release(), (vec![kept_by(READING, 1)], vec![]));
                }
                Stage::Finds => {
                    let running = running.expect("the opening");
                    let found = Ok(vec![("document", NODE_WINDOW)]);
                    let outcome = Served::opened(running.job, 20, found);
                    served.complete(running.worker, outcome);
                    // What it found is released by the worker, or with the
                    // abandoned worker as it ends.
                    let then = match reason {
                        CancelReason::Withdrawn => vec![gave(READING, Given::Release(0, 1))],
                        CancelReason::ForegroundStop => vec![Did::Ended(READING), abandoned()],
                    };
                    assert_eq!(served.did(), then, "{reason:?}");
                    if reason == CancelReason::Withdrawn {
                        assert_eq!(served.release(), (vec![], vec!["document"]));
                    }
                }
                Stage::Registers => {
                    let _ = served.registration(20);
                    served.unregistered(20);
                    served.registered(20, Ok(()));
                }
                Stage::Open => served.unregistered(20),
            }
            assert_eq!(served.did(), [], "{reason:?} {stage:?}");
        }
    }
}

/// A follow of an MSAA object registers nothing, since the listener hears
/// its events, so its cancel owes no `Unregister`.
#[test]
fn a_cancelled_follow_of_an_msaa_object_unregisters_nothing() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.follow(20, &node);
    assert_eq!(served.did(), [gave(READING, Given::Open(20))]);
    served.open(20, Ok(vec![]));
    // Open: it was sent no ending, and a barrier waits for nothing.
    assert_eq!(served.did(), []);
    served.ask_for(2, OutpostAsk::Barrier);
    assert_eq!(served.did(), [idle(2)]);
    served.cancel(20, CancelReason::Withdrawn);
    assert_eq!(served.did(), []);
}

/// A registration's answer is given once, while it is made: a second, for
/// a follow open already, is a defect, logged and dropped.
#[test]
fn a_second_answer_to_a_registration_is_a_defect() {
    let (mut served, _) = come_to(Stage::Open);
    served.registered(20, Ok(()));
    let twice = "a registration's answer for no registration";
    assert_eq!(served.did(), [Did::Defect(twice)]);
}

/// A registration that failed ends its follow, which owes its removal: even
/// one that failed may have registered some of its elements.
#[test]
fn a_follow_that_cannot_be_registered_ends() {
    let failed = CallError::Failed(AppFailure::TimedOut);
    for error in [
        CallError::Gone,
        failed,
        CallError::Refused,
        CallError::Defect,
    ] {
        let (mut served, _) = come_to(Stage::Registers);
        let _ = served.registration(20);
        served.registered(20, Err(error));
        let over = ending(20, Outcome::Ended);
        assert_eq!(served.did(), [Did::Unregisters(20), over], "{error:?}");
        served.unregistered(20);
        // It has no record left to end.
        served.cancel(20, CancelReason::Withdrawn);
        assert_eq!(served.did(), [], "{error:?}");
    }
}

/// A follow lasts until Core withdraws it, as Core's next focus does: the
/// outpost hears nothing of its window's end, and is due for nothing
/// (`docs/design/protocol.md`, change 8).
#[test]
fn a_follow_lasts_until_it_is_withdrawn() {
    let (mut served, _) = following();
    assert_eq!(served.outpost.next_due(), None);
    served.now = 500_000;
    served.input(Input::Due);
    assert_eq!(served.did(), []);
    served.cancel(20, CancelReason::Withdrawn);
    assert_eq!(served.did(), [Did::Unregisters(20)]);
    served.unregistered(20);
}

/// A follow whose opening found nothing ends with why: "not there" for a
/// node Core's held view had let go of or that is gone, "refused" for one
/// refused, and "ended" for a call that failed.
#[test]
fn a_follow_whose_opening_finds_nothing_ends_by_why() {
    let whys = [
        (Unanswered::NotThere(Missing::Id), Outcome::NotThere),
        (Unanswered::NotThere(Missing::Object), Outcome::NotThere),
        (
            Unanswered::Refused(StepRefusal::Unsupported),
            Outcome::Refused,
        ),
        (
            Unanswered::Failed(Failure::Call(AppFailure::Unreadable)),
            Outcome::Ended,
        ),
        (Unanswered::Skipped, Outcome::Ended),
    ];
    for (why, outcome) in whys {
        let mut served = Served::new(0);
        let node = served.focused(1, kept_by(READING, 0));
        served.follow(20, &node);
        assert_eq!(served.did(), [gave(READING, Given::Open(20))]);
        let what = text(&why);
        served.open(20, Err(why));
        assert_eq!(served.did(), [ending_worked(20, outcome)], "{what}");
        // It has no record left to end.
        served.cancel(20, CancelReason::Withdrawn);
        assert_eq!(served.did(), [], "{what}");
    }
}

#[test]
fn sixty_four_messages_wait_to_be_stepped_at_most() {
    let (mut served, node) = following();
    let property = EventKind::UiaPropertyChanged;
    // The read of the node was answered first.
    for heard in 1..64 {
        served.heard(20, property);
        let release = gave(READING, Given::Release(0, 1));
        let did = [told(20, property, 0, followed()), release];
        assert_eq!(served.did(), did, "event {heard}");
        assert_eq!(served.release(), (vec![], vec!["document"]));
    }
    let (changed, caret) = (
        EventKind::UiaTextChanged,
        EventKind::UiaTextSelectionChanged,
    );
    served.heard(20, changed);
    assert_eq!(served.did(), [gave(READING, Given::Release(0, 1))]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
    // A caret event's element is kept, so none is released.
    served.heard(20, caret);
    assert_eq!(served.did(), []);
    // The newer of a kind replaces the older, and comes last.
    served.heard(20, changed);
    assert_eq!(served.did(), [gave(READING, Given::Release(0, 1))]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
    served.hold(1, &[node.id()]);
    assert_eq!(served.did(), [told(20, caret, 0, element(0))]);
    served.hold(3, &[node.id()]);
    assert_eq!(served.did(), [told(20, changed, 0, followed())]);
}

/// A barrier's answer says that all before it is sent, so no event is
/// replaced across it.
#[test]
fn an_event_replaces_none_from_before_a_barriers_answer() {
    let (mut served, node) = following();
    let (property, changed) = (EventKind::UiaPropertyChanged, EventKind::UiaTextChanged);
    for heard in 1..64 {
        served.heard(20, property);
        let release = gave(READING, Given::Release(0, 1));
        let did = [told(20, property, 0, followed()), release];
        assert_eq!(served.did(), did, "event {heard}");
        assert_eq!(served.release(), (vec![], vec!["document"]));
    }
    served.heard(20, changed);
    assert_eq!(served.did(), [gave(READING, Given::Release(0, 1))]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
    served.ask_for(2, OutpostAsk::Barrier);
    assert_eq!(served.did(), []);
    served.heard(20, changed);
    assert_eq!(served.did(), [gave(READING, Given::Release(0, 1))]);
    assert_eq!(served.release(), (vec![], vec!["document"]));
    served.hold(64, &[node.id()]);
    let sent = [
        told(20, changed, 0, followed()),
        idle(2),
        told(20, changed, 0, followed()),
    ];
    assert_eq!(served.did(), sent);
}

#[test]
fn a_barrier_waits_for_a_read_and_a_registration_and_a_ping_for_nothing() {
    let mut served = Served::new(0);
    let node = served.focused(5, kept_by(READING, 0));
    served.follow(20, &node);
    assert_eq!(served.did(), [gave(READING, Given::Open(20))]);
    served.ask_for(2, OutpostAsk::Barrier);
    served.ask_for(3, OutpostAsk::Ping);
    assert_eq!(served.did(), [pong(3, false, 0)]);
    served.open(20, Ok(vec![("document", NODE_WINDOW)]));
    assert_eq!(served.did(), [Did::Registers(20)]);
    served.register(20);
    assert_eq!(served.did(), [idle(2)]);
}

#[test]
fn a_barrier_waits_for_no_cancelled_call_and_releases_what_it_held_once_cancelled() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    served.send(2, vec![focus()]);
    served.ask_for(3, OutpostAsk::Barrier);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let running = served.job();
    served.cancel(2, CancelReason::Withdrawn);
    assert_eq!(served.did(), []);
    // The first runs, so the barrier waits for it until it is cancelled.
    served.cancel(1, CancelReason::Withdrawn);
    assert_eq!(served.did(), [idle(3)]);
    served.ran(running, 1, vec![found(kept_by(READING, 0))]);
    // What it had read.
    assert_eq!(served.did(), [gave(READING, Given::Release(1, 0))]);
    assert_eq!(served.release(), (vec![kept_by(READING, 0)], vec![]));
}

/// A batch is answered once its worker has every step's outcome, and a
/// thread that stalls is said by the next `Ping`.
#[test]
fn a_batch_answers_once_its_steps_are_done() {
    let mut served = Served::new(0);
    let node = served.focused(5, kept_by(READING, 0));
    served.send(1, vec![read(&node), focus()]);
    served.input(Input::Stalled(true));
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let (again, focus) = (kept_by(READING, 1), kept_by(READING, 2));
    served.steps(1, vec![found(again), found(focus)]);
    let read = |id| StepOutcome::Done(Done::Read(node_read(id)));
    assert_eq!(served.did(), [answered(1, vec![read(again), read(focus)])]);
    served.ask_for(2, OutpostAsk::Ping);
    assert_eq!(served.did(), [pong(2, true, 0)]);
}

/// The harness's own check: an effect never taken fails the test at its
/// end.
#[test]
#[should_panic(expected = "effects never taken: [Gave(0, Steps(1))]")]
fn an_effect_never_taken_fails_the_test() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
}

/// The harness's own check: a job given and never answered fails the test
/// at its end.
#[test]
#[should_panic(expected = "jobs never answered: 1 never taken")]
fn a_job_never_answered_fails_the_test() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
}

/// The harness's own check: a job taken and never answered fails the test
/// at its end.
#[test]
#[should_panic(expected = "jobs never answered: 0 never taken, and those of [")]
fn a_job_taken_and_never_answered_fails_the_test() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let _ = served.job();
}

/// The harness's own check: an ask of the process never taken fails the
/// test at its end.
#[test]
#[should_panic(expected = "asks never taken")]
fn an_ask_never_taken_fails_the_test() {
    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.follow(20, &node);
    assert_eq!(served.did(), [gave(READING, Given::Open(20))]);
    served.open(20, Ok(vec![("document", NODE_WINDOW)]));
    assert_eq!(served.did(), [Did::Registers(20)]);
}

/// An unassigned outpost answers more `Ping`s than its outbox's window of
/// 64 holds, as Core tells it how far it has handled its answers, since a
/// pool outpost waits for its program the whole run
/// (`docs/design/protocol.md`, change 3).
#[test]
fn an_unassigned_outpost_answers_more_pings_than_its_window_holds() {
    use std::num::NonZeroU64;
    use verbatim_model::peer::batch::Vitals;
    use verbatim_model::peer::{Handled, Position, Time, ToUnassignedOutpost};
    use verbatim_outpost_logic_rewrite::Outpost;
    use verbatim_reader_rules_rewrite::reader::Effect;

    let mut outpost = Outpost::<Element>::default();
    let started = outpost.step(Input::Due, Time(0));
    assert_eq!(text(&started), "[Start(WorkerId(0))]");
    let mut handled = Handled::NoneYet;
    for number in 1..=200 {
        let ping = ToUnassignedOutpost::Ping {
            number: request(number),
            deadline: None,
            handled,
        };
        let effects =
            outpost.unassigned(&ping, Time(0), verbatim_outpost_logic_rewrite::hold_nothing);
        let answer = FromOutpost::Answer(Answer {
            number: request(number),
            outcome: Outcome::Result(OutpostResult::Pong(Vitals {
                stalled: false,
                abandoned: 0,
            })),
            spent: verbatim_model::peer::Spent::NoWorker,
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
    use verbatim_model::peer::batch::Vitals;
    use verbatim_model::peer::fixtures::RUN;
    use verbatim_model::peer::{
        Ask, Assignment, Handled, HeldView, Time, ToAssignedOutpost, ToUnassignedOutpost,
    };
    use verbatim_outpost_logic_rewrite::{Outpost, Refused, Stage, Untaken, hold_nothing};
    use verbatim_reader_rules_rewrite::reader::Effect;

    let mut outpost = Outpost::<Element>::default();
    let started = outpost.step(Input::Due, Time(0));
    assert_eq!(text(&started), "[Start(WorkerId(0))]");
    // A `Ping`'s answer, `number`.
    let vitals = |number| {
        let outcome = Outcome::Result(OutpostResult::Pong(Vitals {
            stalled: false,
            abandoned: 0,
        }));
        let answer = FromOutpost::Answer(Answer {
            number: request(number),
            outcome,
            spent: verbatim_model::peer::Spent::NoWorker,
        });
        text(&[Effect::<Element, FromOutpost>::Send(answer)])
    };
    let asked = || {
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
        outpost.assigned(asked(), Time(0)).map(|_| ()),
        Err(Untaken(Stage::Unassigned))
    );
    let unassigned = ToUnassignedOutpost::Ping {
        number: request(2),
        deadline: None,
        handled: Handled::NoneYet,
    };
    let replies = outpost.unassigned(&unassigned, Time(0), hold_nothing);
    assert_eq!(text(&replies.expect("it takes a ping")), vitals(2));
    let assign = || ToUnassignedOutpost::Assign(Assignment { program: RUN });
    let assigned = outpost.unassigned(&assign(), Time(0), hold_nothing);
    assert_eq!(text(&assigned.expect("it takes its program")), "[]");
    assert_eq!(outpost.stage(), Stage::Assigned);
    assert_eq!(
        outpost
            .unassigned(&assign(), Time(0), hold_nothing)
            .map(|_| ()),
        Err(Refused::Untaken(Untaken(Stage::Assigned)))
    );
    let answered = outpost.assigned(asked(), Time(0));
    assert_eq!(text(&answered.expect("it takes a ping")), vitals(1));
}
