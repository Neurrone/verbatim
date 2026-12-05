//! Requests of the front entry and of records, each with its one ending,
//! and the held views.

use std::marker::PhantomData;
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Ancestry, Done, MAX_DEPTH, MAX_NODES, Malformed, NodeRead, Relation, Results, StepOutcome,
    Subject, WalkEnd,
};
use verbatim_model::peer::{
    AbortedBy, EndReason, Id, IdRef, Item, Keeper, NoAnswer, Outcome, Plan, Refusal, RequestNumber,
    ToPeer, WINDOW, fixtures, step,
};
use verbatim_model::property::{PropertyId, PropertyValue, PropertyValues, RuntimeId};
use verbatim_model::request::FollowGroup;
use verbatim_model::{HANDLING_DEADLINE, UtteranceId};

use super::{
    APP, OTHER, Rig, activated, ask, at, baseline, caret_key, caret_read, ids, just_under, plan,
    says, unheld, watch, watches,
};
use crate::machinery::driver::CHECK;
use crate::probe::{self, Job, Nothing, Woke};
use crate::{
    Clipboard, Core, Cx, Decision, Defect, Desktop, Effect, Input, Peer, Speech, WorkDone,
};

/// The read of `node`.
fn read(node: u64) -> StepOutcome {
    let read = fixtures::node_read(node, 1, PropertyValues::default());
    StepOutcome::Done(Done::Read(read))
}

/// The answer of a read of one node, which it brings.
pub(super) fn found(node: u64) -> Outcome {
    let steps = vec![read(node)];
    Outcome::Result(Results { steps })
}

/// Has the application's outpost read a node.
async fn node(cx: &mut Cx) -> IdRef {
    node_of(cx, APP).await
}

/// Has `peer` read a node.
async fn node_of(cx: &mut Cx, peer: Peer) -> IdRef {
    let read = step::Read::<Nothing>::of(Subject::Focus).with_node();
    let found = cx.ask(&at(peer, 1), read).await;
    found.expect("read").node
}

/// The act on `node`.
fn act(node: &IdRef) -> step::Activate {
    step::Activate {
        subject: node.into(),
    }
}

/// The application's record request, answered by the probe's record.
fn call(rig: &mut Rig) {
    rig.does(move |cx| {
        cx.call(&at(APP, 1), plan().0, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
    });
}

#[test]
fn every_ending_of_a_request_reaches_the_job_once() {
    for (outcome, said) in [
        (activated(), "say Ok(None)"),
        (Outcome::NotThere, "say NotThere"),
        (Outcome::NotResponding, "say NotResponding"),
        (Outcome::Refused(Refusal::Unsupported), "say Unsupported"),
        (Outcome::Ended(EndReason::FollowEnded), "say WatchEnded"),
    ] {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.probe(|cx| ask(cx, APP, 1));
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
    rig.probe(|cx| ask(cx, APP, 1));
    rig.took();
    let empty = Results { steps: Vec::new() };
    rig.answer(APP, Outcome::Result(empty));
    assert_eq!(rig.took(), ["say Malformed"]);
    rig.step(Input::Undecoded(outpost));
    assert_eq!(
        rig.decisions.last(),
        Some(&Decision::Malformed(outpost, None))
    );
    rig.probe(|cx| ask(cx, APP, 1));
    assert_eq!(rig.took(), ["ask 40 Activate"]);
}

/// Each brings an object, which its reader lets go of only once Core has
/// counted the message.
#[test]
fn a_message_that_is_late_or_does_not_decode_is_counted() {
    let kept = [true, false].map(|late| {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.probe(|cx| ask(cx, APP, 1));
        if late {
            rig.pass(HANDLING_DEADLINE);
            rig.answer(APP, found(1));
        } else {
            let from = rig.generation(APP);
            let mut answer = fixtures::ended(rig.last(APP), found(1));
            assert!(rig.peers.entry(from).or_default().send(&mut answer));
            rig.step(Input::Undecoded(from));
        }
        rig.kept(APP)
    });
    assert_eq!(kept, [ids(&[]), ids(&[])]);
}

#[test]
fn a_request_past_its_due_time_is_cancelled_and_its_late_answer_dropped() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, APP, 1));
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
            let _ = cx.ask(&at(APP, 1), plan().0).await;
        }
        let unsent = cx.ask(&at(APP, 1), plan().0).await;
        let unsent = format!("{:?}", unsent.map(|_| ()));
        cx.say(unsent);
        Ok(())
    });
    rig.pass(just_under(HANDLING_DEADLINE));
    rig.answer(APP, activated());
    rig.took();
    rig.pass(Duration::from_micros(1));
    assert_eq!(
        rig.took(),
        ["say Err(NotResponding)", "cancel 40 Withdrawn"]
    );
}

