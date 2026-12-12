//! What becomes of a wait as the user leaves its window, and of the calls in
//! the way of a newer one.

use crate::Drain;
use crate::commands::Pressed;
use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::objects::FollowGroup;
use verbatim_protocol::peer::PropertyReads;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::{ListenerTell, UiaEvent, UiaTell};
use verbatim_protocol::peer::{
    NotRead, Outcome, Plan, ProcessKey, RequestNumber, Told, Unanswered, fixtures, step,
};

use super::Did;
use super::{
    APP, OTHER, Rig, activated, ask, at, caret_key, caret_read, just_under, plan, says, watches,
};
use crate::machinery::reducer::CHECK;
use crate::probe::{self, Job, Nothing, Woke};
use crate::{AppOutpost, Clipboard, Cx, Decision, GaveUp, Input, Peer, WatchEnd, WorkDone};

/// How long the rules have to act after the user goes to another window.
const SWITCHED: Duration = Duration::from_millis(1_500);

/// Reads window `window`, and says nothing of it.
fn reads(window: u64) -> Job {
    Job::new("reads", move |mut cx: Cx| async move {
        let _ = cx.ask(&at(APP, window), plan().0).await;
        Ok(())
    })
}

/// Copies, and says how that went if it ended by itself.
pub(super) async fn copy(mut cx: Cx) -> Result<(), GaveUp> {
    let copying = Clipboard::write("text".to_owned());
    if let Ok(copied) = cx.blocking(copying).await {
        cx.say(format!("{copied:?}"));
    }
    Ok(())
}

/// Has Core commit a focus in window `window`, read by `app` and watched,
/// through the fixture writer; gives what was asked once it was read.
#[track_caller]
fn focus_of(rig: &mut Rig, app: AppOutpost, window: u64) -> Did {
    let run = app.run();
    let asked = rig.probe(move |mut cx: Cx| async move {
        let read = step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>())
            .with_node();
        let found = cx.ask(&at(app, window), read).await;
        let Found { node, window, .. } = found.expect("read");
        cx.watch(&node, FollowGroup::Base, probe::watched)
            .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
        Ok(())
    });
    assert_eq!(asked, [format!("ask {} Read", run.pid.0)]);
    let read = fixtures::node_read(1, window, PropertyReads::default());
    let done = verbatim_protocol::peer::batch::Done::Read(read);
    let step = verbatim_protocol::peer::batch::StepOutcome::Done(done);
    let steps = verbatim_protocol::peer::batch::Results { steps: vec![step] };
    rig.answer(app, Outcome::Result(steps))
}

/// The same, read by the application's outpost.
#[track_caller]
pub(super) fn focus(rig: &mut Rig, window: u64) -> Did {
    focus_of(rig, APP, window)
}

/// Has the probe's record ask about window `window`.
#[track_caller]
fn call(rig: &mut Rig, window: u64) -> Did {
    rig.does(move |cx| {
        cx.call(&at(APP, window), plan().0, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
    })
}

/// An application's outpost up, with the user in window `window`.
fn in_window(window: u64) -> Rig {
    let mut rig = Rig::with(&[APP, OTHER]);
    rig.goes_to(&[window]);
    rig
}

#[test]
fn a_stuck_read_ends_after_the_user_leaves() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(rig.step(Input::Probe(reads(1))), ["ask 40 Activate"]);
    rig.step(Input::Probe(says("next"))).nothing();
    rig.pass(SWITCHED).nothing();
    rig.goes_to(&[3]);
    assert_eq!(rig.pass(SWITCHED), ["say next", "cancel 40 Withdrawn"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(6))"]);
}

#[test]
fn a_stuck_caret_watch_ends_after_the_user_leaves() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!(caret_key(&mut rig, watches), ["ask 40 Caret"]);
    assert_eq!(
        rig.answer(APP, caret_read()),
        ["keys held 1", "ask 40 Caret"]
    );
    rig.pass(CHECK * 2).nothing();
    rig.goes_to(&[3]);
    assert_eq!(
        rig.pass(CHECK),
        ["say Unanswered(Left)", "cancel 40 Withdrawn"]
    );
    assert_eq!(rig.decided(), ["Left(RequestNumber(11))"]);
}

