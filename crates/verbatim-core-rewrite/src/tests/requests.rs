//! Requests of the front entry and of records, each with its one ending,
//! and the held views.

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Activate, Done, Following, Missing, Results, StepOutcome, StepRefusal, Subject,
};
use verbatim_model::peer::{
    AbortedBy, EndReason, IdKind, Item, Outcome, Plan, Refusal, RequestNumber, Unanswered, WINDOW,
    fixtures, property_set, props, step,
};
use verbatim_model::property::{PropertyAnswer, PropertyId, PropertyValues};
use verbatim_model::{HANDLING_DEADLINE, UtteranceId};

use super::{APP, OTHER, Rig, activated, ask, just_under, plan, says, vitals};
use crate::features::RecordKey;
use crate::machinery::driver::{HANG_CHECK, SILENT_FOR};
use crate::probe::{Job, Nothing, Stage, Woke};
use crate::{
    Clipboard, Cx, Decision, Defect, Ended, EndedWaiting, Ends, Input, Peer, SpeechItem, Tag,
    WorkDone, WorkFailed,
};

property_set! {
    /// What a test reads.
    struct Named, NamedFields { name: props::Name }
}

/// A read of one node, which its answer brings.
fn node_answer(rig: &Rig, node: u64) -> Outcome {
    let number = rig.last(APP);
    let name = PropertyAnswer {
        id: PropertyId::Name,
        value: None,
    };
    let read = fixtures::node_read(number, 1, PropertyValues(vec![name]));
    Outcome::Result(Results {
        ids: vec![fixtures::minted(IdKind::Node, node, 1)],
        steps: vec![StepOutcome::Done(Done::Read(read))],
    })
}

/// The application's record request, answered by the probe's record.
fn call(rig: &mut Rig, ends: Ends) {
    rig.apply(move |core| {
        let (plan, _) = plan(1);
        let call = core.call(APP, plan, RecordKey::Probe, ends);
        core.features.probe.keep_call(Some(call));
    });
}

#[test]
fn every_ending_of_a_request_reaches_the_job_once() {
    for (outcome, said) in [
        (activated(), "say Ok(None)"),
        (Outcome::NotThere, "say NotThere"),
        (Outcome::NotResponding, "say NotResponding"),
        (
            Outcome::Refused(Refusal::Unsupported),
            "say Refused(Unsupported)",
        ),
        (
            Outcome::Ended(EndReason::FollowEnded),
            "say Ended(FollowEnded)",
        ),
    ] {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
        assert_eq!(rig.took(), ["ask 40 Activate"]);
        rig.answer(APP, outcome);
        assert_eq!(rig.took(), [said]);
        rig.answer(APP, activated());
        assert_eq!(rig.took(), [""; 0], "an ended request takes nothing more");
    }
}

#[test]
fn an_answer_that_does_not_fit_is_refused_and_its_reader_kept() {
    let mut rig = Rig::new();
    rig.up(APP);
    let outpost = rig.generation(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    let empty = Results {
        ids: Vec::new(),
        steps: Vec::new(),
    };
    rig.answer(APP, Outcome::Result(empty));
    assert_eq!(rig.took(), ["say Refused(Malformed)"]);
    rig.step(Input::Undecoded(outpost));
    assert_eq!(
        rig.decisions.last(),
        Some(&Decision::Malformed(outpost, None))
    );
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    assert_eq!(rig.took(), ["ask 40 Activate"]);
}

#[test]
fn a_request_past_its_due_time_is_cancelled_and_its_late_answer_dropped() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    let number = rig.last(APP);
    rig.pass(just_under(HANDLING_DEADLINE));
    assert!(!rig.idle());
    rig.took();
    rig.pass(Duration::from_micros(1));
    assert_eq!(rig.took(), ["say NotResponding", "cancel 40 Withdrawn"]);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), [""; 0]);
    assert_eq!(rig.decisions.last(), Some(&Decision::Late(number)));
}