#[test]
fn the_windows_of_the_requests_out_are_checked_each_half_second() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, APP, 1));
    rig.took();
    let number = rig.last(APP);
    for checks in 1..3 {
        rig.pass(CHECK);
        assert_eq!(rig.checked, vec![vec![number]; checks]);
        assert_eq!(rig.took(), [""; 0]);
    }
    rig.hung.push(fixtures::window(1).handle);
    rig.pass(CHECK);
    assert_eq!(rig.took(), ["say NotResponding", "cancel 40 Withdrawn"]);
    rig.pass(CHECK * 2);
    assert_eq!(rig.checked.len(), 3, "none is out");
}

#[test]
fn a_request_refused_as_hung_was_never_sent() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, APP, 1));
    rig.took();
    let number = rig.last(APP);
    rig.step(Input::RefusedHung(number));
    assert_eq!(rig.took(), ["say NotResponding"]);
}

#[test]
fn a_question_to_a_reader_that_waits_to_be_run_again_ends_at_once() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::PipeEnded(rig.generation(APP)));
    rig.pass(Duration::ZERO);
    rig.took();
    // The second failure's replacement waits a second.
    rig.step(Input::PipeEnded(rig.generation(APP)));
    rig.probe(|cx| ask(cx, APP, 1));
    assert_eq!(rig.took(), ["say ReaderEnded"]);
}

/// The running job `script` of a held key, which first reads the caret.
fn reading<F: Future<Output = Result<(), NoAnswer>> + 'static>(
    script: impl FnOnce(Cx) -> F + Send + 'static,
) -> (Rig, RequestNumber) {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    caret_key(&mut rig, script);
    (rig, follow)
}

#[test]
fn a_command_or_focus_ends_a_caret_watch_alone() {
    type Arrives = fn(&mut Rig, RequestNumber);
    let arrivals: [(Arrives, _); 3] = [
        (|rig, _| unheld(rig, says("later")), Some("Command")),
        (
            |rig, follow| rig.tell(follow, EventKind::UiaFocus, 1),
            Some("Focus"),
        ),
        (
            |rig, follow| rig.tell(follow, EventKind::NameChange, 1),
            None,
        ),
    ];
    for (arrives, by) in arrivals {
        let (mut rig, follow) = reading(watches);
        arrives(&mut rig, follow);
        assert_eq!(rig.took(), ["ask 40 Caret"], "a read goes on");

        let (mut rig, follow) = reading(watches);
        rig.answer(APP, caret_read());
        let did = ["ask 40 Caret", "keys held 1", "ask 40 WaitForCaret"];
        assert_eq!(rig.took(), did);
        arrives(&mut rig, follow);
        let took = rig.took();
        match by {
            Some(by) => {
                assert_eq!(took[0], format!("say {by}Waiting"));
                assert_eq!(took[took.len() - 1], "cancel 40 Withdrawn");
            }
            None => assert_eq!(took, [""; 0]),
        }
    }
}

#[test]
fn a_caret_watch_asked_behind_a_command_is_never_sent() {
    let (mut rig, _) = reading(watches);
    unheld(&mut rig, says("later"));
    rig.took();
    rig.answer(APP, caret_read());
    let did = ["keys held 1", "say CommandWaiting", "say later"];
    assert_eq!(rig.took(), did);
    let ended = |it: &Decision| matches!(it, Decision::Aborted(_, AbortedBy::Command));
    assert!(rig.decisions.iter().any(ended));
}

/// The question is no watch, so the waiting command does not end it.
#[test]
fn a_job_may_ask_again_after_its_caret_watch_ended() {
    let (mut rig, _) = reading(|mut cx| async move {
        let from = baseline(&mut cx).await;
        watch(&mut cx, from).await;
        let _ = cx.blocking(Clipboard::read()).await;
        ask(cx, APP, 1).await
    });
    rig.answer(APP, caret_read());
    unheld(&mut rig, says("later"));
    let work = rig.work.expect("work began");
    rig.took();
    rig.step(Input::Worked(work, Some(WorkDone::Read(None))));
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say later"]);
}