#[test]
fn a_request_waiting_for_its_peer_ends_unsent_when_its_window_leaves_the_front() {
    let mut rig = Rig::new();
    rig.goes_to(&[1]);
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    rig.step(Input::Probe(reads(1))).nothing();
    rig.step(Input::Probe(says("next"))).nothing();
    rig.goes_to(&[3]);
    assert_eq!(rig.pass(SWITCHED), ["say next"]);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(5))"]);
}

/// The user was in its window, and goes to another, whose read waits.
#[test]
fn a_withdrawn_call_in_the_way_is_stopped_once() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(rig.step(Input::Probe(reads(1))), ["ask 40 Activate"]);
    assert_eq!(
        rig.pass(HANDLING_DEADLINE),
        ["cancel 40 Withdrawn", "launch Listener"]
    );
    rig.goes_to(&[3]);
    assert_eq!(rig.step(Input::Probe(reads(3))), ["ask 40 Activate"]);
    assert_eq!(rig.pass(SWITCHED), ["cancel 40 ForegroundStop"]);
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.step(Input::Probe(reads(3))), ["ask 40 Activate"]);
    rig.pass(SWITCHED).nothing();
    assert_eq!(
        rig.decided(),
        ["Ended(Listener, PeerGeneration(RequestNumber(2)))"]
    );
}

#[test]
fn a_withdrawn_call_that_has_returned_is_not_stopped() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(rig.step(Input::Probe(reads(1))), ["ask 40 Activate"]);
    assert_eq!(
        rig.pass(HANDLING_DEADLINE),
        ["cancel 40 Withdrawn", "launch Listener"]
    );
    assert_eq!(rig.step(Input::Probe(reads(1))), ["ask 40 Activate"]);
    rig.answer(APP, activated()).nothing();
    rig.goes_to(&[3]);
    assert_eq!(rig.step(Input::Probe(reads(3))), ["ask 40 Activate"]);
    rig.pass(SWITCHED).nothing();
    assert_eq!(
        rig.decided(),
        ["Ended(Listener, PeerGeneration(RequestNumber(2)))"]
    );
}

#[test]
fn stuck_work_ends_after_the_user_leaves() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!(rig.probe(copy), ["work WriteClipboard(\"text\")"]);
    rig.step(Input::Probe(says("next"))).nothing();
    rig.goes_to(&[3]);
    assert_eq!(rig.pass(SWITCHED), ["abandon work", "say next"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(8))"]);
}