#[test]
fn a_chain_of_requests_shares_one_due_time_from_the_first() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        for _ in 0..2 {
            let (plan, _) = plan(1);
            let _ = cx.ask(Stage::Read, APP, plan).await;
        }
        let (plan, _) = plan(1);
        let unsent = cx.ask(Stage::Hanging, APP, plan).await;
        let unsent = format!("{:?}", unsent.map(|_| ()));
        cx.apply(move |core| core.say(unsent)).await;
        Ended::Done
    });
    rig.pass(just_under(HANDLING_DEADLINE));
    rig.answer(APP, activated());
    rig.took();
    rig.pass(Duration::from_micros(1));
    assert_eq!(
        rig.took(),
        ["check 1", "say Err(NotResponding)", "cancel 40 Withdrawn"],
        "the half second's check falls due just before"
    );
}

#[test]
fn the_windows_of_the_requests_out_are_checked_each_half_second() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    for _ in 0..2 {
        rig.pass(HANG_CHECK);
        assert_eq!(rig.took(), ["check 1"]);
    }
    let hung = rig.checked.clone();
    rig.step(Input::Hung(hung.clone()));
    assert_eq!(rig.took(), ["say NotResponding", "cancel 40 Withdrawn"]);
    rig.step(Input::Hung(hung));
    rig.pass(HANG_CHECK * 2);
    assert_eq!(rig.took(), [""; 0], "none is out");
}

#[test]
fn a_request_refused_as_hung_was_never_sent() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    let number = rig.last(APP);
    rig.step(Input::RefusedHung(number));
    assert_eq!(rig.took(), ["say NotResponding"]);
}

#[test]
fn a_request_to_a_peer_that_is_not_served_ends_at_once() {
    let mut rig = Rig::new();
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    assert_eq!(rig.took(), ["say Ended(PeerEnded)"]);
}

#[test]
fn a_queued_command_or_focus_aborts_the_stages_that_declare_it() {
    for (tag, by) in [
        (Tag::Command, Some("Command")),
        (Tag::Focus, Some("Focus")),
        (Tag::MouseMove, None),
    ] {
        for stage in [Stage::Caret, Stage::Read] {
            let mut rig = Rig::new();
            rig.up(APP);
            rig.probe(move |cx| ask(cx, stage, APP, 1));
            rig.took();
            rig.step(Input::Probe(says("later").tagged(tag)));
            match by.filter(|_by| stage == Stage::Caret) {
                Some(by) => {
                    let aborted = format!("say Ended(Aborted({by}))");
                    assert_eq!(rig.took(), [&aborted, "say later", "cancel 40 Withdrawn"]);
                }
                None => assert_eq!(rig.took(), [""; 0]),
            }
        }
    }
}

#[test]
fn a_cause_that_holds_as_a_stage_asks_aborts_its_read_unsent() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        cx.apply(|core| core.push(says("later").tagged(Tag::Command)))
            .await;
        ask(cx, Stage::Caret, APP, 1).await
    });
    assert_eq!(rig.took(), ["say Ended(Aborted(Command))", "say later"]);
    let by = AbortedBy::Command;
    let aborted = Decision::Aborted(Stage::Caret.into(), by);
    assert!(rig.decisions.contains(&aborted));
}

/// Each ask of a job whose read was aborted is judged as the first was, and
/// the job finishes.
#[test]
fn a_job_may_ask_again_under_an_aborted_stage() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        let (first, _) = plan(1);
        let _ = cx.ask(Stage::Caret, APP, first).await;
        let _ = cx.blocking(Stage::Read, Clipboard::read()).await;
        ask(cx, Stage::Caret, APP, 1).await
    });
    rig.step(Input::Probe(says("later").tagged(Tag::Command)));
    let work = rig.work.expect("work began");
    rig.took();
    rig.step(Input::Worked(work, Some(WorkDone::Read(Ok(None)))));
    assert_eq!(rig.took(), ["say Ended(Aborted(Command))", "say later"]);
}