#[test]
fn a_job_that_asks_on_after_its_due_time_finishes() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        for _ in 0..2 {
            let _ = cx.ask(&at(APP, 1), plan().0).await;
        }
        ask(cx, APP, 1).await
    });
    rig.pass(just_under(HANDLING_DEADLINE));
    rig.took();
    rig.pass(Duration::from_micros(1));
    assert_eq!(rig.took(), ["say NotResponding", "cancel 40 Withdrawn"]);
}

#[test]
fn a_records_request_wakes_it_with_each_ending() {
    let mut rig = Rig::new();
    rig.up(APP);
    call(&mut rig);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), [Woke::Answered]);
    call(&mut rig);
    rig.answer(APP, Outcome::NotThere);
    assert_eq!(rig.woke(), [Woke::Unanswered(NoAnswer::NotThere)]);
    call(&mut rig);
    rig.pass(HANDLING_DEADLINE);
    assert_eq!(rig.woke(), [Woke::Unanswered(NoAnswer::NotResponding)]);
    call(&mut rig);
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost));
    let ended = NoAnswer::ReaderEnded;
    assert_eq!(rig.woke(), [Woke::Unanswered(ended)]);
}

/// A record's request waits for its reader to start as a job's does, and
/// ends unsent by its own endings alone.
#[test]
fn a_records_request_waiting_for_its_reader_is_sent_at_its_ready() {
    let mut rig = Rig::new();
    rig.does(|cx| cx.serve(APP));
    call(&mut rig);
    rig.took();
    rig.goes_to(&[2]);
    rig.ready(APP);
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), [Woke::Answered]);
}

#[test]
fn a_records_request_dropped_or_out_of_time_before_its_reader_starts_is_never_sent() {
    for dropped in [true, false] {
        let mut rig = Rig::new();
        rig.does(|cx| cx.serve(APP));
        call(&mut rig);
        if dropped {
            rig.change(|core| core.features.probe.keep_call(None));
            assert_eq!(rig.woke(), []);
        } else {
            rig.pass(HANDLING_DEADLINE);
            assert_eq!(rig.woke(), [Woke::Unanswered(NoAnswer::NotResponding)]);
        }
        rig.took();
        rig.ready(APP);
        assert_eq!(rig.took(), [""; 0]);
    }
}

#[test]
fn a_records_request_on_a_hung_window_wakes_it() {
    let hung = [Woke::Unanswered(NoAnswer::NotResponding)];
    let mut rig = Rig::new();
    rig.up(APP);
    call(&mut rig);
    let refused = rig.last(APP);
    rig.step(Input::RefusedHung(refused));
    assert_eq!(rig.woke(), hung);
    call(&mut rig);
    rig.hung.push(fixtures::window(1).handle);
    rig.pass(CHECK);
    assert_eq!(rig.woke(), hung);
}

#[test]
fn a_record_that_drops_its_request_cancels_it() {
    let mut rig = Rig::new();
    rig.up(APP);
    call(&mut rig);
    rig.took();
    rig.change(|core| core.features.probe.keep_call(None));
    assert_eq!(rig.took(), ["cancel 40 Withdrawn"]);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), []);
}

/// Has the probe's record watch a node of the application's, by this request.
pub(super) fn watch_node(rig: &mut Rig) -> RequestNumber {
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let node = node(&mut cx).await;
        cx.watch(&node, FollowGroup::Base, probe::told)
            .keep(|core, watch| core.features.probe.keep_follow(Some(watch)));
        Ok(())
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.took(), ["ask 40 Read", "ask 40 Follow"]);
    rig.last(APP)
}

#[test]
fn an_event_under_the_desktops_watch_reaches_its_job() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.tell(follow, EventKind::UiaFocus, 7);
    assert_eq!(rig.woke(), []);
    let told = rig.change(|core| core.features.probe.told().to_vec());
    assert_eq!(told.len(), 1);
}

/// What it is told before then is no ending, and reaches its job.
#[test]
fn a_watchs_ending_alone_is_logged_as_one() {
    let mut rig = Rig::new();
    let watch = watch_node(&mut rig);
    let tell = fixtures::tell(EventKind::NameChange, 7);
    rig.item(APP, watch, Item::Event(Box::new(tell)));
    assert_eq!(rig.driver.core().features.probe.told().len(), 1);
    assert_eq!(rig.decisions, []);
    rig.answer(APP, Outcome::Ended(EndReason::FollowEnded));
    let ended = Decision::WatchEnded(watch, NoAnswer::WatchEnded);
    assert_eq!(rig.decisions, [ended]);
    assert_eq!(rig.woke(), []);
}