/// Work that failed is told from work given up, and that from work the user
/// left.
#[test]
fn each_way_blocking_work_fails_reaches_its_job() {
    type Ends = fn(&mut Rig, RequestNumber) -> Did;
    // What each pass logs, in order.
    let mut each_logged = [&[], &[], &["Left(RequestNumber(10))"] as &[&str]].into_iter();
    let began = r#"work WriteClipboard("text")"#;
    let endings: [(Ends, &[&str]); 3] = [
        (
            |rig, work| rig.step(Input::worked(work, Some(WorkDone::Failed))),
            &[began, "say Err(Failed)"],
        ),
        (
            |rig, work| rig.step(Input::worked(work, None)),
            &[began, "say Err(NotStarted)"],
        ),
        (
            |rig, _work| {
                rig.goes_to(&[3]);
                rig.pass(SWITCHED)
            },
            &[began, "abandon work", "say Err(Left)"],
        ),
    ];
    for (ends, said) in endings {
        let mut rig = in_window(1);
        assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
        assert_eq!(
            rig.probe(|mut cx: Cx| async move {
                let copied = cx.blocking(Clipboard::write("text".to_owned())).await;
                cx.say(format!("{copied:?}"));
                Ok(())
            }),
            [began]
        );
        let work = rig.work.expect("work began");
        assert_eq!(ends(&mut rig, work), &said[1..], "{said:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// Blocking work abandoned to a stuck clipboard answers no later work.
#[test]
fn late_blocking_work_is_not_the_next_works_answer() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!(rig.probe(copy), ["work WriteClipboard(\"text\")"]);
    let stuck = rig.work.expect("work began");
    rig.goes_to(&[3]);
    assert_eq!(rig.pass(SWITCHED), ["abandon work"]);
    assert_eq!(rig.probe(copy), ["work WriteClipboard(\"text\")"]);
    rig.step(Input::worked(stuck, Some(WorkDone::Failed)))
        .nothing();
    let work = rig.work.expect("work began");
    assert_eq!(
        rig.step(Input::worked(work, Some(WorkDone::Written(())))),
        ["say ()"]
    );
    assert_eq!(
        rig.decided(),
        ["Left(RequestNumber(8))", "Late(RequestNumber(8))"]
    );
}

#[test]
fn work_goes_on_while_the_user_stays() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!(rig.probe(copy), [r#"work WriteClipboard("text")"#]);
    rig.pass(HANDLING_DEADLINE * 2).nothing();
    let work = rig.work.expect("work began");
    assert_eq!(
        rig.step(Input::worked(work, Some(WorkDone::Written(())))),
        ["say ()"]
    );
    assert_eq!(
        rig.decided(),
        ["Ended(Listener, PeerGeneration(RequestNumber(2)))"]
    );
}

/// Running what is pending, or blocking work, starts a chain's time again.
#[test]
fn another_kind_of_wait_starts_the_time_again() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))"] as &[&str],
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))"] as &[&str],
    ]
    .into_iter();
    for pumps in [true, false] {
        let mut rig = Rig::with(&[APP]);
        rig.goes_to(&[1]);
        assert_eq!(
            rig.probe(move |mut cx: Cx| async move {
                let _ = cx.ask(&at(APP, 1), plan().0).await;
                if pumps {
                    cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
                } else {
                    let _ = cx.blocking(Clipboard::read()).await;
                }
                let _ = cx.ask(&at(APP, 1), plan().0).await;
                cx.say("over");
                Ok(())
            }),
            ["ask 40 Activate"]
        );
        rig.pass(just_under(HANDLING_DEADLINE)).nothing();
        // The second read is asked at once, or once the work is done.
        let next = if pumps {
            "ask 40 Activate"
        } else {
            "work ReadClipboard"
        };
        assert_eq!(rig.answer(APP, activated()), [next], "{pumps}");
        if !pumps {
            let work = rig.work.expect("work began");
            rig.pass(Duration::from_secs(2)).nothing();
            assert_eq!(
                rig.step(Input::worked(work, Some(WorkDone::Read(None)))),
                ["ask 40 Activate"]
            );
        }
        rig.pass(just_under(HANDLING_DEADLINE)).nothing();
        assert_eq!(
            rig.pass(Duration::from_micros(1)),
            ["say over", "cancel 40 Withdrawn", "launch Listener"]
        );
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// The pop-up has the keyboard focus, on a thread of its own.
#[test]
fn a_read_goes_on_under_a_pop_up_its_window_owns() {
    for window in [1, 2] {
        let mut rig = Rig::with(&[APP]);
        rig.goes_to(&[1]);
        assert_eq!(rig.step(Input::Probe(reads(window))), ["ask 40 Activate"]);
        rig.step(Input::Probe(says("next"))).nothing();
        rig.goes_to(&[2, 1]);
        rig.pass(SWITCHED).nothing();
    }
}

#[test]
fn a_switch_alone_stops_no_records_request() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(call(&mut rig, 1), ["ask 40 Activate"]);
    rig.goes_to(&[3]);
    rig.pass(SWITCHED).nothing();
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), [Woke::Answered]);
}

// Giving up.