#[test]
fn a_job_that_asks_on_after_its_due_time_finishes() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        for _ in 0..2 {
            let (plan, _) = plan(1);
            let _ = cx.ask(Stage::Read, APP, plan).await;
        }
        ask(cx, Stage::Read, APP, 1).await
    });
    rig.pass(just_under(HANDLING_DEADLINE));
    rig.took();
    rig.pass(Duration::from_micros(1));
    assert_eq!(rig.took(), ["say NotResponding", "cancel 40 Withdrawn"]);
}

#[test]
fn the_foreground_leaving_its_window_stops_a_request() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Hanging, APP, 1));
    rig.took();
    rig.foreground(follow, 1);
    assert_eq!(rig.took(), [""; 0], "the window is in front");
    let owned = fixtures::foreground(follow, 2, &[1]);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(owned)));
    assert_eq!(rig.took(), [""; 0], "the window owns the one in front");
    rig.foreground(follow, 3);
    assert_eq!(
        rig.took(),
        [
            "say Ended(Aborted(ForegroundLeft))",
            "cancel 40 ForegroundStop"
        ]
    );
}

/// A worker may still be in the call of a request that was withdrawn.
#[test]
fn the_foreground_leaving_its_window_stops_a_withdrawn_requests_call() {
    for answered in [false, true] {
        let mut rig = Rig::new();
        let follow = rig.listening();
        rig.up(APP);
        rig.foreground(follow, 1);
        rig.took();
        for withdrawn in [true, !answered] {
            rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
            if withdrawn {
                rig.pass(HANDLING_DEADLINE);
            }
        }
        if answered {
            rig.answer(APP, activated());
        }
        rig.took();
        rig.foreground(follow, 3);
        let stops: &[&str] = if answered {
            &[]
        } else {
            &["cancel 40 ForegroundStop ForegroundStop"]
        };
        assert_eq!(rig.took(), stops);
        rig.foreground(follow, 1);
        rig.foreground(follow, 3);
        assert_eq!(rig.took(), [""; 0], "each is stopped once");
    }
}

#[test]
fn a_records_request_wakes_it_with_each_ending() {
    let mut rig = Rig::new();
    rig.up(APP);
    call(&mut rig, Ends::Never);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), [Woke::Answered]);
    call(&mut rig, Ends::Never);
    rig.answer(APP, Outcome::NotThere);
    assert_eq!(rig.woke(), [Woke::Unanswered(Unanswered::NotThere)]);
    call(&mut rig, Ends::Never);
    rig.pass(HANDLING_DEADLINE);
    assert_eq!(rig.woke(), [Woke::Unanswered(Unanswered::NotResponding)]);
    call(&mut rig, Ends::Never);
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost));
    let ended = Unanswered::Ended(EndReason::PeerEnded);
    assert_eq!(rig.woke(), [Woke::Unanswered(ended)]);
}

/// A record's request waits for its reader to start as a job's does, and
/// ends unsent by its own endings alone.
#[test]
fn a_records_request_waiting_for_its_reader_is_sent_at_its_ready() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.apply(|core| core.serve(APP));
    call(&mut rig, Ends::Never);
    rig.took();
    rig.foreground(follow, 2);
    rig.ready(APP);
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), [Woke::Answered]);
}

#[test]
fn a_records_request_dropped_or_out_of_time_before_its_reader_starts_is_never_sent() {
    for dropped in [true, false] {
        let mut rig = Rig::new();
        rig.apply(|core| core.serve(APP));
        call(&mut rig, Ends::Never);
        if dropped {
            rig.apply(|core| core.features.probe.keep_call(None));
            assert_eq!(rig.woke(), []);
        } else {
            rig.pass(HANDLING_DEADLINE);
            assert_eq!(rig.woke(), [Woke::Unanswered(Unanswered::NotResponding)]);
        }
        rig.took();
        rig.ready(APP);
        assert_eq!(rig.took(), [""; 0]);
    }
}

