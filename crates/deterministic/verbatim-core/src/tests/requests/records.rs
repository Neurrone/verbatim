//! A record's request, its watch and its ticket.

use std::time::Duration;

use verbatim_model::objects::FollowGroup;
use verbatim_model::{HANDLING_DEADLINE, SpeechMark};
use verbatim_protocol::peer::batch::Malformed;
use verbatim_protocol::peer::fixtures::{self, focus_subject};
use verbatim_protocol::peer::{EventKind, Outcome, Plan, RequestNumber, Unanswered, step};

use super::{act, call, found, node, unanswered};
use crate::machinery::reducer::CHECK;
use crate::probe::{self, Nothing, Woke};
use crate::tests::effects::at;
use crate::tests::inputs::{activated, ask, ids, mark_reached, utterance_ended};
use crate::tests::rig::Rig;
use crate::tests::{APP, OTHER};
use crate::{Cx, Decision, Input, Speech, WatchEnd};

#[test]
fn a_records_request_wakes_it_with_each_ending() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), [Woke::Answered]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    rig.answer(APP, Outcome::NotThere).nothing();
    assert_eq!(rig.woke(), [unanswered(Unanswered::NotThere)]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    assert_eq!(
        rig.pass(HANDLING_DEADLINE),
        ["cancel 40 Withdrawn", "launch Listener"]
    );
    assert_eq!(rig.woke(), [unanswered(Unanswered::NotResponding)]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    let outpost = rig.generation(APP);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let serves = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(Duration::ZERO), serves);
    assert_eq!(rig.woke(), [unanswered(Unanswered::ReaderEnded)]);
    assert_eq!(
        rig.decided(),
        [
            "ended Listener.1",
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A record's request waits for its reader to start as a job's does, and
/// ends unsent by its own endings alone.
#[test]
fn a_records_request_waiting_for_its_reader_is_sent_at_its_ready() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    call(&mut rig).nothing();
    rig.goes_to(&[2]);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), [Woke::Answered]);
}