/// It ends once, and a second ending is late.
#[test]
fn a_watch_that_cannot_be_opened_ends_and_is_logged() {
    for (outcome, why) in [
        (Outcome::NotResponding, NoAnswer::NotResponding),
        (Outcome::Ended(EndReason::FollowEnded), NoAnswer::WatchEnded),
        (Outcome::NotThere, NoAnswer::NotThere),
        (
            Outcome::Refused(Refusal::Unsupported),
            NoAnswer::Unsupported,
        ),
        (activated(), NoAnswer::Malformed),
    ] {
        let mut rig = Rig::new();
        let watch = watch_node(&mut rig);
        rig.answer(APP, outcome);
        assert_eq!(rig.took(), [""; 0], "it is not cancelled");
        let mut logged = vec![Decision::WatchEnded(watch, why)];
        if why == NoAnswer::Malformed {
            let outpost = rig.generation(APP);
            logged.insert(0, Decision::Malformed(outpost, Some(Malformed::Kind)));
        }
        assert_eq!(rig.decisions, logged);
        rig.answer(APP, Outcome::Ended(EndReason::FollowEnded));
        logged.push(Decision::Late(watch));
        assert_eq!(rig.decisions, logged);
        assert_eq!(rig.woke(), []);
    }
}

#[test]
fn dropping_a_follow_cancels_it() {
    let mut rig = Rig::new();
    watch_node(&mut rig);
    rig.change(|core| core.features.probe.keep_follow(None));
    assert_eq!(rig.took(), ["cancel 40 Withdrawn"]);
    let open = &rig.peers[&rig.generation(APP)].open;
    assert_eq!(open.len(), 0);
}

#[test]
fn a_call_waiting_for_its_reader_is_sent_at_its_ready_unless_dropped() {
    for dropped in [false, true] {
        let mut rig = Rig::new();
        call(&mut rig);
        assert_eq!(rig.woke(), []);
        if dropped {
            rig.change(|core| core.features.probe.keep_call(None));
        }
        rig.took();
        rig.ready(APP);
        let sent: &[&str] = if dropped { &[] } else { &["ask 40 Activate"] };
        assert_eq!(rig.took(), sent);
    }
}

/// A node is kept while the job that read it has it, then while a record
/// does, and not after.
#[test]
fn a_reader_keeps_what_core_names_and_nothing_else() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        for _ in 0..2 {
            let node = node(&mut cx).await;
            cx.change(move |core| core.features.probe.keep_node(Some(node)));
        }
        ask(cx, APP, 1).await
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.keeps(APP), ids(&[1]));
    rig.answer(APP, found(2));
    assert_eq!(rig.keeps(APP), ids(&[2]), "the record names it alone");
    rig.answer(APP, activated());
    rig.change(|core| core.features.probe.keep_node(None));
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// An event's element is kept while its job waits, and not once a newer one
/// replaces it.
#[test]
fn a_waiting_entrys_ids_are_kept_and_a_replaced_ones_are_not() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.probe(|cx| ask(cx, APP, 1));
    rig.tell(follow, EventKind::NameChange, 1);
    assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
    rig.tell(follow, EventKind::NameChange, 2);
    assert_eq!(rig.kept(Peer::Listener), ids(&[2]));
}

#[test]
fn a_dump_shows_where_the_front_waits_and_every_request_out() {
    let mut rig = Rig::new();
    rig.up(APP);
    let before = rig.driver.dump().requests().to_vec();
    rig.probe(|cx| ask(cx, APP, 1));
    let dump = rig.driver.dump();
    let front = dump.front().expect("a job runs");
    assert_eq!(front.job(), "probe");
    assert!(front.at().file().ends_with("tests.rs"), "{front:?}");
    let mut requests = dump.requests().to_vec();
    requests.retain(|number| !before.contains(number));
    assert_eq!(requests, [rig.last(APP)]);
}

/// Its job goes on, and has a copy until the second read.
#[test]
fn dropping_the_last_copy_frees_an_object() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let first = node(&mut cx).await;
        let copy = first.clone();
        drop(first);
        node(&mut cx).await;
        drop(copy);
        ask(cx, APP, 1).await
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.keeps(APP), ids(&[1]));
    rig.answer(APP, found(2));
    assert_eq!(rig.keeps(APP), ids(&[]));
}