#[test]
fn a_records_request_on_a_hung_window_wakes_it() {
    let hung = [Woke::Unanswered(Unanswered::NotResponding)];
    let mut rig = Rig::new();
    rig.up(APP);
    call(&mut rig, Ends::Never);
    let refused = rig.last(APP);
    rig.step(Input::RefusedHung(refused));
    assert_eq!(rig.woke(), hung);
    call(&mut rig, Ends::Never);
    rig.pass(HANG_CHECK);
    let checked = rig.checked.clone();
    rig.step(Input::Hung(checked));
    assert_eq!(rig.woke(), hung);
}

#[test]
fn a_record_that_drops_its_request_cancels_it() {
    let mut rig = Rig::new();
    rig.up(APP);
    call(&mut rig, Ends::Never);
    rig.took();
    rig.apply(|core| core.features.probe.keep_call(None));
    assert_eq!(rig.took(), ["cancel 40 Withdrawn"]);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), []);
}

#[test]
fn the_foreground_stops_only_the_record_requests_that_declare_it() {
    for ends in [Ends::Never, Ends::ForegroundLeft] {
        let mut rig = Rig::new();
        let follow = rig.listening();
        rig.up(APP);
        call(&mut rig, ends);
        rig.took();
        rig.foreground(follow, 2);
        if ends == Ends::Never {
            assert_eq!(rig.took(), [""; 0]);
        } else {
            assert_eq!(rig.took(), ["cancel 40 ForegroundStop"]);
        }
    }
}

/// A follow's ticket ends with the follow, never with the batch that opens
/// it.
#[test]
fn a_follow_wakes_its_record_at_its_ending_alone() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    let opened = StepOutcome::Done(Done::Follow(Following::Opened));
    let opened = Results {
        ids: Vec::new(),
        steps: vec![opened],
    };
    rig.answer(Peer::Listener, Outcome::Result(opened));
    assert_eq!(rig.woke(), []);
    rig.tell(follow, EventKind::UiaFocus, 7);
    let told = rig.apply(|core| core.features.probe.told().to_vec());
    assert_eq!(told.len(), 1);
    let ended = Outcome::Ended(EndReason::FollowEnded);
    let listener = rig.generation(Peer::Listener);
    rig.send(listener, fixtures::ended(follow, ended));
    let why = Unanswered::Ended(EndReason::FollowEnded);
    assert_eq!(rig.woke(), [Woke::FollowEnded(why)]);
}

/// A follow that was never opened ends with what its batch answered, and
/// its reader's own ending of it is then late.
#[test]
fn a_follow_that_cannot_be_opened_wakes_its_record() {
    let step = |step| {
        Outcome::Result(Results {
            ids: Vec::new(),
            steps: vec![step],
        })
    };
    let refused = StepRefusal::Unsupported;
    for (outcome, why) in [
        (Outcome::NotResponding, Unanswered::NotResponding),
        (
            step(StepOutcome::Failed),
            Unanswered::Ended(EndReason::FollowEnded),
        ),
        (
            step(StepOutcome::NotThere(Missing::Object)),
            Unanswered::NotThere,
        ),
        (
            step(StepOutcome::Refused(refused)),
            Unanswered::Refused(Refusal::Unsupported),
        ),
        (
            step(StepOutcome::Skipped),
            Unanswered::Refused(Refusal::Malformed),
        ),
    ] {
        let mut rig = Rig::new();
        let follow = rig.listening();
        rig.answer(Peer::Listener, outcome);
        assert_eq!(rig.took(), ["cancel Listener Withdrawn"]);
        assert_eq!(rig.woke(), [Woke::FollowEnded(why)]);
        let ended = Outcome::Ended(EndReason::FollowEnded);
        let listener = rig.generation(Peer::Listener);
        rig.send(listener, fixtures::ended(follow, ended));
        assert_eq!(rig.woke(), []);
    }
}

#[test]
fn dropping_a_follow_cancels_it_with_the_batch_that_opens_it() {
    let mut rig = Rig::new();
    rig.listening();
    rig.apply(|core| core.features.probe.keep_follow(None));
    assert_eq!(rig.took(), ["cancel Listener Withdrawn Withdrawn"]);
    let open = &rig.peers[&rig.generation(Peer::Listener)].open;
    assert_eq!(open.len(), 0);
}

