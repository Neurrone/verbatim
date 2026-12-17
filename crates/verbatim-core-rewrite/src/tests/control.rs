//! What the control plane asks of the reducer: whether Core is idle, its
//! quit, its focus report and its tree dump
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The
//! harness").

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{HANDLING_DEADLINE, Role, UtteranceId, WindowHandle};
use verbatim_protocol::peer::batch::{Done, Missing, Results, StepOutcome, StepRefusal};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::walk_answers::{
    PauseWhy, PausedUiaTree, ReaderNodeAnswer, ReaderTreeEnd, ReaderUiaTreeAnswer, StopWhy,
    SubtreeAnswer, TreeNode,
};
use verbatim_protocol::peer::{
    NodeWindow, Outcome, PropertyReads, RequestNumber, ServedBy, fixtures,
};

use super::effects::Reply as Said;
use super::inputs::{answers, ask, has, identified, says};
use super::rig::Rig;
use super::{APP, CHILD, OTHER};
use crate::features::ControlRead;
use crate::machinery::dump::DumpRead;
use crate::machinery::reducer::SILENT_FOR;
use crate::probe;
use crate::{
    Answered, Committed, ControlInput, Cx, DumpAnswer, HarnessNumber, Idleness, Input, Leaving,
    Peer, PointerMove, PointerMoved, Reply, ScreenPoint, ScreenRect, Shell, Speech, SpeechProgress,
    WorkDone,
};