#[test]
fn dropping_a_whole_answer_frees_what_it_brought() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let mut plan = Plan::new();
        for _ in 0..2 {
            let read = step::Read::<Nothing>::of(Subject::Focus);
            plan.add(read.with_node());
        }
        let answers = cx.ask(&at(APP, 1), plan).await;
        node(&mut cx).await;
        drop(answers);
        ask(cx, APP, 1).await
    });
    let steps = vec![read(1), read(2)];
    rig.answer(APP, Outcome::Result(Results { steps }));
    assert_eq!(rig.keeps(APP), ids(&[1, 2]));
    rig.answer(APP, found(3));
    assert_eq!(rig.keeps(APP), ids(&[]));
}

/// The record takes another while a job still acts on the first.
#[test]
fn an_object_stays_while_a_job_uses_it_though_its_record_replaced_it() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let first = node(&mut cx).await;
        cx.change(move |core| core.features.probe.keep_node(Some(first)));
        Ok(())
    });
    rig.answer(APP, found(1));
    rig.probe(|mut cx: Cx| async move {
        let first = cx.read(|core| core.features.probe.node().cloned());
        let first = first.expect("the record keeps it");
        let second = node(&mut cx).await;
        cx.change(move |core| core.features.probe.keep_node(Some(second)));
        let _ = cx.ask(&first, act(&first)).await;
        Ok(())
    });
    rig.answer(APP, found(2));
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.keeps(APP), ids(&[1, 2]));
    rig.answer(APP, activated());
    assert_eq!(rig.kept(APP), ids(&[2]));
}

/// Two elements of one watch are never taken for one.
#[test]
fn one_question_names_the_elements_of_two_events() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.tell(follow, EventKind::UiaFocus, 1);
    rig.tell(follow, EventKind::UiaFocus, 2);
    rig.probe(|mut cx: Cx| async move {
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let mut plan = Plan::new();
        for element in &elements {
            plan.add(step::Activate {
                subject: Subject::Token(element.0.clone()),
            });
        }
        let _ = cx.ask(&elements[0].0, plan).await;
        Ok(())
    });
    assert_eq!(rig.named, ids(&[1, 2]));
}

/// A node's read, with the runtime id `runtime_id`, if it has one.
fn identified(node: u64, runtime_id: Option<i32>) -> NodeRead {
    let mut read = fixtures::node_read(node, 1, PropertyValues::default());
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::RuntimeId {
            let id = runtime_id.map(|id| RuntimeId(vec![42, id]));
            answer.value = id.map(PropertyValue::RuntimeId);
        }
    }
    read
}

/// Has the listener told of a focus, whose job reads its element and then
/// finds its node. The listener answers with the read of `element`, and `line`.
fn hears(element: Option<i32>, line: StepOutcome) -> Rig {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.tell(follow, EventKind::UiaFocus, 1);
    rig.probe(|mut cx: Cx| async move {
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let heard = cx.read_event::<Nothing>(&elements[0].0, Vec::new(), MAX_DEPTH);
        let heard = heard.await?;
        let line = heard.line.as_ref().map(|line| line.ancestors.len());
        cx.say(format!("{line:?}"));
        let found = cx.find_focus(&heard).await;
        cx.say(format!("{:?}", found.map(|node| node.id())));
        Ok(())
    });
    assert_eq!(rig.took(), ["ask Listener Read Ancestors"]);
    assert_eq!(rig.named, ids(&[1, 1]));
    let read = StepOutcome::Done(Done::Read(identified(2, element)));
    let steps = vec![read, line];
    rig.answer(Peer::Listener, Outcome::Result(Results { steps }));
    rig
}

#[test]
fn an_events_element_is_read_and_the_listener_keeps_nothing_more() {
    let ancestry = Ancestry {
        ancestors: vec![identified(3, None), identified(4, None)],
        end: WalkEnd::Top,
    };
    for (line, said) in [
        (StepOutcome::Done(Done::Ancestors(ancestry)), "say Ok(2)"),
        (StepOutcome::Failed, "say Err(Failed)"),
    ] {
        let mut rig = hears(Some(1), line);
        assert_eq!(rig.took(), [said, "ask 40 Read"]);
        assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
    }
}

#[test]
fn a_focus_has_a_node_only_if_the_focused_element_is_its_own() {
    let node = format!("say Ok({:?})", ids(&[5])[0]);
    let missing = "say Err(NotThere)";
    for (element, focused, said) in [
        (Some(1), Some(1), node.as_str()),
        (Some(1), Some(2), missing),
        (Some(1), None, missing),
        (None, Some(1), missing),
        (None, None, missing),
    ] {
        let mut rig = hears(element, StepOutcome::Failed);
        rig.took();
        let steps = vec![StepOutcome::Done(Done::Read(identified(5, focused)))];
        rig.answer(APP, Outcome::Result(Results { steps }));
        assert_eq!(rig.took(), [said], "{element:?} {focused:?}");
    }
}