/// A node is kept while the job that read it runs, then while a record
/// names it, and not after.
#[test]
fn a_reader_keeps_what_core_names_and_nothing_else() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        for _ in 0..2 {
            let read = step::Read::<Named>::of(Subject::Focus);
            let found = cx.ask(Stage::Read, APP, read.with_node()).await;
            let node = found.expect("answered").expect("read").node;
            cx.apply(move |core| {
                let named = node.and_then(|node| core.name(node));
                core.features.probe.keep_node(named);
            })
            .await;
        }
        ask(cx, Stage::Read, APP, 1).await
    });
    let kept = |rig: &Rig| -> Vec<u64> {
        let side = &rig.peers[&rig.generation(APP)];
        side.kept.keys().map(|id| id.number()).collect()
    };
    let first = node_answer(&rig, 1);
    rig.answer(APP, first);
    assert_eq!(kept(&rig), [1]);
    let second = node_answer(&rig, 2);
    rig.answer(APP, second);
    assert_eq!(kept(&rig), [2], "the record names the second alone");
    rig.answer(APP, activated());
    rig.apply(|core| core.features.probe.keep_node(None));
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    assert_eq!(kept(&rig), [0; 0]);
}

/// A tell's element is kept while its entry waits, and not once a newer one
/// supersedes it or it was dropped at its arrival.
#[test]
fn a_waiting_entrys_ids_are_kept_and_a_replaced_ones_are_not() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.tell(follow, EventKind::UiaFocus, 1);
    rig.tell(follow, EventKind::UiaFocus, 2);
    let listener = rig.generation(Peer::Listener);
    let update = |rig: &mut Rig| {
        // A message to the listener carries a held view.
        rig.silent.insert(listener);
        rig.pass(SILENT_FOR);
        let barrier = rig.last(Peer::Listener);
        rig.send(listener, fixtures::ended(barrier, vitals(false, 0)));
        let kept = rig.peers[&listener].kept.keys();
        kept.map(|id| id.number()).collect::<Vec<_>>()
    };
    assert_eq!(update(&mut rig), [1, 2]);
    let newest = says("newest").tagged(Tag::Focus).superseding();
    rig.step(Input::Probe(newest));
    assert_eq!(update(&mut rig), [0; 0]);
}

#[test]
fn a_dump_shows_the_stage_the_front_waits_at_and_every_request_out() {
    let mut rig = Rig::new();
    rig.up(APP);
    let before = rig.driver.dump().requests().to_vec();
    rig.probe(|cx| ask(cx, Stage::Caret, APP, 1));
    let dump = rig.driver.dump();
    assert_eq!(dump.front(), Some(Stage::Caret.into()));
    let mut requests = dump.requests().to_vec();
    requests.retain(|number| !before.contains(number));
    assert_eq!(requests, [rig.last(APP)]);
}

#[test]
fn an_id_let_go_is_not_there() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let read = step::Read::<Named>::of(Subject::Focus);
        let found = cx.ask(Stage::Read, APP, read.with_node()).await;
        let node = found.expect("answered").expect("read").node;
        let node = node.expect("a node");
        let activate = step::Activate {
            subject: (&node).into(),
        };
        cx.let_go(node).await;
        let got = cx.ask(Stage::Read, APP, activate).await;
        cx.apply(move |core| core.say(format!("{got:?}"))).await;
        Ended::Done
    });
    let answer = node_answer(&rig, 1);
    rig.took();
    rig.answer(APP, answer);
    assert_eq!(rig.took(), ["say Err(NotThere)"]);
}

