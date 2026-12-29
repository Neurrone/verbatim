//! The protocol's rules for an outpost, each effect asserted: the test is
//! its Core, its workers and its registration thread.

use crate::served::{
    Did, Given, NEXT, NODE_WINDOW, READING, Served, answered, element, ending, ending_worked,
    failed, focus, followed, found, gave, hang, idle, kept_by, kept_by_root, missing, node_read,
    pong, read, told,
};
use verbatim_model::objects::FollowGroup;
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::ToAssignedOutpost;
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome, StepRefusal};
use verbatim_protocol::peer::fixtures::{self, RUN, request, text, window_of_class};
use verbatim_protocol::peer::{
    Answer, AppFailure, AppName, CancelReason, Failure, FromOutpost, Outcome as Ending, OutpostAsk,
    OutpostResult, ProcessKey, Program, ReaderRef, UiaNode,
};
use verbatim_reader_rules::execute::Unanswered;
use verbatim_reader_rules::platform::{CallError, GoneBy};
use verbatim_reader_rules::rig::Element;
use verbatim_reader_rules::worker::{Job, Outcome, OutpostJob};
use verbatim_rule_types::{
    Applications, ForPrograms, FurtherFact, Matcher, ModuleName, Named, OrMissing, RuleId,
    RulesGeneration, WindowFact, WindowRule, WindowRules,
};