#[test]
fn a_wait_is_given_up_once_neither_window_is_in_use() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["Left(RequestNumber(8))"] as &[&str],
        &["Left(RequestNumber(10))"] as &[&str],
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))"] as &[&str],
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))"] as &[&str],
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))"] as &[&str],
    ]
    .into_iter();
    let left = ["say Left", "cancel 40 Withdrawn"];
    for (read, focused, front, ends) in [
        (1, None, Some(3), true),
        (1, Some(1), Some(3), true),
        (1, None, Some(1), false),
        (1, Some(3), Some(3), false),
        (1, Some(1), None, false),
    ] {
        let mut rig = in_window(1);
        if let Some(window) = focused {
            assert_eq!(focus(&mut rig, window), ["ask 40 Follow"]);
        }
        assert_eq!(rig.probe(move |cx| ask(cx, APP, read)), ["ask 40 Activate"]);
        match front {
            Some(window) => rig.goes_to(&[window]),
            None => rig.front = None,
        }
        rig.pass(just_under(CHECK)).nothing();
        let ended: &[&str] = if ends { &left } else { &[] };
        let checked = rig.pass(Duration::from_micros(1));
        assert_eq!(checked, ended, "{read} {focused:?} {front:?}");
        if !ends {
            let late = [
                "say NotResponding",
                "cancel 40 Withdrawn",
                "launch Listener",
            ];
            assert_eq!(
                rig.pass(HANDLING_DEADLINE),
                late,
                "{read} {focused:?} {front:?}"
            );
        }
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// The focus's window keeps a wait going whether its node was found or its
/// reader has ended: the check judges the committed focus's window, kept in
/// its line in every state. Here the focus is in window 3, the read in 1.
#[test]
fn a_wait_is_kept_by_the_window_of_a_focus_unfound_or_detached() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[],
        &["Left(RequestNumber(8))"] as &[&str],
        &[
            "Ended(Outpost(ProcessRun { pid: Pid(50), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(9), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))",
        ] as &[&str],
        &[
            "Ended(Outpost(ProcessRun { pid: Pid(50), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(9), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))",
            "Left(RequestNumber(11))",
        ] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [
        &[],
        &[],
        &["50 Deliberate(PipeClosed)"] as &[&str],
        &["50 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let left = ["say Left", "cancel 40 Withdrawn"];
    let unfound: fn(&mut Rig) = |rig| {
        rig.change(|core| core.commit_focus_fixture(None, fixtures::window(3)))
            .nothing();
    };
    let detached: fn(&mut Rig) = |rig| {
        assert_eq!(focus_of(rig, OTHER, 3), ["ask 50 Follow"]);
        assert_eq!(
            rig.step(Input::PipeEnded(rig.generation(OTHER))),
            ["close gone"]
        );
        let serves = ["open 50", "launch Outpost"];
        assert_eq!(rig.pass(Duration::ZERO), serves);
        assert!(rig.read(|core| core.focus().detached()));
    };
    for (commits, state) in [(unfound, "unfound"), (detached, "detached")] {
        for (front, ends) in [(3, false), (4, true)] {
            let mut rig = in_window(1);
            commits(&mut rig);
            let window = match rig.reducer.focus_report().focus() {
                crate::Committed::Live(_, line) | crate::Committed::Detached(_, line) => {
                    Some(line.focus().window().handle.0)
                }
                crate::Committed::None => None,
            };
            assert_eq!(window, Some(3), "{state}");
            assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
            rig.goes_to(&[front]);
            assert_eq!(rig.pass(just_under(CHECK)), [""; 0], "{state} {front}");
            let ended: &[&str] = if ends { &left } else { &[] };
            let checked = rig.pass(Duration::from_micros(1));
            assert_eq!(checked, ended, "{state} {front}");
            assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
            assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
        }
    }
}

/// As a toast does, which is spoken though the user has left.
#[test]
fn a_job_waiting_in_line_behind_a_slow_read_still_reads() {
    let mut rig = in_window(1);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.probe(|cx| ask(cx, OTHER, 5)).nothing();
    rig.goes_to(&[3]);
    assert_eq!(
        rig.pass(CHECK),
        ["say Left", "ask 50 Activate", "cancel 40 Withdrawn"]
    );
    assert_eq!(rig.answer(OTHER, activated()), ["say Ok(None)"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(8))"]);
}

/// As the shell list's walk does, which its record asks for.
#[test]
fn giving_up_ends_no_records_request() {
    let mut rig = in_window(1);
    assert_eq!(call(&mut rig, 1), ["ask 40 Activate"]);
    assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
    rig.goes_to(&[3]);
    assert_eq!(rig.pass(SWITCHED), ["say Left", "cancel 50 Withdrawn"]);
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), [Woke::Answered]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(9))"]);
}

/// The check is due already, for a record's request.
#[test]
fn a_wait_is_given_half_a_second_of_its_own() {
    let mut rig = in_window(3);
    assert_eq!(call(&mut rig, 3), ["ask 40 Activate"]);
    rig.pass(CHECK / 2).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
    rig.pass(CHECK / 2).nothing();
    let called = rig.last(APP);
    let asked = rig.last(OTHER);
    assert_eq!(rig.checked, [[called, asked]]);
    assert_eq!(rig.pass(CHECK), ["say Left", "cancel 50 Withdrawn"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(9))"]);
}

#[test]
fn only_a_request_with_a_window_or_blocking_work_is_checked() {
    let mut rig = in_window(3);
    rig.listening();
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
            let _ = cx.ask(crate::machinery::thing::Thing::plain(), read).await;
            Ok(())
        }),
        ["ask Listener Read"]
    );
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    assert_eq!(rig.checked, [[]; 0]);
    assert_eq!(rig.pass(CHECK), ["cancel Listener Withdrawn"]);
    assert_eq!(rig.probe(copy), ["work WriteClipboard(\"text\")"]);
    rig.pass(CHECK).nothing();
    assert_eq!(rig.checked, [[]]);
}