#[test]
fn a_step_naming_another_plans_is_never_sent() {
    let mut rig = Rig::new();
    rig.up(APP);
    let last = rig.apply(|core| core.mint());
    let next = RequestNumber(last.0.saturating_add(1));
    rig.defects = vec![Defect::Plan(next)];
    rig.probe(|mut cx: Cx| async move {
        let (_, other) = plan(1);
        let (mut plan, _) = plan(1);
        plan.add(step::Activate {
            subject: plan.result(&other),
        });
        let got = cx.ask(Stage::Read, APP, plan).await.map(|_answers| ());
        cx.apply(move |core| core.say(format!("{got:?}"))).await;
        Ended::Done
    });
    assert_eq!(rig.took(), ["say Err(Refused(Malformed))"]);
    assert_eq!(rig.defects, []);
}

#[test]
fn answers_read_through_another_plans_handle_are_a_defect() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let (_, other) = plan(1);
        let (plan, _) = plan(1);
        let mut got = cx.ask(Stage::Read, APP, plan).await.expect("answered");
        let got = got.get(other);
        cx.apply(move |core| core.say(format!("{got:?}"))).await;
        Ended::Done
    });
    rig.defects = vec![Defect::Misread(rig.last(APP))];
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Err(OtherPlan)"]);
    assert_eq!(rig.defects, []);
}

/// A commit asks its follow and takes the node into its record in one
/// change.
#[test]
fn a_call_may_name_an_id_the_same_change_moves_into_a_record() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let read = step::Read::<Named>::of(Subject::Focus);
        let found = cx.ask(Stage::Read, APP, read.with_node()).await;
        let node = found.expect("answered").expect("read").node;
        let node = node.expect("a node");
        cx.apply(move |core| {
            let group = verbatim_model::request::FollowGroup::Base;
            let follow = step::Follow::of(&node, group, None);
            let call = core.call(APP, follow, RecordKey::Probe, Ends::Never);
            core.features.probe.keep_follow(Some(call));
            let named = core.name(node);
            core.features.probe.keep_node(named);
        })
        .await;
        Ended::Done
    });
    let answer = node_answer(&rig, 1);
    rig.took();
    rig.answer(APP, answer);
    assert_eq!(rig.took(), ["ask 40 Follow"]);
}

/// A reader with nothing asked of it hears how far Core is once its window
/// is full.
#[test]
fn a_full_window_is_acknowledged() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    for number in 1..WINDOW {
        rig.tell(follow, EventKind::UiaFocus, number);
    }
    assert_eq!(rig.took(), [""; 0]);
    rig.tell(follow, EventKind::UiaFocus, WINDOW);
    assert_eq!(rig.took(), ["ack Listener"]);
    let side = &rig.peers[&rig.generation(Peer::Listener)];
    assert_eq!(side.kept.len(), 1, "the record names the last alone");
}

/// An ask the shell refuses to send tells the reader nothing.
#[test]
fn a_full_window_is_acknowledged_after_an_ask_refused_as_hung() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    for number in 1..WINDOW {
        rig.tell(follow, EventKind::UiaFocus, number);
    }
    rig.probe(|cx| ask(cx, Stage::Read, Peer::Listener, 1));
    let refused = rig.last(Peer::Listener);
    rig.step(Input::RefusedHung(refused));
    rig.took();
    rig.tell(follow, EventKind::UiaFocus, WINDOW);
    assert_eq!(rig.took(), ["ack Listener"]);
}

async fn copy(mut cx: Cx) -> Ended {
    let copied = cx
        .blocking(Stage::Hanging, Clipboard::write("text".to_owned()))
        .await;
    cx.apply(move |core| core.say(format!("{copied:?}"))).await;
    Ended::Done
}

#[test]
fn blocking_work_ends_by_its_completion_or_the_foregrounds_change() {
    for (ending, said) in [
        (Some(WorkDone::Written(Ok(()))), "say Ok(Ok(()))"),
        (None, "say Err(NotResponding)"),
    ] {
        let mut rig = Rig::new();
        rig.probe(copy);
        assert_eq!(rig.took(), ["work WriteClipboard(\"text\")"]);
        rig.pass(HANDLING_DEADLINE * 2);
        rig.took();
        let work = rig.work.expect("work began");
        rig.step(Input::Worked(work, ending));
        assert_eq!(rig.took(), [said]);
    }
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.probe(copy);
    rig.took();
    rig.foreground(follow, 2);
    assert_eq!(rig.took(), ["abandon work", "say Err(NotResponding)"]);
    let work = rig.work.expect("work began");
    rig.step(Input::Worked(work, Some(WorkDone::Written(Ok(())))));
    assert_eq!(rig.decisions.last(), Some(&Decision::Late(work)));
}