/// The focus, read by request 1 as the reading worker's first object,
/// followed as request 20.
fn following() -> (Served, ReaderRef<UiaNode>) {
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
    let save = ("save", WindowHandle::of::<34>(), FollowGroup::Base);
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
/// with the failure's kind, which Core logs with the job that gives up.
#[test]
fn a_failed_step_is_answered_with_its_kind() {
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let why = Failure::Call(AppFailure::TimedOut);
    served.steps(1, vec![failed(why)]);
    assert_eq!(served.did(), [answered(1, vec![StepOutcome::Failed(why)])]);
}

/// A run judges by the rules its outpost was given with its program.
#[test]
fn a_run_takes_its_outposts_rules() {
    let rules = verbatim_rule_types::WindowRules {
        generation: RulesGeneration::FIRST.next().expect("a second"),
        ..fixtures::window_rules()
    };
    let mut served = Served::with_rules(0, rules.clone());
    served.send(1, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let taken = served.job();
    let Job::Steps(run) = &taken.job else {
        panic!("not a run: {:?}", taken.job);
    };
    assert_eq!(run.rules(), &std::sync::Arc::new(rules.clone()));
    let why = Failure::Call(AppFailure::TimedOut);
    served.ran(taken, 1, vec![failed(why)]);
    assert_eq!(served.did(), [answered(1, vec![StepOutcome::Failed(why)])]);
}

/// Each answer of an outpost knows its own program from its start, so that no
/// window of it has it read: a run of Core's steps, and the opening of a follow.
#[test]
fn each_answer_knows_the_outposts_program() {
    let known = serde_json::json!({ RUN.pid.get().to_string(): Program {
        key: ProcessKey::Run(RUN),
        name: AppName::NotRead,
    } });
    let mut served = Served::new(0);
    served.send(1, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let taken = served.job();
    let Job::Steps(run) = &taken.job else {
        panic!("not a run: {:?}", taken.job);
    };
    let written = serde_json::to_value(run).expect("a run is written");
    assert_eq!(written.pointer("/reads"), Some(&known));
    served.ran(taken, 1, vec![failed(Failure::Defect)]);
    let failure = StepOutcome::Failed(Failure::Defect);
    assert_eq!(served.did(), [answered(1, vec![failure])]);

    let mut served = Served::new(0);
    let node = served.focused(1, kept_by(READING, 0));
    served.follow(20, &node);
    assert_eq!(served.did(), [gave(READING, Given::Open(20))]);
    let taken = served.job();
    let Job::Own(OutpostJob::Open(opening)) = &taken.job else {
        panic!("not an opening: {:?}", taken.job);
    };
    let written = serde_json::to_value(opening).expect("an opening is written");
    assert_eq!(written.pointer("/reads"), Some(&known));
    let opened = Served::opened(taken.job, 20, Ok(Vec::new()));
    served.complete(taken.worker, opened);
    assert_eq!(served.did(), [Did::Registers(20)]);
    assert_eq!(served.registration(20), []);
    served.registered(20, Ok(()));
}

/// Rules of the generation after the first, with one rule.
fn one_rule() -> WindowRules {
    WindowRules {
        generation: RulesGeneration::FIRST.next().expect("a second"),
        rules: vec![ForPrograms {
            programs: Applications::Any,
            rule: Named {
                module: ModuleName::new("module").expect("a module's name"),
                id: RuleId::new("rule".to_owned()).expect("a rule's name"),
                rule: WindowRule::ReadWith {
                    backend: Backend::Msaa,
                    when: Matcher::Fact(WindowFact::Further(FurtherFact::ApplicationVersion(
                        OrMissing::Missing,
                    ))),
                },
            },
        }],
    }
}

/// What a hand-off of an outpost's run writes of its rules is their generation,
/// so it does not grow with them: a recording holds every hand-off whole.
#[test]
fn a_hand_off_of_a_run_does_not_grow_with_the_rules() {
    let written = |rules: WindowRules| {
        let mut served = Served::with_rules(0, rules);
        served.send(1, vec![focus()]);
        assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
        let taken = served.job();
        let Job::Steps(mut run) = taken.job else {
            panic!("not a run");
        };
        let given = serde_json::to_string(&run).expect("a run is written");
        run.fail_rest(Failure::Defect);
        let run = run.returned();
        let back = serde_json::to_string(&run).expect("a run is written");
        served.complete(taken.worker, Outcome::Ran(run));
        let failure = StepOutcome::Failed(Failure::Defect);
        assert_eq!(served.did(), [answered(1, vec![failure])]);
        (given, back)
    };
    let none = WindowRules {
        rules: Vec::new(),
        ..one_rule()
    };
    assert_eq!(written(one_rule()), written(none));
}

/// A run its worker gives back, as live or as a replay reads it, goes on by the
/// rules it was given with; one that names another generation
/// is a defect, whose steps fail, and never goes on by others.
#[test]
fn a_run_given_back_goes_on_by_the_rules_of_its_generation() {
    let begun = || {
        let mut served = Served::with_rules(0, one_rule());
        served.send(1, vec![focus(), focus()]);
        assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
        let taken = served.job();
        let Job::Steps(mut run) = taken.job else {
            panic!("not a run");
        };
        run.answer(StepOutcome::Failed(Failure::Defect));
        let run = serde_json::to_value(run.returned()).expect("a run is written");
        (served, taken.worker, run)
    };
    let read = |run| serde_json::from_value(run).expect("a run is read");

    let (mut served, worker, run) = begun();
    served.complete(worker, Outcome::Ran(read(run)));
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let taken = served.job();
    let Job::Steps(run) = &taken.job else {
        panic!("not a run: {:?}", taken.job);
    };
    assert_eq!(run.rules(), &std::sync::Arc::new(one_rule()));
    served.ran(taken, 1, vec![failed(Failure::Defect)]);
    let failures = || [Failure::Defect; 2].map(StepOutcome::Failed).into();
    assert_eq!(served.did(), [answered(1, failures())]);

    let (mut served, worker, mut run) = begun();
    let first = serde_json::to_value(RulesGeneration::FIRST).expect("a generation is written");
    *run.pointer_mut("/rules").expect("a run.s rules") = first;
    served.complete(worker, Outcome::Ran(read(run)));
    let unheld = "a run came back judged by other rules than its worker was given";
    assert_eq!(served.did(), [Did::Defect(unheld), answered(1, failures())]);
}

/// A run begun before the rules changed ends under those it began with, across
/// each hand-off, while one asked after them is judged by the new ones.
#[test]
fn a_run_keeps_its_rules_when_its_outpost_is_given_others() {
    let mut served = Served::with_rules(0, one_rule());
    served.send(1, vec![focus(), focus()]);
    let taken = served.job();
    let third = WindowRules {
        generation: one_rule().generation.next().expect("a third"),
        rules: Vec::new(),
    };
    served.core(ToAssignedOutpost::Rules(third.clone()));
    served.send(2, vec![focus()]);
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    let Job::Steps(mut run) = taken.job else {
        panic!("not a run");
    };
    run.answer(StepOutcome::Failed(Failure::Defect));
    served.complete(taken.worker, Outcome::Ran(run.returned()));
    assert_eq!(served.did(), [gave(READING, Given::Steps(1))]);
    for (number, rules, outcomes) in [(1, one_rule(), 2), (2, third, 1)] {
        let taken = served.job();
        let Job::Steps(run) = &taken.job else {
            panic!("not a run: {:?}", taken.job);
        };
        assert_eq!(run.rules(), &std::sync::Arc::new(rules.clone()));
        served.ran(taken, number, vec![failed(Failure::Defect)]);
        let failures = (0..outcomes).map(|_| StepOutcome::Failed(Failure::Defect));
        let next = (number == 1).then(|| gave(READING, Given::Steps(2)));
        let mut expected = vec![answered(number, failures.collect())];
        expected.extend(next);
        let mut did = served.did();
        did.sort_by_key(|did| matches!(did, Did::Gave(..)));
        assert_eq!(did, expected);
    }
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
    assert_eq!(both(&mut served, 4), [pong(4, 1), idle(104)]);
    served.ran(late, 2, vec![found(kept_by(READING, 1))]);
    assert_eq!(
        served.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
    assert_eq!(both(&mut served, 5), [pong(5, 0), idle(105)]);

    served.hold(1, &[]);
    // Its record goes, and no worker is asked to release it.
    assert_eq!(served.did(), []);
    assert_eq!(served.outpost.dump().ids, []);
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
    Option<verbatim_reader_rules::rig::Taken<FromOutpost>>,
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
        CallError::Gone(GoneBy::Check),
        failed,
        CallError::Refused,
        CallError::Defect,
    ] {
        let (mut served, _) = come_to(Stage::Registers);
        let _ = served.registration(20);
        served.registered(20, Err(error));
        let over = ending(20, Ending::Ended);
        assert_eq!(served.did(), [Did::Unregisters(20), over], "{error:?}");
        served.unregistered(20);
        // It has no record left to end.
        served.cancel(20, CancelReason::Withdrawn);
        assert_eq!(served.did(), [], "{error:?}");
    }
}

/// A follow whose opening found nothing ends with why: "not there" for a
/// node Core's held view had let go of or that is gone, "refused" for one
/// refused, and "ended" for a call that failed.
#[test]
fn a_follow_whose_opening_finds_nothing_ends_by_why() {
    let whys = [
        (Unanswered::NotThere(Missing::Id), Ending::NotThere),
        (Unanswered::NotThere(Missing::Object), Ending::NotThere),
        (
            Unanswered::Refused(StepRefusal::Unsupported),
            Ending::Refused,
        ),
        (
            Unanswered::Failed(Failure::Call(AppFailure::Unreadable)),
            Ending::Ended,
        ),
        (Unanswered::Skipped, Ending::Ended),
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

/// A barrier asked while an event waits in a full outbox is answered once Core
/// makes room, after that event and before one heard later.
#[test]
fn a_barrier_asked_behind_a_waiting_event_is_answered_in_its_place() {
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
    assert_eq!(served.did(), [pong(3, 0)]);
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
/// pool outpost waits for its program the whole run.
#[test]
fn an_unassigned_outpost_answers_more_pings_than_its_window_holds() {
    use std::num::NonZeroU64;
    use verbatim_outpost_logic::Outpost;
    use verbatim_protocol::peer::batch::Vitals;
    use verbatim_protocol::peer::{Handled, Position, ToUnassignedOutpost};
    use verbatim_reader_rules::reader::Effect;

    let mut outpost = Outpost::<Element>::default();
    let started = outpost.start();
    assert_eq!(text(&started), "[Start(WorkerId(0))]");
    let mut handled = Handled::NoneYet;
    for number in 1..=200 {
        let ping = ToUnassignedOutpost::Ping {
            trace: verbatim_protocol::peer::fixtures::TRACE,
            number: request(number),
            deadline: None,
            handled,
        };
        let effects = outpost.unassigned(&ping, verbatim_outpost_logic::hold_nothing);
        let answer = FromOutpost::Answer(Answer {
            number: request(number),
            outcome: Ending::Result(OutpostResult::Pong(Vitals { abandoned: 0 })),
            spent: verbatim_protocol::peer::Spent::NoWorker,
        });
        let sent = [Effect::<Element, FromOutpost>::Send(answer)];
        let effects = effects.expect("it takes a ping");
        assert_eq!(text(&effects), text(&sent), "ping {number}");
        // Core handled each answer as it came.
        handled = Handled::Through(Position(NonZeroU64::new(number).expect("not 0")));
    }
}

/// An outpost takes each message by its state, and none its state cannot
/// take: before its program only a
/// `Ping`, the window's acknowledgement and `Assign`, once; after it, only
/// requests, cancels and held views.
#[test]
fn an_outpost_takes_only_what_its_state_can() {
    use verbatim_outpost_logic::{Outpost, Refused, Stage, Untaken, hold_nothing};
    use verbatim_protocol::peer::batch::Vitals;
    use verbatim_protocol::peer::fixtures::RUN;
    use verbatim_protocol::peer::{
        Ask, Assignment, Handled, HeldView, ToAssignedOutpost, ToUnassignedOutpost,
    };
    use verbatim_reader_rules::reader::Effect;

    let mut outpost = Outpost::<Element>::default();
    let started = outpost.start();
    assert_eq!(text(&started), "[Start(WorkerId(0))]");
    // A `Ping`'s answer, `number`.
    let vitals = |number| {
        let outcome = Ending::Result(OutpostResult::Pong(Vitals { abandoned: 0 }));
        let answer = FromOutpost::Answer(Answer {
            number: request(number),
            outcome,
            spent: verbatim_protocol::peer::Spent::NoWorker,
        });
        text(&[Effect::<Element, FromOutpost>::Send(answer)])
    };
    let asked = || {
        ToAssignedOutpost::Ask(Ask {
            trace: verbatim_protocol::peer::fixtures::TRACE,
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
        outpost.assigned(asked()).map(|_| ()),
        Err(Untaken(Stage::Unassigned))
    );
    let unassigned = ToUnassignedOutpost::Ping {
        trace: verbatim_protocol::peer::fixtures::TRACE,
        number: request(2),
        deadline: None,
        handled: Handled::NoneYet,
    };
    let replies = outpost.unassigned(&unassigned, hold_nothing);
    assert_eq!(text(&replies.expect("it takes a ping")), vitals(2));
    let assign = || {
        ToUnassignedOutpost::Assign(Assignment {
            program: RUN,
            rules: verbatim_protocol::peer::fixtures::window_rules(),
        })
    };
    let assigned = outpost.unassigned(&assign(), hold_nothing);
    assert_eq!(text(&assigned.expect("it takes its program")), "[]");
    assert_eq!(outpost.stage(), Stage::Assigned);
    assert_eq!(
        outpost.unassigned(&assign(), hold_nothing).map(|_| ()),
        Err(Refused::Untaken(Untaken(Stage::Assigned)))
    );
    let answered = outpost.assigned(asked());
    assert_eq!(text(&answered.expect("it takes a ping")), vitals(1));
}
