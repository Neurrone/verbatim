//! Requests of the front entry and of records, each with its one ending,
//! and the held views.

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Following, Results, StepOutcome, Subject};
use verbatim_model::peer::{
    EndCause, EndReason, IdKind, Item, Outcome, Refusal, Unanswered, WINDOW, fixtures,
    property_set, props, step,
};
use verbatim_model::property::{PropertyAnswer, PropertyId, PropertyValues};
use verbatim_model::{HANDLING_DEADLINE, UtteranceId};

use super::{APP, Rig, activated, ask, just_under, plan, says};
use crate::features::RecordKey;
use crate::machinery::driver::HANG_CHECK;
use crate::probe::{Stage, Woke};
use crate::{Clipboard, Cx, Decision, Defect, Ended, Ends, Input, Peer, SpeechItem, WorkDone};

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

fn foreground(rig: &mut Rig, follow: verbatim_model::peer::RequestNumber, handle: u64) {
    let tell = fixtures::foreground(follow, handle, &[]);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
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
fn a_later_key_or_a_pending_focus_withdraws_the_stages_that_declare_it() {
    for cause in [EndCause::LaterKey, EndCause::PendingFocus] {
        for stage in [Stage::Caret, Stage::Read] {
            let mut rig = Rig::new();
            rig.up(APP);
            rig.probe(move |cx| ask(cx, stage, APP, 1));
            rig.took();
            rig.step(Input::Probe(says("later").raising(cause)));
            if stage == Stage::Caret {
                let withdrawn = format!("say Ended(Withdrawn({cause:?}))");
                assert_eq!(rig.took(), [&withdrawn, "say later", "cancel 40 Withdrawn"]);
            } else {
                assert_eq!(rig.took(), [""; 0]);
            }
        }
    }
}

#[test]
fn a_cause_that_holds_as_a_stage_asks_ends_it_unsent() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        cx.apply(|core| {
            core.push(says("later").raising(EndCause::LaterKey));
        })
        .await;
        ask(cx, Stage::Caret, APP, 1).await
    });
    assert_eq!(rig.took(), ["say Ended(Withdrawn(LaterKey))", "say later"]);
}

#[test]
fn a_job_that_asks_again_under_a_withdrawn_stage_is_ended() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        for _ in 0..2 {
            let (plan, _) = plan(1);
            let _ = cx.ask(Stage::Caret, APP, plan).await;
        }
        cx.apply(|core| core.say("unreached")).await;
        Ended::Done
    });
    let later = says("later").raising(EndCause::LaterKey);
    rig.defects = vec![Defect::AskedAgain(Stage::Caret.into())];
    rig.step(Input::Probe(later));
    assert_eq!(
        rig.took(),
        ["ask 40 Activate", "say later", "cancel 40 Withdrawn"]
    );
    assert_eq!(rig.defects, []);
}

/// Once another request has been answered, the stage may ask again.
#[test]
fn a_job_may_ask_again_after_another_wait() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        for stage in [Stage::Caret, Stage::Read, Stage::Caret] {
            let (plan, _) = plan(1);
            let _ = cx.ask(stage, APP, plan).await;
        }
        Ended::Done
    });
    rig.step(Input::Probe(says("later").raising(EndCause::LaterKey)));
    assert_eq!(
        rig.took(),
        ["ask 40 Activate", "ask 40 Activate", "cancel 40 Withdrawn"]
    );
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say later"]);
}

#[test]
fn the_foreground_leaving_its_window_stops_a_request() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Hanging, APP, 1));
    rig.took();
    foreground(&mut rig, follow, 1);
    assert_eq!(rig.took(), [""; 0], "the window is in front");
    let owned = fixtures::foreground(follow, 2, &[1]);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(owned)));
    assert_eq!(rig.took(), [""; 0], "the window owns the one in front");
    foreground(&mut rig, follow, 3);
    assert_eq!(
        rig.took(),
        [
            "say Ended(Withdrawn(ForegroundLeft))",
            "cancel 40 ForegroundStop"
        ]
    );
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
        foreground(&mut rig, follow, 2);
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
    let tell = fixtures::tell(follow, EventKind::UiaFocus, 7);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
    let told = rig.apply(|core| core.features.probe.told().to_vec());
    assert_eq!(told, [EventKind::UiaFocus]);
    let ended = Outcome::Ended(EndReason::FollowEnded);
    let listener = rig.generation(Peer::Listener);
    rig.send(listener, fixtures::ended(follow, ended));
    let why = Unanswered::Ended(EndReason::FollowEnded);
    assert_eq!(rig.woke(), [Woke::FollowEnded(why)]);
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
        let fake = &rig.peers[&rig.generation(APP)];
        fake.kept.keys().map(|id| id.number()).collect()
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
        let tell = fixtures::tell(follow, EventKind::UiaFocus, number);
        rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
    }
    assert_eq!(rig.took(), [""; 0]);
    let tell = fixtures::tell(follow, EventKind::UiaFocus, WINDOW);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
    assert_eq!(rig.took(), ["ack Listener"]);
    let fake = &rig.peers[&rig.generation(Peer::Listener)];
    assert_eq!(fake.kept.len(), 1, "the record names the last alone");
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
    foreground(&mut rig, follow, 2);
    assert_eq!(rig.took(), ["say Err(NotResponding)"]);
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