#[test]
fn an_utterance_wakes_the_record_it_was_spoken_for() {
    let mut rig = Rig::new();
    let listen = rig.last(Peer::Speech);
    let utterance = rig.apply(|core| core.say_for(RecordKey::Probe, "text"));
    rig.apply(|core| core.say("unawaited"));
    assert_eq!(rig.driver.dump().utterances(), 1);
    for number in [utterance, UtteranceId(utterance.0 + 1)] {
        let utterance = number;
        rig.item(Peer::Speech, listen, Item::Mark { utterance, mark: 3 });
        rig.item(Peer::Speech, listen, Item::Ended { utterance });
    }
    assert_eq!(
        rig.woke(),
        [
            Woke::Spoken(utterance, SpeechItem::Mark(3)),
            Woke::Spoken(utterance, SpeechItem::Ended),
        ]
    );
    assert_eq!(rig.driver.dump().utterances(), 0);
}

/// The node a record's read finds is its record's from the wake that brings
/// the answer.
#[test]
fn a_records_answer_brings_its_ids() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.apply(|core| {
        let read = step::Read::<Nothing>::of(Subject::Focus).with_node();
        let read = core.call(APP, read, RecordKey::Probe, Ends::Never);
        core.features.probe.keep_read(read);
    });
    let mut answer = node_answer(&rig, 1);
    if let Outcome::Result(results) = &mut answer
        && let [StepOutcome::Done(Done::Read(read))] = &mut results.steps[..]
    {
        read.values = PropertyValues(Vec::new());
    }
    rig.answer(APP, answer);
    assert_eq!(rig.woke(), [Woke::Answered]);
    assert!(rig.apply(|core| core.features.probe.node().is_some()));
}

/// The ids the outpost of the tests' application keeps, as of a message
/// sent it now.
fn kept(rig: &mut Rig) -> Vec<u64> {
    rig.apply(|core| {
        let read = step::Read::<Nothing>::of(Subject::Focus).with_node();
        drop(core.call(APP, read, RecordKey::Probe, Ends::Never));
    });
    let side = &rig.peers[&rig.generation(APP)];
    side.kept.keys().map(|id| id.number()).collect()
}

/// A request out keeps what it names, though its record names it no more.
#[test]
fn a_records_request_keeps_the_ids_it_names() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let read = step::Read::<Named>::of(Subject::Focus);
        let found = cx.ask(Stage::Read, APP, read.with_node()).await;
        let node = found.expect("answered").expect("read").node;
        let node = node.expect("a node");
        cx.apply(move |core| {
            let subject = (&node).into();
            let (mut plan, activate) = (Plan::new(), Activate { subject });
            plan.add(activate);
            let call = core.call(APP, plan, RecordKey::Probe, Ends::Never);
            core.features.probe.keep_call(Some(call));
        })
        .await;
        Ended::Done
    });
    let answer = node_answer(&rig, 1);
    rig.answer(APP, answer);
    assert_eq!(kept(&mut rig), [1]);
    rig.apply(|core| core.features.probe.keep_call(None));
    assert_eq!(kept(&mut rig), [0; 0]);
}

/// A job that pumps still names what it read before.
#[test]
fn a_paused_jobs_ids_are_kept() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let read = step::Read::<Named>::of(Subject::Focus);
        let found = cx.ask(Stage::Read, APP, read.with_node()).await;
        cx.apply(|core| core.push(Job::new("pumped", |cx| ask(cx, Stage::Read, APP, 1))))
            .await;
        cx.run_pending(Stage::Read).await;
        drop(found);
        Ended::Done
    });
    let answer = node_answer(&rig, 1);
    rig.answer(APP, answer);
    let side = &rig.peers[&rig.generation(APP)];
    assert_eq!(side.kept.len(), 1);
}