/// A question about the new focus also names the old focus's ancestors.
#[test]
fn a_question_is_judged_by_the_window_of_what_it_is_about() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let node = node(&mut cx).await;
        let (mut plan, _) = plan();
        plan.add(act(&node));
        let _ = cx.ask(&at(APP, 2), plan).await;
        Ok(())
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.judged, Some(fixtures::window(2).handle));
}

/// The id of what another reader keeps.
fn elsewhere() -> Id {
    Id::mint(Keeper::Elsewhere, 0)
}

/// Both readers gave their node the same id.
#[test]
fn a_question_can_mention_another_readers_object() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    rig.probe(|mut cx: Cx| async move {
        let first = node(&mut cx).await;
        let second = node_of(&mut cx, OTHER).await;
        let which = step::IsOneOf {
            subject: Subject::Focus,
            equal: Some(first),
            at_address: vec![second],
        };
        let _ = cx.ask(&at(OTHER, 1), which).await;
        Ok(())
    });
    rig.answer(APP, found(1));
    rig.answer(OTHER, found(1));
    assert_eq!(rig.took().last().unwrap(), "ask 50 IsOneOf");
    assert_eq!(rig.named, [vec![elsewhere()], ids(&[1])].concat());
}

/// An application's node is named first, in a window of its own.
#[test]
fn a_question_about_the_desktop_is_judged_by_what_its_own_reader_keeps() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.tell(follow, EventKind::UiaFocus, 7);
    rig.probe(|mut cx: Cx| async move {
        let node = node(&mut cx).await;
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let mut plan = Plan::new();
        plan.add(act(&node));
        plan.add(step::Activate {
            subject: Subject::Token(elements[0].0.clone()),
        });
        let _ = cx.ask(Desktop, plan).await;
        Ok(())
    });
    let read = fixtures::node_read(1, 2, PropertyValues::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, Outcome::Result(Results { steps }));
    assert_eq!(rig.named, [vec![elsewhere()], ids(&[7])].concat());
    assert_eq!(rig.judged, Some(fixtures::window(1).handle));
}

/// Two reads find one object under one id.
#[test]
fn an_id_that_arrives_twice_is_held_until_both_its_references_go() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let earlier = node(&mut cx).await;
        let later = node(&mut cx).await;
        let _ = cx.ask(&later, act(&later)).await;
        drop(later);
        let _ = cx.ask(&earlier, act(&earlier)).await;
        Ok(())
    });
    rig.answer(APP, found(1));
    rig.answer(APP, found(1));
    rig.answer(APP, activated());
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.keeps(APP), ids(&[1]));
    rig.answer(APP, activated());
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// A job's question keeps its objects when the job has no other copy, and so
/// does a watch, until each ends.
#[test]
fn a_question_and_a_watch_keep_what_they_name() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let asked = act(&node(&mut cx).await);
        let _ = cx.ask(&at(APP, 1), asked).await;
        let watched = node(&mut cx).await;
        cx.watch(&watched, FollowGroup::Base, probe::told)
            .keep(|core, watch| core.features.probe.keep_follow(Some(watch)));
        Ok(())
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.keeps(APP), ids(&[1]));
    assert_eq!(rig.kept(APP), ids(&[1]));
    rig.answer(APP, activated());
    assert_eq!(rig.keeps(APP), ids(&[]));
    rig.answer(APP, found(2));
    assert_eq!(rig.kept(APP), ids(&[2]));
    rig.change(|core| core.features.probe.keep_follow(None));
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// One full read replaces another unlogged, and so does a third beside them.
#[test]
fn core_logs_once_for_each_run_of_a_reader_that_it_holds_too_many_objects() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let mut held = Vec::new();
        for read in 0..7 {
            let related = step::Related::<Nothing> {
                subject: Subject::Focus,
                relation: Relation::ControllerFor,
                set: PhantomData,
            };
            let found = cx.ask(&at(APP, 1), related).await;
            if read == 1 {
                held.clear();
            }
            held.push(found);
        }
        Ok(())
    });
    let nodes = u64::from(MAX_NODES);
    for (read, logged) in [(0, 0), (1, 0), (2, 0), (3, 0), (4, 1), (5, 1)] {
        let nodes = (0..nodes).map(|node| nodes * read + node);
        let nodes = nodes.map(|node| fixtures::node_read(node, 1, PropertyValues::default()));
        let steps = vec![StepOutcome::Done(Done::Related(nodes.collect()))];
        rig.answer(APP, Outcome::Result(Results { steps }));
        let many = |it: &&Decision| matches!(it, Decision::ManyHeld(..));
        assert_eq!(rig.decisions.iter().filter(many).count(), logged, "{read}");
    }
    assert_eq!(
        rig.driver.dump().held().last().map(|held| held.1),
        Some(5 * 4_096)
    );
}