/// A wait for idleness, and where its answer arrives.
pub(super) fn await_idle(
    after: Option<u64>,
    within: Duration,
) -> (Input, Receiver<Answered<Idleness>>) {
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
pub(super) fn answered(answers: &Receiver<Answered<Idleness>>) -> Option<Answered<Idleness>> {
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

/// A barrier unanswered by its deadline fails the round's waiter, naming
/// its reader, and is withdrawn.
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

/// A reader that ends mid-round answers its barrier by its end, but its
/// child's ending is work: the waiter is not answered, and the reader's
/// end is decided and told once.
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
/// records: here the key it waits for and the last taken, the job in the
/// queue and its request out.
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

/// At a quit every child is closed, speech is cut, and Core exits with the
/// exit sound, the last effect, in the same step, as NVDA cancels speech and
/// then plays `exit.wav` (`core.py` 1138 to 1145), without waiting for its
/// children's exits, which its guardian waits out; and a second quit, which
/// no shell steps after the exit, says nothing again.
#[test]
fn a_quit_cuts_speech_then_exits_with_the_exit_sound() {
    let mut rig = Rig::listening_with(&[APP]);
    let listener = rig.generation(Peer::Listener);
    let outpost = rig.generation(APP);
    rig.lingering.insert(listener);
    rig.lingering.insert(outpost);
    let did = rig.step(Input::Quit(Leaving::Quit));
    assert_eq!(
        did,
        [
            "close gone",
            "close gone",
            "stop all speech",
            "exit with the exit sound"
        ]
    );
    rig.step(Input::Quit(Leaving::Quit)).nothing();
    rig.step(Input::Quit(Leaving::Replaced)).nothing();
    assert_eq!(rig.decided(), ["ended Listener 2", "ended 40 6"]);
}

/// A replaced Core cuts nothing and exits silently: the new Verbatim's
/// start sound is the next heard (`docs/parity/system.md` 12).
#[test]
fn a_replacement_exits_with_no_sound() {
    let mut rig = Rig::listening_with(&[APP]);
    let listener = rig.generation(Peer::Listener);
    let outpost = rig.generation(APP);
    rig.lingering.insert(listener);
    rig.lingering.insert(outpost);
    let did = rig.step(Input::Quit(Leaving::Replaced));
    assert_eq!(did, ["close gone", "close gone", "exit silently"]);
    rig.step(Input::Quit(Leaving::Quit)).nothing();
    assert_eq!(rig.decided(), ["ended Listener 2", "ended 40 6"]);
}

/// With no focus committed, the report has none, nothing pending and
/// nothing asked; with one, its ancestry.
#[test]
fn the_focus_report_reads_the_committed_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    let report = rig.reducer.focus_report();
    assert!(matches!(report.focus(), Committed::None));
    assert_eq!(report.pending(), []);
    assert_eq!(report.asked(), None);
    let commit = |core: &mut crate::Core| {
        core.commit_focus_fixture(None, verbatim_protocol::peer::fixtures::window(1));
    };
    rig.change(commit).nothing();
    let report = rig.reducer.focus_report();
    // The first commit is numbered 1, as the control protocol counts.
    let Committed::Live(1, ancestry) = report.focus() else {
        panic!("a live focus, the first commit: {:?}", report.focus());
    };
    assert_eq!(
        format!("{:?}", ancestry.focus().entry().window()),
        format!("{:?}", verbatim_protocol::peer::fixtures::window(1))
    );
    assert!(ancestry.ancestors().is_empty());
}

/// The report gives the focus's value beside what it gives of each
/// ancestor, which has none.
#[test]
fn the_focus_report_gives_the_focuss_value() {
    let name = |number: u64| has(PropertyId::Name, PropertyValue::Text(format!("c{number}")));
    let value = has(PropertyId::Value, PropertyValue::Text("on".to_owned()));
    let focus = identified(1, 1, answers::<ControlRead>([name(1), value]));
    let ancestor = identified(2, 1, answers::<ControlRead>([name(2)]));
    let (rig, _) = super::behaviours::commits_ancestry(focus, vec![ancestor], "c1 on");
    let report = rig.reducer.focus_report();
    let Committed::Live(_, ancestry) = report.focus() else {
        panic!("a live focus: {:?}", report.focus());
    };
    assert_eq!(ancestry.focus().value(), &Ok(Some("on".to_owned())));
    let named = |entry: &crate::ReportedEntry| entry.name().clone();
    assert_eq!(named(ancestry.focus().entry()), Ok(Some("c1".to_owned())));
    let ancestors: Vec<_> = ancestry.ancestors().iter().map(named).collect();
    assert_eq!(ancestors, [Ok(Some("c2".to_owned()))]);
}

/// While a job waits on an outpost's answer, the report names that
/// request, the program it is about and when Core stops waiting for it,
/// and the job pending at the front; once answered, nothing is asked.
#[test]
fn the_focus_report_names_the_request_the_front_awaits() {
    let mut rig = Rig::with(&[APP]);
    let asked_at = rig.now;
    assert_eq!(rig.probe(|cx| ask(cx, APP, 2)), ["ask 40 Activate"]);
    let report = rig.reducer.focus_report();
    let asked = report.asked().expect("the front awaits its ask");
    assert_eq!(
        (asked.number(), asked.program(), asked.due()),
        (
            rig.last(APP),
            Some(fixtures::RUN.pid),
            Some(crate::machinery::tickets::after(
                asked_at,
                HANDLING_DEADLINE
            ))
        )
    );
    assert_eq!(
        report
            .pending()
            .iter()
            .map(|(job, _)| *job)
            .collect::<Vec<_>>(),
        ["probe"]
    );
    assert_eq!(
        rig.answer(APP, super::inputs::activated()),
        ["say Ok(None)"]
    );
    assert_eq!(rig.reducer.focus_report().asked(), None);
}

/// At a quit, the unsent keys are released before the exit, in
/// the same step: here a key held behind a job that waits on the shell's
/// work.
#[test]
fn a_quit_releases_the_keys_held_before_it_exits() {
    let (mut rig, _work) = working();
    let listener = rig.generation(Peer::Listener);
    let outpost = rig.generation(APP);
    rig.lingering.insert(listener);
    rig.lingering.insert(outpost);
    super::keys::press(&mut rig, 1, says("key")).nothing();
    rig.step(super::keys::deferred(1, false)).nothing();
    let did = rig.step(Input::Quit(Leaving::Quit));
    assert_eq!(
        did,
        [
            "close gone",
            "close gone",
            "keys up 1",
            "stop all speech",
            "exit with the exit sound"
        ]
    );
    assert_eq!(rig.decided(), ["ended Listener 2", "ended 40 6"]);
}

/// A child whose launch is still asked at the quit does not hold Core's
/// exit: its pipe to Core closes with Core's process.
#[test]
fn a_child_launching_at_the_quit_does_not_hold_the_exit() {
    // The listener's launch is asked, and the shell has not said it runs.
    let mut rig = Rig::new();
    let listener = rig.generation(Peer::Listener);
    rig.lingering.insert(listener);
    assert_eq!(
        rig.step(Input::Quit(Leaving::Quit)),
        ["stop all speech", "exit with the exit sound"]
    );
}

/// An outpost brought up during a round mints its numbers since the round
/// asked, so the round's answers are no evidence: a new round asks every
/// reader up, the new outpost among them.
#[test]
fn an_outpost_up_mid_round_makes_a_later_round_answer() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
    rig.up(OTHER);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(
        rig.answer(APP, Said::Idle),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    assert_eq!(answered(&answers), None);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    assert_eq!(rig.answer(OTHER, Said::Idle), ["answer idle after speech"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// An utterance Core records that has not ended keeps idle back: no round
/// starts until its end.
#[test]
fn an_utterance_not_ended_keeps_idle_back() {
    let mut rig = Rig::listening_with(&[APP]);
    let said = rig.does(|cx| {
        cx.say_marked(Speech::at_mark(probe::spoken(5)).then("text"))
            .keep(|core, speech| core.features.probe.keep_speech(5, speech));
    });
    assert_eq!(said, ["say text"]);
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    let ended = SpeechProgress::Ended {
        utterance: UtteranceId(1),
    };
    assert_eq!(
        rig.step(Input::SpeechProgress(ended)),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(answered(&answers), None);
}

/// A feature's due keeps idle back: no round starts until it has fired
/// and its job has run.
#[test]
fn a_features_due_keeps_idle_back() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.does(|cx| {
        cx.queue_after(Duration::from_millis(10), probe::fired)
            .keep(|core, due| core.features.probe.keep_due(Some(due)));
    })
    .nothing();
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.pass(Duration::from_millis(20)),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(rig.woke(), [probe::Woke::Fired]);
    assert_eq!(answered(&answers), None);
}

/// A rig whose front job waits on the shell's work, with no request out.
fn working() -> (Rig, RequestNumber) {
    let mut rig = Rig::listening_with(&[APP]);
    let work = PointerMove::new(ScreenPoint::new(1, 2), ScreenRect::new(0, 0, 10, 10));
    assert_eq!(
        rig.probe(move |mut cx: Cx| async move {
            let _ = cx.blocking(Shell::move_pointer(work)).await;
            Ok(())
        }),
        [format!("work MovePointer({work:?})")]
    );
    let number = rig.work.expect("work began");
    (rig, number)
}

/// A job in the queue, here one waiting on the shell's work with no
/// request out and no due, keeps idle back; the round starts once it has
/// ended.
#[test]
fn a_job_in_the_queue_keeps_idle_back() {
    let (mut rig, number) = working();
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    let moved = Some(WorkDone::Pointer(PointerMoved::Moved));
    assert_eq!(
        rig.step(Input::worked(number, moved)),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(answered(&answers), None);
}

/// A key held behind a job keeps idle back by its due and by its job in
/// the queue; the round starts once the key's job has run and the key has
/// gone.
#[test]
fn a_held_key_keeps_idle_back() {
    let (mut rig, number) = working();
    super::keys::press(&mut rig, 1, says("key")).nothing();
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    let moved = Some(WorkDone::Pointer(PointerMoved::Moved));
    assert_eq!(
        rig.step(Input::worked(number, moved)),
        [
            "say key",
            "keys held 1",
            "ask Listener Barrier",
            "ask 40 Barrier"
        ]
    );
    assert_eq!(answered(&answers), None);
}

/// A watch out, here the focus's, and a ping out are not work: the round
/// starts at once.
#[test]
fn a_watch_or_a_ping_out_does_not_keep_idle_back() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.focus_app();
    let (input, _answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
    let mut rig = Rig::listening_with(&[APP]);
    let app = rig.generation(APP);
    rig.silent.insert(app);
    assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
    let (input, _answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
}

/// A tree dump, and where its answer arrives.
fn dump_tree(locations: bool) -> (Input, Receiver<Answered<DumpAnswer>>) {
    let (answers, answered) = channel();
    let reply = Reply::new(move |answer| {
        let _ = answers.send(answer);
    });
    let input = Input::Control(ControlInput::DumpTree { locations, reply });
    (input, answered)
}

/// Commits a focus in the application's window 1, with no node held.
fn focus_in(rig: &mut Rig, window: NodeWindow) {
    let commit = move |core: &mut crate::Core| core.commit_focus_fixture(None, window);
    rig.change(commit).nothing();
}

/// The application's dump node `number`, named after it, a button.
fn dumped(number: u64) -> PropertyReads {
    answers::<DumpRead>([
        has(PropertyId::Name, PropertyValue::Text(format!("n{number}"))),
        has(PropertyId::Role, PropertyValue::Role(Role::Button)),
    ])
}

/// A dump's answer: the window's element, read as `root`, and the walk of
/// `nodes`, each read so under the node at its parent's place, which ended
/// at `end`.
fn descended(
    root: PropertyReads,
    nodes: Vec<(PropertyReads, Option<u32>)>,
    end: ReaderTreeEnd<PausedUiaTree>,
) -> Outcome<Results> {
    let nodes = (2..).zip(nodes).map(|(number, (values, parent))| TreeNode {
        node: ReaderNodeAnswer {
            node: fixtures::sent(number, 1),
            values: identified(number, 1, values).values,
        },
        parent,
    });
    let nodes = nodes.collect();
    super::inputs::answered([
        StepOutcome::Done(Done::Read(identified(1, 1, root))),
        StepOutcome::Done(Done::Subtree(SubtreeAnswer::Uia(ReaderUiaTreeAnswer {
            nodes,
            end,
        }))),
    ])
}

/// The one answer given so far to a dump, as the rig shows it.
fn dump_answered(answers: &Receiver<Answered<DumpAnswer>>) -> String {
    let first = answers.try_recv().expect("answered");
    assert!(answers.try_recv().is_err(), "answered once");
    format!("{first:?}")
}

/// A tree dump asks the outpost of the focus's program for the focus's
/// top-level window and one part of a walk down from it, by the raw walker,
/// to the dump's depth; its tree is answered at once, children under their
/// parents, and its ids are in no later held view.
#[test]
fn a_tree_dump_walks_the_focus_top_level_window_through_its_programs_outpost() {
    let mut rig = Rig::listening_with(&[APP]);
    let mut window = fixtures::window(3);
    window.top_level = WindowHandle::of::<2>();
    focus_in(&mut rig, window);
    let (input, answers) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    assert_eq!(
        rig.descended.as_deref(),
        Some(
            "Uia { start: UiaWindow(WindowHandle(2)), walker: Raw, enter: None, levels: DepthAndPause { depth: Some(Depth(64)), pause: None }, order: Depth, reads: NodeReads { always: ReadSet { common: [Name, Role, Value, States, Description, KeyboardShortcut, PositionInSet, SetSize, Level, ClassName], uia: [Cell, TableCounts, RuntimeId], msaa: [], ia2: [] }, when: [] }, budget: Budget(4096) }"
        )
    );
    let tree = descended(
        dumped(1),
        vec![
            (dumped(2), None),
            (dumped(3), Some(0)),
            (dumped(4), Some(0)),
            (dumped(5), None),
        ],
        ReaderTreeEnd::Done,
    );
    let node = |number: u64, children: &str| {
        format!(
            "DumpedNode {{ role: Ok(Some(Button)), name: Ok(Some(\"n{number}\")), value: Ok(None), states: Ok(None), details: NodeDetails {{ description: None, keyboard_shortcut: None, position_in_set: None, set_size: None, level: None, rect: None, top_level_client: false, class_name: None, cell: None, table_counts: None, parent_automation_id: None, window: None, above_boundary: false, desktop_window: false, uia_layout: false, described: false }}, children: [{children}] }}"
        )
    };
    let dumped = format!(
        "Dumped {{ root: {}, truncated: false, locations: false }}",
        node(
            1,
            &format!(
                "{}, {}",
                node(2, &format!("{}, {}", node(3, ""), node(4, ""))),
                node(5, "")
            )
        )
    );
    assert_eq!(rig.answer(APP, tree), [format!("answer Ok({dumped})")]);
    assert_eq!(dump_answered(&answers), format!("Given(Ok({dumped}))"));
    assert_eq!(rig.kept(APP), []);
}

/// A dump with locations reads each node's location with its other
/// values, and the tree says so: here a root with one child, the walk
/// stopped before it visited every node.
#[test]
fn a_tree_dump_with_locations_gives_each_nodes_location() {
    use crate::machinery::dump::DumpReadAt;
    use verbatim_model::Rect;
    let mut rig = Rig::listening_with(&[APP]);
    let mut window = fixtures::window(3);
    window.top_level = WindowHandle::of::<2>();
    focus_in(&mut rig, window);
    let (input, answers) = dump_tree(true);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let rect = |left| Rect {
        left,
        top: 20,
        width: 30,
        height: 40,
    };
    let node = |number: u64, left| {
        super::inputs::answers::<DumpReadAt>([
            has(PropertyId::Name, PropertyValue::Text(format!("n{number}"))),
            has(PropertyId::Rect, PropertyValue::Rect(rect(left))),
        ])
    };
    let cut = ReaderTreeEnd::Paused {
        why: PauseWhy::Budget,
        walk: fixtures::sent(900, 1),
    };
    let tree = descended(node(1, 10), vec![(node(2, 11), None)], cut);
    let did = rig.answer(APP, tree);
    let Some(Answered::Given(Ok(dumped))) = answers.try_recv().ok() else {
        panic!("a tree is answered");
    };
    assert_eq!(did, [format!("answer Ok({dumped:?})")]);
    assert_eq!((dumped.truncated(), dumped.locations()), (true, true));
    let root = dumped.root();
    let [child] = root.children() else {
        panic!("one child: {root:?}");
    };
    assert_eq!(
        [root, child].map(|node| (node.name().clone(), node.details().rect, *node.role())),
        [
            (Ok(Some("n1".to_owned())), Some(rect(10)), Ok(None)),
            (Ok(Some("n2".to_owned())), Some(rect(11)), Ok(None)),
        ]
    );
    assert_eq!(
        (child.value(), child.states(), child.children().len()),
        (&Ok(None), &Ok(None), 0)
    );
}

/// A dumped node keeps a failed read apart from an empty one: its name's
/// read timed out, its value has none, where speech would empty both
///.
#[test]
fn a_dumped_node_keeps_a_failed_read_apart_from_an_empty_one() {
    use verbatim_protocol::peer::{AppFailure, PropertyRead};
    let mut rig = Rig::listening_with(&[APP]);
    let mut window = fixtures::window(3);
    window.top_level = WindowHandle::of::<2>();
    focus_in(&mut rig, window);
    let (input, replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let values = answers::<DumpRead>([
        PropertyRead {
            id: PropertyId::Name,
            value: Err(AppFailure::TimedOut),
        },
        has(PropertyId::Role, PropertyValue::Role(Role::Button)),
    ]);
    let dumped = "Dumped { root: DumpedNode { role: Ok(Some(Button)), name: Err(TimedOut), value: Ok(None), states: Ok(None), details: NodeDetails { description: None, keyboard_shortcut: None, position_in_set: None, set_size: None, level: None, rect: None, top_level_client: false, class_name: None, cell: None, table_counts: None, parent_automation_id: None, window: None, above_boundary: false, desktop_window: false, uia_layout: false, described: false }, children: [] }, truncated: false, locations: false }";
    assert_eq!(
        rig.answer(APP, descended(values, Vec::new(), ReaderTreeEnd::Done)),
        [format!("answer Ok({dumped})")]
    );
    assert_eq!(dump_answered(&replies), format!("Given(Ok({dumped}))"));
}

/// Each ending of a tree dump gives its exact answer: no focus; a focus
/// whose program Core could not read; a step refused; the whole request
/// refused, a broken protocol; gone; not responding; a tree whose parent
/// is not in it; a walk cut short; no answer by its due; and its
/// outpost's end.
#[test]
fn each_ending_of_a_tree_dump_gives_its_answer() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, answers) = dump_tree(false);
    assert_eq!(rig.step(input), ["answer Err(NoFocus)"]);
    assert_eq!(dump_answered(&answers), "Given(Err(NoFocus))");
    let mut unread = fixtures::window(1);
    unread.process = ServedBy::Unreadable;
    focus_in(&mut rig, unread);
    let (input, answers) = dump_tree(false);
    assert_eq!(rig.step(input), ["answer Err(NoProgram)"]);
    assert_eq!(dump_answered(&answers), "Given(Err(NoProgram))");
    // A plain focus, the desktop's or a ghost's, has no program to ask
    // (`docs/design/live-focus.md`, section 8.5).
    let mut plain = fixtures::window(1);
    plain.process = ServedBy::Plain;
    focus_in(&mut rig, plain);
    let (input, answers) = dump_tree(false);
    assert_eq!(rig.step(input), ["answer Err(NoProgram)"]);
    assert_eq!(dump_answered(&answers), "Given(Err(NoProgram))");
    focus_in(&mut rig, fixtures::window(1));
    let refused = StepOutcome::Refused(StepRefusal::Unsupported);
    let endings = [
        (
            super::inputs::answered([refused, StepOutcome::NotThere(Missing::Object)]),
            "Err(NotRead(Step(Refused(Unsupported))))",
        ),
        // A whole request refused broke the protocol, a defect.
        (Outcome::Refused, "Err(NotRead(Unanswered(Malformed)))"),
        (Outcome::NotThere, "Err(NotRead(Unanswered(NotThere)))"),
        (
            Outcome::NotResponding,
            "Err(NotRead(Unanswered(NotResponding)))",
        ),
        (
            descended(dumped(1), vec![(dumped(2), Some(5))], ReaderTreeEnd::Done),
            "Err(NotRead(Unanswered(Malformed)))",
        ),
        (
            super::inputs::answered([
                StepOutcome::Done(Done::Read(identified(1, 1, dumped(1)))),
                StepOutcome::NotThere(Missing::Object),
            ]),
            "Err(NotRead(Step(NotThere)))",
        ),
        (
            descended(
                dumped(1),
                Vec::new(),
                ReaderTreeEnd::Stopped(StopWhy::Repeated),
            ),
            "Ok(Dumped { root: DumpedNode { role: Ok(Some(Button)), name: Ok(Some(\"n1\")), value: Ok(None), states: Ok(None), details: NodeDetails { description: None, keyboard_shortcut: None, position_in_set: None, set_size: None, level: None, rect: None, top_level_client: false, class_name: None, cell: None, table_counts: None, parent_automation_id: None, window: None, above_boundary: false, desktop_window: false, uia_layout: false, described: false }, children: [] }, truncated: true, locations: false })",
        ),
    ];
    for (outcome, answer) in endings {
        let (input, answers) = dump_tree(false);
        assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
        assert_eq!(rig.answer(APP, outcome), [format!("answer {answer}")]);
        assert_eq!(dump_answered(&answers), format!("Given({answer})"));
    }
    // Unanswered by its due, it is withdrawn.
    let (input, answers) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    assert_eq!(
        rig.pass(HANDLING_DEADLINE),
        [
            "answer Err(NotRead(Unanswered(NotResponding)))",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(
        dump_answered(&answers),
        "Given(Err(NotRead(Unanswered(NotResponding))))"
    );
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    let (input, answers) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["close gone", "answer Err(NotRead(Unanswered(ReaderEnded)))"]
    );
    assert_eq!(
        dump_answered(&answers),
        "Given(Err(NotRead(Unanswered(ReaderEnded))))"
    );
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    // The whole request refused and the tree with no parent broke the
    // protocol.
    assert_eq!(
        rig.decided(),
        [
            "malformed 6 Some(Kind)",
            "malformed 6 Some(Walk)",
            "ended 40 6",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
