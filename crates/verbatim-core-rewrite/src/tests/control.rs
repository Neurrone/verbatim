//! What the control plane asks of the reducer: whether Core is idle, its
//! quit, and its focus report
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The
//! harness").

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::peer::Outcome;
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};

use super::{APP, CHILD, OTHER, Reply as Said, Rig, ask};
use crate::{Answered, Committed, ControlInput, HarnessNumber, Idleness, Input, Peer, Reply};

/// A wait for idleness, and where its answer arrives.
fn await_idle(after: Option<u64>, within: Duration) -> (Input, Receiver<Answered<Idleness>>) {
    let (answers, answered) = channel();
    let reply = Reply::new(move |answer| {
        let _ = answers.send(answer);
    });
    let input = Input::Control(ControlInput::AwaitIdle {
        after: after.map(HarnessNumber::new),
        within,
        reply,
    });
    (input, answered)
}

/// The one answer given so far, which must be the only one.
fn answered(answers: &Receiver<Answered<Idleness>>) -> Option<Answered<Idleness>> {
    let first = answers.try_recv().ok();
    assert!(answers.try_recv().is_err(), "answered once");
    first
}

const LONG: Duration = Duration::from_secs(60);

/// A round asks the listener and each assigned outpost up, and no outpost
/// with no program; once each has answered, the waiter is answered idle,
/// after speech.
#[test]
fn a_round_asks_each_reader_up_and_answers_idle_once_each_answers() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(answered(&answers), None);
    assert_eq!(rig.answer(APP, Said::Idle), ["answer idle after speech"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// Only Core's pool and own outpost up, no reader is asked: an outpost with
/// no program decodes no barrier.
#[test]
fn an_outpost_with_no_program_is_not_asked() {
    let mut rig = Rig::pooled();
    rig.listening();
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 7 Barrier"]);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(
        rig.answer(Peer::Outpost(super::OWN), Said::Idle),
        ["answer idle after speech"]
    );
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// A waiter for the harness's key 3 is not answered while Core has taken
/// key 2 and all else is idle; once key 3 is taken, one round answers it.
#[test]
fn a_waiter_waits_for_its_numbered_key() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.step(Input::HarnessKey(HarnessNumber::new(2))).nothing();
    let (input, answers) = await_idle(Some(3), LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.step(Input::HarnessKey(HarnessNumber::new(3))),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(rig.answer(APP, Said::Idle), ["answer idle after speech"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// Work sent to a reader after the round asked it, here a request a job
/// asks once one reader has answered, makes the round's answers no
/// evidence: no waiter is answered, and a later round, begun once Core's
/// work is done, answers it.
#[test]
fn work_sent_during_a_round_makes_a_later_round_answer() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(
        rig.step(input),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    // The request is answered, so Core's own work is done again.
    assert_eq!(rig.answer(APP, Outcome::NotThere), ["say NotThere"]);
    // The other reader's answer ends the round, which saw a request since
    // it asked: it answers nothing, and a new round asks again.
    assert_eq!(
        rig.answer(OTHER, Said::Idle),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    assert_eq!(answered(&answers), None);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    assert_eq!(rig.answer(OTHER, Said::Idle), ["answer idle after speech"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// A waiter arriving during a round is answered only by a later one: the
/// round asked before it arrived.
#[test]
fn a_waiter_arriving_mid_round_is_answered_by_a_later_round() {
    let mut rig = Rig::listening_with(&[APP]);
    let (first, first_answers) = await_idle(None, LONG);
    assert_eq!(rig.step(first), ["ask Listener Barrier", "ask 40 Barrier"]);
    let (second, second_answers) = await_idle(None, LONG);
    rig.step(second).nothing();
    // The second's arrival minted a number since the round asked, so the
    // round answers neither, and a new one starts.
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(
        rig.answer(APP, Said::Idle),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(answered(&first_answers), None);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(
        rig.answer(APP, Said::Idle),
        ["answer idle after speech", "answer idle after speech"]
    );
    assert_eq!(
        answered(&first_answers),
        Some(Answered::Given(Idleness::Idle))
    );
    assert_eq!(
        answered(&second_answers),
        Some(Answered::Given(Idleness::Idle))
    );
}

/// A barrier unanswered by its deadline fails the round's waiters, naming
/// its reader; its sibling's later answer changes nothing, and no round
/// starts while a barrier is out.
#[test]
fn a_barrier_given_up_answers_not_idle_naming_its_reader() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(
        rig.step(input),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    // Its reader answers its pings, but not the barrier, which is
    // withdrawn at its deadline.
    assert_eq!(
        rig.pass(HANDLING_DEADLINE),
        [
            "answer NotIdle(Outstanding { awaited_input: None, handled_input: None, unanswered: [Pid(1000)], queue: 0, front: None, requests: 0, unsettled: 0, utterances: 0, dues: 0 })",
            "cancel 50 Withdrawn"
        ]
    );
    let Some(Answered::Given(Idleness::NotIdle(outstanding))) = answered(&answers) else {
        panic!("answered not idle");
    };
    assert_eq!(outstanding.unanswered(), [CHILD]);
}

/// A reader that ends mid-round answers its barrier by its end.
#[test]
fn a_reader_ended_mid_round_answers_its_barrier() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(
        rig.step(input),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    let outpost = rig.generation(OTHER);
    rig.lingering.insert(outpost);
    // Its end answers its barrier, but its child ending is work: the
    // round is answered no evidence, and the next, once it has exited,
    // asks the reader left.
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    assert_eq!(answered(&answers), None);
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    // Its run again waits out its failure, which is work: the waiter
    // waits on, and is not failed.
    rig.step(Input::Exited(outpost, closed)).nothing();
    assert_eq!(answered(&answers), None);
    assert_eq!(
        rig.decided(),
        ["ended 50 8", "exited 8 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["50 Deliberate(PipeClosed)"]);
}

/// A waiter's due answers it not idle, each field read from Core's
/// records: here an utterance Core records that has not ended, and a
/// request out.
#[test]
fn a_waiters_due_answers_not_idle_with_what_was_outstanding() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.step(Input::HarnessKey(HarnessNumber::new(1))).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let (input, answers) = await_idle(Some(2), Duration::from_millis(100));
    rig.step(input).nothing();
    assert_eq!(
        rig.pass(Duration::from_millis(100)),
        [
            "answer NotIdle(Outstanding { awaited_input: Some(HarnessNumber(2)), handled_input: Some(HarnessNumber(1)), unanswered: [], queue: 1, front: Some(\"probe\"), requests: 1, unsettled: 0, utterances: 0, dues: 0 })"
        ]
    );
    let Some(Answered::Given(Idleness::NotIdle(outstanding))) = answered(&answers) else {
        panic!("answered not idle");
    };
    assert_eq!(
        format!("{outstanding:?}"),
        "Outstanding { awaited_input: Some(HarnessNumber(2)), handled_input: Some(HarnessNumber(1)), unanswered: [], queue: 1, front: Some(\"probe\"), requests: 1, unsettled: 0, utterances: 0, dues: 0 }"
    );
}

/// A child starting keeps idle back.
#[test]
fn a_child_starting_keeps_idle_back() {
    let mut rig = Rig::new();
    // The listener was launched at the start and is not up.
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(answered(&answers), None);
    // The listener up, with its watch asked, the round starts at once.
    rig.listening_asking(["ask Listener Barrier"]);
    assert_eq!(
        rig.answer(Peer::Listener, Said::Idle),
        ["answer idle after speech"]
    );
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// A dropped reducer answers every waiter abandoned.
#[test]
fn a_dropped_reducer_answers_every_waiter_abandoned() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, answers) = await_idle(Some(9), LONG);
    rig.step(input).nothing();
    drop(rig);
    assert_eq!(answered(&answers), Some(Answered::Abandoned));
}

/// At a quit every child is closed, Core runs none again, and once the
/// last has exited it releases the keys held down and exits, once.
#[test]
fn a_quit_closes_every_child_and_exits_once_after_the_last() {
    let mut rig = Rig::listening_with(&[APP]);
    let listener = rig.generation(Peer::Listener);
    let outpost = rig.generation(APP);
    rig.lingering.insert(listener);
    rig.lingering.insert(outpost);
    let did = rig.step(Input::Control(ControlInput::Quit));
    assert_eq!(did, ["close gone", "close gone"]);
    rig.step(Input::Control(ControlInput::Quit)).nothing();
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(listener, closed)).nothing();
    assert_eq!(rig.step(Input::Exited(outpost, closed)), ["exit"]);
    // Nothing is run again, and the exit is said once.
    rig.pass(LONG).nothing();
    assert_eq!(
        rig.decided(),
        [
            "ended Listener 2",
            "ended 40 6",
            "exited 2 Deliberate(PipeClosed)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// With no focus committed, the report says so and lists the readers'
/// held ids; with one, its line.
#[test]
fn the_focus_report_reads_the_committed_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    let report = rig.reducer.focus_report();
    assert_eq!(report.focus(), &Committed::None);
    assert_eq!(report.pending(), []);
    assert_eq!(report.asked(), None);
    let commit = |core: &mut crate::Core| {
        core.commit_focus_fixture(None, verbatim_model::peer::fixtures::window(1));
    };
    rig.change(commit).nothing();
    let report = rig.reducer.focus_report();
    let Committed::Live(_, line) = report.focus() else {
        panic!("a live focus");
    };
    assert_eq!(
        line.focus().window(),
        &verbatim_model::peer::fixtures::window(1)
    );
    assert_eq!(line.ancestors(), []);
}