#[test]
fn a_step_naming_another_plans_is_never_sent() {
    let mut rig = Rig::new();
    rig.up(APP);
    let last = rig.change(Core::mint);
    let next = RequestNumber(last.0.saturating_add(1));
    rig.defects = vec![Defect::Plan(next)];
    rig.probe(|mut cx: Cx| async move {
        let (_, other) = plan();
        let (mut plan, _) = plan();
        plan.add(step::Activate {
            subject: plan.result(&other),
        });
        let got = cx.ask(&at(APP, 1), plan).await;
        cx.say(format!("{:?}", got.map(|_answers| ())));
        Ok(())
    });
    assert_eq!(rig.took(), ["say Err(Malformed)"]);
    assert_eq!(rig.defects, []);
}

#[test]
fn answers_read_through_another_plans_handle_are_a_defect() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let (_, other) = plan();
        let got = cx.ask(&at(APP, 1), plan().0).await;
        let got = got.expect("answered").get(other);
        cx.say(format!("{got:?}"));
        Ok(())
    });
    rig.defects = vec![Defect::Misread(rig.last(APP))];
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Err(Malformed)"]);
    assert_eq!(rig.defects, []);
}

/// A commit asks its follow, and then takes the node into its record.
#[test]
fn a_call_may_name_an_id_the_next_change_moves_into_a_record() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let node = node(&mut cx).await;
        cx.watch(&node, FollowGroup::Base, probe::told)
            .keep(move |core, watch| core.features.probe.commit(Some(node), watch));
        Ok(())
    });
    rig.took();
    rig.answer(APP, found(1));
    assert_eq!(rig.took(), ["ask 40 Follow"]);
    assert_eq!(rig.named, ids(&[1]));
}

/// A reader with nothing asked of it hears how far Core is once its window
/// is full.
#[test]
fn a_full_window_is_acknowledged() {
    let mut rig = Rig::new();
    // It sends events alone.
    rig.deaf.insert(rig.generation(Peer::Listener));
    let follow = rig.listening();
    assert_eq!(rig.watch, Some(follow));
    for number in 1..WINDOW {
        rig.tell(follow, EventKind::UiaFocus, number);
    }
    assert_eq!(rig.took(), [""; 0]);
    rig.tell(follow, EventKind::UiaFocus, WINDOW);
    assert_eq!(rig.took(), ["ack Listener"]);
    let side = &rig.peers[&rig.generation(Peer::Listener)];
    assert_eq!(side.kept.len(), 2, "the record names the last two alone");
}

/// An ask the shell refuses to send tells the reader nothing.
#[test]
fn a_full_window_is_acknowledged_after_an_ask_refused_as_hung() {
    let mut rig = Rig::new();
    // It sends events alone.
    rig.deaf.insert(rig.generation(Peer::Listener));
    let follow = rig.listening();
    assert_eq!(rig.watch, Some(follow));
    for number in 1..WINDOW {
        rig.tell(follow, EventKind::UiaFocus, number);
    }
    rig.probe(|mut cx: Cx| async move {
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let _ = cx.ask(&elements[0].0, plan().0).await;
        Ok(())
    });
    let refused = rig.last(Peer::Listener);
    rig.step(Input::RefusedHung(refused));
    rig.took();
    rig.tell(follow, EventKind::UiaFocus, WINDOW);
    assert_eq!(rig.took(), ["ack Listener"]);
}

async fn copy(mut cx: Cx) -> Result<(), NoAnswer> {
    let copied = cx.blocking(Clipboard::write("text".to_owned())).await;
    cx.say(format!("{copied:?}"));
    Ok(())
}

#[test]
fn blocking_work_answers_its_job() {
    for (ending, said) in [
        (Some(WorkDone::Written(())), "say Ok(())"),
        (None, "say Err(NotResponding)"),
    ] {
        let mut rig = Rig::new();
        rig.probe(copy);
        assert_eq!(rig.took(), ["work WriteClipboard(\"text\")"]);
        rig.pass(just_under(HANDLING_DEADLINE));
        rig.took();
        let work = rig.work.expect("work began");
        rig.step(Input::Worked(work, ending));
        assert_eq!(rig.took(), [said]);
    }
}