/// Blocking work abandoned to a stuck clipboard answers no later work.
#[test]
fn late_blocking_work_is_not_the_next_works_answer() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.probe(copy);
    let stuck = rig.work.expect("work began");
    rig.foreground(follow, 2);
    rig.probe(copy);
    rig.took();
    rig.step(Input::Worked(
        stuck,
        Some(WorkDone::Written(Err(WorkFailed))),
    ));
    assert_eq!(rig.took(), [""; 0]);
    let work = rig.work.expect("work began");
    rig.step(Input::Worked(work, Some(WorkDone::Written(Ok(())))));
    assert_eq!(rig.took(), ["say Ok(Ok(()))"]);
}

/// Has a job read node 1, and then in one change ask its application
/// something and queue a job that acts on the node. Another job runs between
/// the two, until it is answered.
fn queues_a_job_about_a_node(rig: &mut Rig) {
    rig.up(APP);
    rig.up(OTHER);
    rig.probe(|mut cx: Cx| async move {
        let read = step::Read::<Named>::of(Subject::Focus);
        let found = cx.ask(Stage::Read, APP, read.with_node()).await;
        let node = found.expect("answered").expect("read").node;
        let node = node.expect("a node");
        cx.apply(move |core| {
            let (asked, _) = plan(1);
            let call = core.call(APP, asked, RecordKey::Probe, Ends::Never);
            core.features.probe.keep_call(Some(call));
            let activate = Activate {
                subject: (&node).into(),
            };
            core.push(Job::new("between", |cx| ask(cx, Stage::Read, OTHER, 1)));
            let acts = Job::new("acts", move |mut cx: Cx| async move {
                let got = cx.ask(Stage::Read, APP, activate).await;
                cx.apply(move |core| core.say(format!("{got:?}"))).await;
                Ended::Done
            });
            core.push(acts.naming(&node));
        })
        .await;
        Ended::Done
    });
    let answer = node_answer(rig, 1);
    rig.took();
    rig.answer(APP, answer);
    assert_eq!(rig.took(), ["ask 40 Activate", "ask 50 Activate"]);
}

#[test]
fn a_queued_job_keeps_the_ids_it_names_until_it_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    let outpost = rig.generation(APP);
    let side = &rig.peers[&outpost];
    assert_eq!(side.kept.len(), 1, "the ask before it was queued names it");
    rig.answer(OTHER, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "ask 40 Activate"]);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(Ok(None))"]);
    assert_eq!(kept(&mut rig), [0; 0]);
}

#[test]
fn a_queued_job_is_dropped_when_the_reader_of_an_id_it_names_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost));
    let ended = Decision::EndedWaiting(EndedWaiting::PeerEnded(outpost));
    assert!(rig.decisions.contains(&ended));
    rig.answer(OTHER, activated());
    assert_eq!(rig.took(), ["say Ok(None)"], "the job between runs alone");
}

#[test]
fn a_key_is_sent_when_a_peers_end_drops_its_job() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    let pushes = Job::of_key("pushes", |mut cx: Cx, key| async move {
        let read = step::Read::<Named>::of(Subject::Focus);
        let found = cx.ask(Stage::Read, APP, read.with_node()).await;
        let node = found.expect("answered").expect("read").node;
        let node = node.expect("a node");
        cx.apply(move |core| {
            core.push(Job::new("between", |cx| ask(cx, Stage::Read, OTHER, 1)));
            core.push(says("acts").naming(&node).owning(key));
        })
        .await;
        Ended::Done
    });
    super::keys::press(&mut rig, 1, pushes);
    let answer = node_answer(&rig, 1);
    rig.answer(APP, answer);
    assert_eq!(rig.took(), ["ask 40 Read", "ask 50 Activate"]);
    rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(rig.took(), ["keys held 1"]);
}