/// A slow read before it is no part of a copy's time.
#[test]
fn a_switch_ends_no_healthy_copy() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let _ = cx.ask(&at(APP, 1), plan().0).await;
            copy(cx).await
        }),
        ["ask 40 Activate"]
    );
    rig.pass(CHECK * 3 + CHECK / 2).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["work WriteClipboard(\"text\")"]
    );
    rig.goes_to(&[3]);
    rig.pass(just_under(CHECK)).nothing();
    let work = rig.work.expect("work began");
    assert_eq!(
        rig.step(Input::worked(work, Some(WorkDone::Written(())))),
        ["say ()"]
    );
}

/// Ending it by time needs no window in front, and a focus has no limit.
#[test]
fn work_with_no_focus_ends_at_the_deadline() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "Ended(Listener, PeerGeneration(RequestNumber(2)))",
            "Left(RequestNumber(8))",
        ] as &[&str],
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))"] as &[&str],
    ]
    .into_iter();
    for focused in [false, true] {
        let mut rig = in_window(1);
        if focused {
            assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
        }
        rig.front = None;
        assert_eq!(rig.probe(copy), [r#"work WriteClipboard("text")"#]);
        rig.pass(just_under(HANDLING_DEADLINE)).nothing();
        let ended: &[&str] = if focused {
            &[]
        } else {
            &["abandon work", "launch Listener"]
        };
        assert_eq!(rig.pass(Duration::from_micros(1)), ended, "{focused}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_check_waits_for_the_last_ones_answer() {
    let mut rig = in_window(1);
    rig.stalled = true;
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let number = rig.last(APP);
    rig.pass(CHECK * 5).nothing();
    assert_eq!(rig.checked, [[number]]);
    rig.answer_check();
    rig.pass(just_under(CHECK)).nothing();
    assert_eq!(rig.checked, [[number]]);
    rig.pass(Duration::from_micros(1)).nothing();
    assert_eq!(rig.checked, [[number]; 2]);
}

/// Hung requests end first, then the running job's wait, and only what is
/// still awaited then frees a reader.
#[test]
fn a_checks_answer_is_taken_in_order() {
    // What each pass logs, in order.
    let mut each_logged = [&["Left(RequestNumber(9))"] as &[&str], &[]].into_iter();
    for (hung, said) in [(false, "say Left"), (true, "say NotResponding")] {
        let mut rig = in_window(3);
        assert_eq!(call(&mut rig, 1), ["ask 40 Activate"]);
        assert_eq!(rig.probe(|cx| ask(cx, APP, 5)), ["ask 40 Activate"]);
        if hung {
            rig.hung.push(fixtures::window(5).handle);
        }
        assert_eq!(rig.pass(CHECK), [said, "cancel 40 Withdrawn"]);
        assert_eq!(rig.woke(), []);
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

// Freeing a reader.

/// The record's older request is about window `older`, and the running job's
/// about window `newer`.
#[test]
fn an_older_request_is_stopped_when_it_is_in_the_way() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["Left(RequestNumber(8))"] as &[&str],
        &["Left(RequestNumber(10))"] as &[&str],
        &[],
        &[],
        &[],
        &["Left(RequestNumber(10))"] as &[&str],
        &[],
    ]
    .into_iter();
    // The focus's reader and window, the window in front, and whether the
    // older request is stopped.
    for (older, newer, focused, front, stops) in [
        (1, 3, None, Some(3), true),
        // A focus elsewhere keeps the newer one awaited.
        (1, 5, Some((OTHER, 3)), Some(3), true),
        (1, 1, Some((OTHER, 3)), Some(3), false),
        (3, 5, Some((OTHER, 3)), Some(3), false),
        // The reader has the focus the user is in, or has left.
        (1, 3, Some((APP, 3)), Some(3), false),
        (1, 3, Some((APP, 1)), Some(3), true),
        (1, 3, None, None, false),
    ] {
        let mut rig = in_window(3);
        if let Some((app, window)) = focused {
            let run = app.run();
            let watched = [format!("ask {} Follow", run.pid.0)];
            assert_eq!(focus_of(&mut rig, app, window), watched);
        }
        if front.is_none() {
            rig.front = None;
        }
        let case = format!("{older} {newer} {focused:?} {front:?}");
        assert_eq!(call(&mut rig, older), ["ask 40 Activate"], "{case}");
        let read = rig.step(Input::Probe(reads(newer)));
        assert_eq!(read, ["ask 40 Activate"], "{case}");
        rig.pass(just_under(CHECK)).nothing();
        let stopped: &[&str] = if stops {
            &["cancel 40 ForegroundStop"]
        } else {
            &[]
        };
        assert_eq!(rig.pass(Duration::from_micros(1)), stopped, "{case}");
        assert_eq!(rig.pass(CHECK * 2), [""; 0], "{case}");
        rig.answer(APP, activated()).nothing();
        let woke: &[Woke] = if stops {
            &[Woke::Unanswered(NotRead::Unanswered(Unanswered::Left))]
        } else {
            &[]
        };
        assert_eq!(rig.woke(), woke, "{case}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// Its time counts from when its reader had started.
#[test]
fn a_request_frees_its_reader_half_a_second_after_it_was_sent() {
    let mut rig = Rig::new();
    rig.goes_to(&[3]);
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    call(&mut rig, 1).nothing();
    rig.step(Input::Probe(reads(3))).nothing();
    rig.pass(CHECK + CHECK / 2).nothing();
    assert_eq!(
        rig.ready(APP),
        ["assign 40", "ask 40 Activate", "ask 40 Activate"]
    );
    rig.pass(CHECK / 2).nothing();
    let (called, read) = (rig.asked[rig.asked.len() - 2].1, rig.last(APP));
    assert_eq!(rig.checked, [[called, read]; 2]);
    assert_eq!(rig.pass(CHECK), ["cancel 40 ForegroundStop"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(5))"]);
}

/// What withdraws a request about window 1.
type Withdraws = fn(&mut Rig);

#[test]
fn a_withdrawn_request_in_the_way_is_stopped_whatever_withdrew_it() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[],
        &["Left(RequestNumber(8))"] as &[&str],
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))"] as &[&str],
        &[],
    ]
    .into_iter();
    let withdrawals: [(&str, Withdraws); 4] = [
        ("its ticket dropped", |rig| {
            assert_eq!(call(rig, 1), ["ask 40 Activate"]);
            assert_eq!(
                rig.change(|core| core.features.probe.keep_call(None)),
                ["cancel 40 Withdrawn"]
            );
        }),
        ("given up", |rig| {
            assert_eq!(rig.step(Input::Probe(reads(1))), ["ask 40 Activate"]);
            assert_eq!(rig.pass(CHECK), ["cancel 40 Withdrawn"]);
        }),
        ("out of time", |rig| {
            assert_eq!(call(rig, 1), ["ask 40 Activate"]);
            assert_eq!(
                rig.pass(HANDLING_DEADLINE),
                ["cancel 40 Withdrawn", "launch Listener"]
            );
        }),
        ("its window hung", |rig| {
            assert_eq!(call(rig, 1), ["ask 40 Activate"]);
            rig.hung.push(fixtures::window(1).handle);
            assert_eq!(rig.pass(CHECK), ["cancel 40 Withdrawn"]);
        }),
    ];
    for (name, withdraws) in withdrawals {
        let mut rig = in_window(3);
        withdraws(&mut rig);
        let read = rig.step(Input::Probe(reads(3)));
        assert_eq!(read, ["ask 40 Activate"], "{name}");
        let stopped = rig.pass(SWITCHED);
        assert_eq!(stopped, ["cancel 40 ForegroundStop"], "{name}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// What may show that a withdrawn call has returned. The program's exit
/// ends its outpost, with every request withdrawn from it.
#[test]
fn a_withdrawn_request_is_forgotten_once_its_call_has_returned() {
    type Shows = fn(&mut Rig) -> Did;
    let shown: [(&str, Shows, bool); 2] = [
        (
            "a bare not there",
            |rig| rig.answer(APP, Outcome::NotThere),
            false,
        ),
        ("a result", |rig| rig.answer(APP, activated()), true),
    ];
    for (name, shows, forgotten) in shown {
        let mut rig = in_window(3);
        assert_eq!(call(&mut rig, 1), ["ask 40 Activate"]);
        assert_eq!(
            rig.change(|core| core.features.probe.keep_call(None)),
            ["cancel 40 Withdrawn"]
        );
        assert_eq!(rig.step(Input::Probe(reads(3))), ["ask 40 Activate"]);
        shows(&mut rig).nothing();
        assert_eq!(rig.step(Input::Probe(reads(3))), ["ask 40 Activate"]);
        let stopped: &[&str] = if forgotten {
            &[]
        } else {
            &["cancel 40 ForegroundStop"]
        };
        assert_eq!(rig.pass(SWITCHED), stopped, "{name}");
    }
}

/// The listener tells of an element of `program` in window `window`.
fn hears(rig: &mut Rig, program: u32, window: u64) {
    let tell = UiaTell {
        process: ProcessKey::Run(super::run(program)),
        element: Told::Element {
            token: fixtures::sent(window, window),
            runtime_id: fixtures::element_key(&[42]),
        },
        ..fixtures::uia(UiaEvent::ElementSelected, window)
    };
    let checked = fixtures::checked();
    rig.heard(ListenerTell::Uia { tell, checked }).nothing();
}

/// Asks the listener about the older or the newer of the last two elements.
fn asks_of(rig: &mut Rig, which: usize) {
    assert_eq!(
        rig.probe(move |mut cx: Cx| async move {
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let element = &elements[which].0;
            let subject = Subject::<verbatim_protocol::peer::UiaNodeRef>::token(
                element.clone(),
                verbatim_protocol::peer::SubjectSeal::fixture(),
            )
            .into();
            let _ = cx.ask(element, step::Activate { subject }).await;
            Ok(())
        }),
        ["ask Listener Activate"]
    );
}

/// Has the probe's record ask the listener about the older of them.
fn calls_of(rig: &mut Rig) {
    assert_eq!(
        rig.does(|cx| {
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let element = &elements[0].0;
            let subject = Subject::<verbatim_protocol::peer::UiaNodeRef>::token(
                element.clone(),
                verbatim_protocol::peer::SubjectSeal::fixture(),
            )
            .into();
            let mut plan = Plan::new();
            plan.add(step::Activate { subject });
            cx.call(element, plan, probe::answered)
                .keep(|core, call| core.features.probe.keep_call(Some(call)));
        }),
        ["ask Listener Activate"]
    );
}

#[test]
fn the_listener_is_freed_by_program_and_not_by_window() {
    // What each pass logs, in order.
    let mut each_logged = [&["Left(RequestNumber(10))"] as &[&str], &[]].into_iter();
    for (newer, stops) in [(60, true), (70, false)] {
        let mut rig = in_window(3);
        rig.listening();
        hears(&mut rig, 60, 1);
        hears(&mut rig, newer, 3);
        calls_of(&mut rig);
        asks_of(&mut rig, 1);
        let stopped: &[&str] = if stops {
            &["cancel Listener ForegroundStop"]
        } else {
            &[]
        };
        assert_eq!(rig.pass(CHECK), stopped, "{newer}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// Another program's reads are made by another worker.
#[test]
fn the_listener_forgets_a_withdrawn_request_by_program() {
    for exits in [false, true] {
        let mut rig = in_window(3);
        rig.listening();
        hears(&mut rig, 60, 1);
        hears(&mut rig, 60, 3);
        calls_of(&mut rig);
        assert_eq!(
            rig.change(|core| core.features.probe.keep_call(None)),
            ["cancel Listener Withdrawn"]
        );
        hears(&mut rig, 70, 5);
        asks_of(&mut rig, 1);
        rig.answer(Peer::Listener, activated()).nothing();
        if exits {
            let exited = rig.step(Input::ProgramExited(super::run(60)));
            assert_eq!(exited, ["exited Listener 60"]);
        }
        asks_of(&mut rig, 0);
        let stopped: &[&str] = if exits {
            &[]
        } else {
            &["cancel Listener ForegroundStop"]
        };
        assert_eq!(rig.pass(CHECK), stopped, "{exits}");
    }
}

/// A result shows nothing of a call begun after its own.
#[test]
fn an_older_result_forgets_no_newer_withdrawn_request() {
    let mut rig = in_window(3);
    assert_eq!(call(&mut rig, 1), ["ask 40 Activate"]);
    let older = rig.last(APP);
    assert_eq!(rig.step(Input::Probe(reads(1))), ["ask 40 Activate"]);
    assert_eq!(rig.pass(CHECK), ["cancel 40 Withdrawn"]);
    rig.answers(APP, older, activated()).nothing();
    assert_eq!(rig.step(Input::Probe(reads(3))), ["ask 40 Activate"]);
    assert_eq!(rig.pass(CHECK), ["cancel 40 ForegroundStop"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(9))"]);
}

#[test]
fn a_watch_is_never_checked() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    rig.pass(CHECK * 2).nothing();
    assert_eq!(rig.checked, [[]; 0]);
}

/// Its reader's worker absorbs the wait, so the shell sends it to a window
/// that is hung.
#[test]
fn a_watch_has_no_due_time_and_no_window_to_refuse_it_for() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!((rig.judged, rig.deadlines.last()), (None, Some(&None)));
}

#[test]
fn an_outpost_that_ends_a_watch_is_kept() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    rig.answer(APP, Outcome::Ended).nothing();
    let ended = Decision::WatchEnded(rig.last(APP), WatchEnd::Followed);
    assert_eq!(rig.decided(), super::lines(&[ended]));
    assert_eq!(rig.woke(), []);
}

#[test]
fn a_withdrawn_watch_in_the_way_is_stopped_once() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    // The user goes to window 3, where the focus is not found.
    assert_eq!(
        rig.change(|core| core.commit_focus_fixture(None, fixtures::window(3))),
        ["cancel 40 Withdrawn"]
    );
    rig.goes_to(&[3]);
    assert_eq!(rig.step(Input::Probe(reads(3))), ["ask 40 Activate"]);
    assert_eq!(rig.pass(SWITCHED), ["cancel 40 ForegroundStop"]);
}

// A slow program.

/// The user leaves a window whose program has frozen for another window of
/// it, whose read is spoken within a second: the frozen read is stopped
/// once.
#[test]
fn another_window_of_a_frozen_program_speaks_within_a_second() {
    let mut rig = in_window(1);
    assert_eq!(rig.step(Input::Probe(reads(1))), ["ask 40 Activate"]);
    rig.pass(Duration::from_millis(700)).nothing();
    rig.goes_to(&[3]);
    rig.probe(|cx| ask(cx, APP, 3)).nothing();
    assert_eq!(
        rig.pass(Duration::from_secs(1)),
        [
            "ask 40 Activate",
            "cancel 40 Withdrawn",
            "cancel 40 ForegroundStop"
        ]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.decided(), ["Left(RequestNumber(8))"]);
}

/// A record's call to a frozen window of the focus's program stops nothing
/// the user waits for in the focus's window, and the reader answers the
/// record's later call.
#[test]
fn a_slow_background_read_costs_the_focus_no_object() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!(call(&mut rig, 3), ["ask 40 Activate"]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.pass(Duration::from_secs(4)).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    // The record's next call replaces the frozen one.
    let next = call(&mut rig, 1);
    assert_eq!(next, ["ask 40 Activate", "cancel 40 Withdrawn"]);
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), [Woke::Answered]);
}

/// The listener reads one program's element slowly, and another program's
/// read is not stopped for it.
#[test]
fn a_slow_read_in_the_listener_stops_no_other_programs() {
    let mut rig = in_window(3);
    rig.listening();
    hears(&mut rig, 60, 1);
    hears(&mut rig, 70, 3);
    calls_of(&mut rig);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let element = &elements[1].0;
            let subject = Subject::<verbatim_protocol::peer::UiaNodeRef>::token(
                element.clone(),
                verbatim_protocol::peer::SubjectSeal::fixture(),
            )
            .into();
            let read = cx.ask(element, step::Activate { subject }).await;
            cx.say(format!("{}", read.is_ok()));
            Ok(())
        }),
        ["ask Listener Activate"]
    );
    rig.pass(Duration::from_secs(1)).nothing();
    assert_eq!(rig.answer(Peer::Listener, activated()), ["say true"]);
    rig.pass(Duration::from_secs(4)).nothing();
}