#[test]
fn an_utterance_queues_the_jobs_of_its_own_marks() {
    let mut rig = Rig::new();
    let listen = rig.last(Peer::Speech);
    rig.does(|cx| {
        cx.say_marked(Speech::at_mark(probe::spoken(5)).then("text"))
            .keep(|core, speech| core.features.probe.keep_speech(5, speech));
        cx.say("unawaited");
    });
    assert_eq!(rig.driver.dump().utterances(), 1);
    for utterance in [UtteranceId(1), UtteranceId(2)] {
        rig.item(Peer::Speech, listen, Item::Mark { utterance, mark: 0 });
        rig.item(Peer::Speech, listen, Item::Ended { utterance });
    }
    assert_eq!(rig.woke(), [Woke::Spoken(5)]);
    assert_eq!(rig.driver.dump().utterances(), 0);
}

/// The node a record's read finds is its record's from the job that brings the
/// answer.
#[test]
fn a_records_answer_brings_its_ids() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.does(|cx| {
        let read = step::Read::<Nothing>::of(Subject::Focus).with_node();
        cx.call(&at(APP, 1), read, probe::found)
            .keep(|core, read| core.features.probe.keep_read(read));
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.woke(), [Woke::Answered]);
    assert!(rig.change(|core| core.features.probe.node().is_some()));
}

/// A request out keeps what it names, though its record names it no more.
#[test]
fn a_records_request_keeps_the_ids_it_names() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let (mut plan, acts) = (Plan::new(), act(&node(&mut cx).await));
        plan.add(acts);
        cx.call(&at(APP, 1), plan, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
        Ok(())
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.kept(APP), ids(&[1]));
    rig.change(|core| core.features.probe.keep_call(None));
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// The record's question alone named the node.
#[test]
fn what_a_job_lets_go_of_ends_before_what_it_asks_next() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let (mut plan, acts) = (Plan::new(), act(&node(&mut cx).await));
        plan.add(acts);
        cx.call(&at(APP, 1), plan, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
        cx.change(|core| core.features.probe.keep_call(None));
        ask(cx, APP, 1).await
    });
    let answer = fixtures::ended(rig.last(APP), found(1));
    let answer = Input::Answer(rig.generation(APP), answer);
    let effects = rig.driver.step(answer, rig.now).into_iter();
    let held = effects.filter_map(|effect| match effect {
        Effect::Send(_, ToPeer::Ask(ask), _) => Some(ask.held.ids.len()),
        _ => None,
    });
    assert_eq!(held.collect::<Vec<_>>(), [1, 0]);
}

/// A job that pumps still has what it read before.
#[test]
fn a_paused_jobs_ids_are_kept() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx: Cx| async move {
        let node = node(&mut cx).await;
        cx.queue(Job::new("pumped", |cx| ask(cx, APP, 1)));
        cx.run_pending().await;
        drop(node);
        Ok(())
    });
    rig.answer(APP, found(1));
    assert_eq!(rig.keeps(APP), ids(&[1]));
}

/// Has a job read node 1, and then queue a job that waits for another
/// application and one that acts on the node.
fn queues_a_job_about_a_node(rig: &mut Rig) {
    rig.up(APP);
    rig.up(OTHER);
    rig.probe(|mut cx: Cx| async move {
        let node = node(&mut cx).await;
        cx.queue(Job::new("between", |cx| ask(cx, OTHER, 1)));
        cx.queue(Job::new("acts", move |mut cx: Cx| async move {
            let got = cx.ask(&node, act(&node)).await;
            cx.say(format!("{got:?}"));
            Ok(())
        }));
        Ok(())
    });
    rig.took();
    rig.answer(APP, found(1));
    assert_eq!(rig.took(), ["ask 50 Activate"]);
}

#[test]
fn a_queued_job_keeps_the_ids_it_names_until_it_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    assert_eq!(rig.kept(APP), ids(&[1]));
    rig.took();
    rig.answer(OTHER, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "ask 40 Activate"]);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)"]);
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// It runs all the same, and gives up.
#[test]
fn a_queued_jobs_question_is_not_sent_when_the_reader_it_names_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    rig.step(Input::PipeEnded(rig.generation(APP)));
    rig.answer(OTHER, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say Err(NotThere)"]);
}