#[test]
fn a_records_request_dropped_or_out_of_time_before_its_reader_starts_is_never_sent() {
    // What each pass logs, in order.
    let mut each_logged = [&[], &["ended Listener.1", "ended 40.1"] as &[&str]].into_iter();
    for dropped in [true, false] {
        let mut rig = Rig::new();
        assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
        call(&mut rig).nothing();
        if dropped {
            rig.change(|core| core.features.probe.keep_call(None))
                .nothing();
            assert_eq!(rig.woke(), []);
        } else {
            // The outpost, not launched by then, is given up and run again.
            let again = ["launch Listener", "open 40", "launch Outpost"];
            assert_eq!(rig.pass(HANDLING_DEADLINE), again);
            assert_eq!(rig.woke(), [unanswered(Unanswered::ReaderEnded)]);
        }
        assert_eq!(rig.ready(APP), ["assign 40"]);
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_records_request_on_a_hung_window_wakes_it() {
    let hung = [unanswered(Unanswered::NotResponding)];
    let mut rig = Rig::with(&[APP]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    let refused = rig.last(APP);
    rig.step(Input::RefusedHung(refused)).nothing();
    assert_eq!(rig.woke(), hung);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    rig.hung.push(fixtures::window(1).handle);
    assert_eq!(rig.pass(CHECK), ["cancel 40 Withdrawn"]);
    assert_eq!(rig.woke(), hung);
}

/// Has the probe's record watch a node of the application's, by this request.
pub(in crate::tests) fn watch_node(rig: &mut Rig) -> RequestNumber {
    rig.up(APP);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            cx.watch(&node, FollowGroup::Base, probe::watched)
                .keep(|core, watch| core.features.probe.keep_follow(Some(watch)));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow"]);
    rig.last(APP)
}

/// What it is told before then is no ending, and reaches its job.
#[test]
fn a_watchs_ending_alone_is_logged_as_one() {
    let mut rig = Rig::new();
    let watch = watch_node(&mut rig);
    let tell = crate::tests::inputs::follow_change(EventKind::NameChange, 7);
    rig.followed_pumped(APP, watch, tell).nothing();
    let told = format!("{:?}", rig.reducer.core().features.probe.told());
    assert_eq!(
        told,
        format!(
            "[Happened {{ kind: UiaPropertyChanged, to: Some(\"Id {{ keeper: Root, number: 7 }} of {:?}\") }}]",
            rig.generation(APP)
        )
    );
    assert_eq!(rig.decided(), [""; 0]);
    rig.answer(APP, Outcome::Ended).nothing();
    let ended = Decision::WatchEnded(watch, WatchEnd::Followed);
    assert_eq!(rig.decided(), rig.lines(&[ended]));
    assert_eq!(rig.woke(), []);
}

/// It ends once, and a second ending is late.
#[test]
fn a_watch_that_cannot_be_opened_ends_and_is_logged() {
    for (outcome, why) in [
        (
            Outcome::NotResponding,
            WatchEnd::Unanswered(Unanswered::NotResponding),
        ),
        (Outcome::Ended, WatchEnd::Followed),
        (
            Outcome::NotThere,
            WatchEnd::Unanswered(Unanswered::NotThere),
        ),
        (Outcome::Refused, WatchEnd::Refused),
        (activated(), WatchEnd::Unanswered(Unanswered::Malformed)),
    ] {
        let mut rig = Rig::new();
        let watch = watch_node(&mut rig);
        assert_eq!(rig.answer(APP, outcome), [""; 0], "it is not cancelled");
        let mut logged = vec![Decision::WatchEnded(watch, why)];
        if why == WatchEnd::Unanswered(Unanswered::Malformed) {
            let outpost = rig.generation(APP);
            logged.insert(0, Decision::Malformed(outpost, Some(Malformed::Kind)));
        }
        assert_eq!(rig.decided(), rig.lines(&logged));
        rig.late().answer(APP, Outcome::Ended).nothing();
        assert_eq!(rig.decided(), rig.lines(&[Decision::Late(watch)]));
        assert_eq!(rig.woke(), []);
    }
}

/// A record's request waits for its reader to start as a job's does, and
/// one that ended before then is never sent.
#[test]
fn a_call_waiting_for_its_reader_is_sent_at_its_ready_unless_it_ended() {
    #[derive(Debug)]
    enum Until {
        Ready,
        Dropped,
        OutOfTime,
        GivenUp,
    }
    for until in [
        Until::Ready,
        Until::Dropped,
        Until::OutOfTime,
        Until::GivenUp,
    ] {
        let mut rig = Rig::new();
        rig.knows(APP);
        let serves = ["open 40", "launch Outpost"];
        if matches!(until, Until::GivenUp) {
            // The outpost's own time to start then ends first.
            assert_eq!(rig.serve(APP), serves);
            call(&mut rig).nothing();
        } else {
            assert_eq!(call(&mut rig), serves, "{until:?}");
        }
        assert_eq!(rig.woke(), []);
        match until {
            Until::Ready => {
                assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
                rig.answer(APP, activated()).nothing();
                assert_eq!(rig.woke(), [Woke::Answered]);
            }
            Until::Dropped => {
                rig.change(|core| core.features.probe.keep_call(None))
                    .nothing();
                assert_eq!(rig.ready(APP), ["assign 40"]);
                assert_eq!(rig.woke(), []);
            }
            Until::OutOfTime | Until::GivenUp => {
                // The outpost, not launched by then, is given up and run
                // again.
                let again = ["launch Listener", "open 40", "launch Outpost"];
                assert_eq!(rig.pass(HANDLING_DEADLINE), again);
                let why = if matches!(until, Until::GivenUp) {
                    Unanswered::ReaderEnded
                } else {
                    Unanswered::NotResponding
                };
                assert_eq!(rig.woke(), [unanswered(why)]);
                assert_eq!(rig.ready(APP), ["assign 40"]);
                assert_eq!(rig.decided(), ["ended Listener.1", "ended 40.1"]);
            }
        }
    }
}

/// An utterance whose marks' ticket is dropped leaves Core's records at
/// once, so a mark reached later queues nothing and no `Ended` is awaited.
#[test]
fn a_dropped_marks_ticket_removes_its_record() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.does(|cx| drop(cx.say_marked(Speech::at_mark(probe::spoken(5)).then("text")))),
        ["say text"]
    );
    assert_eq!(rig.reducer.dump().utterances(), 0);
    rig.step(mark_reached(1, SpeechMark::FIRST, rig.now))
        .nothing();
    rig.step(utterance_ended(1)).nothing();
    assert_eq!(rig.woke(), []);
    assert_eq!(rig.reducer.dump().utterances(), 0);
}

/// The node a record's read finds is kept while the job that brings the
/// answer waits behind another, and let go of as that job ends.
#[test]
fn a_records_answer_brings_its_ids() {
    let mut rig = Rig::with(&[APP, OTHER]);
    assert_eq!(
        rig.does(|cx| {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>())
                    .with_node();
            cx.call(&at(APP, 1), read, probe::found)
                .keep(|core, read| core.features.probe.keep_read(read));
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.keeps(APP), ids(&[]));
    assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
    rig.answer(APP, found(1)).nothing();
    assert_eq!(rig.kept(APP), ids(&[1]));
    assert_eq!(rig.answer(OTHER, activated()), ["say Ok(None)"]);
    assert_eq!(rig.woke(), [Woke::Answered]);
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// A request out keeps what it names, though its record names it no more.
#[test]
fn a_records_request_keeps_the_ids_it_names() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let (mut plan, acts) = (Plan::new(), act(&node(&mut cx).await));
            plan.add(acts);
            cx.call(&at(APP, 1), plan, probe::answered)
                .keep(|core, call| core.features.probe.keep_call(Some(call)));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.kept(APP), ids(&[1]));
    assert_eq!(
        rig.change(|core| core.features.probe.keep_call(None)),
        ["cancel 40 Withdrawn"]
    );
    assert_eq!(rig.kept(APP), ids(&[]));
}
