//! What becomes of a wait as the user leaves its window, and of the calls in
//! the way of a newer one.

use crate::commands::Pressed;
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Sealed, Subject};
use verbatim_model::peer::step::Found;
use verbatim_model::peer::{
    Bound, EndReason, Item, NotRead, Outcome, Plan, RequestNumber, Tell, Told, Unanswered,
    fixtures, step,
};
use verbatim_model::property::{PropertyValues, RuntimeId};
use verbatim_model::request::FollowGroup;
use verbatim_model::{HANDLING_DEADLINE, Pid};

use super::{
    APP, OTHER, Rig, activated, ask, at, caret_key, caret_read, just_under, plan, says, watches,
};
use crate::machinery::driver::CHECK;
use crate::probe::{self, Job, Nothing, Woke};
use crate::{Clipboard, Cx, Decision, Desktop, GaveUp, Input, Peer, WatchEnd, WorkDone};

/// How long the rules have to act after the user goes to another window.
const SWITCHED: Duration = Duration::from_millis(1_500);

/// What was said, asked of the application, stopped and abandoned.
fn did(rig: &mut Rig) -> Vec<String> {
    let mut did = Vec::new();
    for line in rig.took() {
        let stops = line.matches("ForegroundStop").count();
        did.extend(std::iter::repeat_n("stop".to_owned(), stops));
        let seen = ["say", "ask 40", "abandon"];
        if seen.iter().any(|seen| line.starts_with(seen)) {
            did.push(line);
        }
    }
    did
}

/// Reads window `window`, and says nothing of it.
fn reads(window: u64) -> Job {
    Job::new("reads", move |mut cx: Cx| async move {
        let _ = cx.ask(&at(APP, window), plan().0).await;
        Ok(())
    })
}

/// Copies, and says how that went if it ended by itself.
async fn copy(mut cx: Cx) -> Result<(), GaveUp> {
    let copying = Clipboard::write("text".to_owned());
    if let Ok(copied) = cx.blocking(copying).await {
        cx.say(format!("{copied:?}"));
    }
    Ok(())
}

/// Has Core commit a focus in window `window`, read by `peer` and watched,
/// through the fixture writer; gives what was asked once it was read.
fn focus_of(rig: &mut Rig, peer: Peer, window: u64) -> Vec<String> {
    rig.probe(move |mut cx: Cx| async move {
        let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture())).with_node();
        let found = cx.ask(&at(peer, window), read).await;
        let Found { node, window, .. } = found.expect("read");
        cx.watch(&node, FollowGroup::Base, probe::watched)
            .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
        Ok(())
    });
    rig.took();
    let read = fixtures::node_read(1, window, PropertyValues::default());
    let done = verbatim_model::peer::batch::Done::Read(read);
    let number = rig.last(peer);
    let step = verbatim_model::peer::batch::StepOutcome::Done(done);
    rig.send(rig.generation(peer), fixtures::result(number, step));
    rig.took()
}

/// The same, read by the application's outpost.
pub(super) fn focus(rig: &mut Rig, window: u64) -> Vec<String> {
    focus_of(rig, APP, window)
}

/// Has the probe's record ask about window `window`.
fn call(rig: &mut Rig, window: u64) {
    rig.does(move |cx| {
        cx.call(&at(APP, window), plan().0, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
    });
}

/// An application's outpost up, with the user in window `window`.
fn in_window(window: u64) -> Rig {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    rig.goes_to(&[window]);
    rig
}

#[test]
fn a_stuck_read_ends_after_the_user_leaves() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.goes_to(&[1]);
    rig.step(Input::Probe(reads(1)));
    rig.step(Input::Probe(says("next")));
    rig.pass(SWITCHED);
    assert_eq!(did(&mut rig), ["ask 40 Activate"]);
    rig.goes_to(&[3]);
    rig.pass(SWITCHED);
    assert!(did(&mut rig).contains(&"say next".to_owned()));
}

#[test]
fn a_stuck_caret_watch_ends_after_the_user_leaves() {
    let mut rig = in_window(1);
    focus(&mut rig, 1);
    caret_key(&mut rig, watches);
    rig.answer(APP, caret_read());
    did(&mut rig);
    rig.pass(CHECK * 2);
    assert_eq!(did(&mut rig), [""; 0]);
    rig.goes_to(&[3]);
    rig.pass(CHECK);
    assert_eq!(did(&mut rig), ["say Unanswered(Left)"]);
}

#[test]
fn a_request_waiting_for_its_peer_ends_unsent_when_its_window_leaves_the_front() {
    let mut rig = Rig::new();
    rig.goes_to(&[1]);
    rig.does(|cx| cx.serve(APP));
    rig.step(Input::Probe(reads(1)));
    rig.step(Input::Probe(says("next")));
    rig.goes_to(&[3]);
    rig.pass(SWITCHED);
    assert_eq!(did(&mut rig), ["say next"]);
    rig.ready(APP);
    assert_eq!(did(&mut rig), [""; 0]);
}

/// The user was in its window, and goes to another, whose read waits.
#[test]
fn a_withdrawn_call_in_the_way_is_stopped_once() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.goes_to(&[1]);
    rig.step(Input::Probe(reads(1)));
    rig.pass(HANDLING_DEADLINE);
    assert_eq!(did(&mut rig), ["ask 40 Activate"]);
    rig.goes_to(&[3]);
    rig.step(Input::Probe(reads(3)));
    rig.pass(SWITCHED);
    let mut first = did(&mut rig);
    first.sort();
    assert_eq!(first, ["ask 40 Activate", "stop"]);
    rig.answer(APP, activated());
    rig.step(Input::Probe(reads(3)));
    rig.pass(SWITCHED);
    assert_eq!(did(&mut rig), ["ask 40 Activate"]);
}

#[test]
fn a_withdrawn_call_that_has_returned_is_not_stopped() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.goes_to(&[1]);
    rig.step(Input::Probe(reads(1)));
    rig.pass(HANDLING_DEADLINE);
    rig.step(Input::Probe(reads(1)));
    rig.answer(APP, activated());
    did(&mut rig);
    rig.goes_to(&[3]);
    rig.step(Input::Probe(reads(3)));
    rig.pass(SWITCHED);
    assert_eq!(did(&mut rig), ["ask 40 Activate"]);
}

#[test]
fn stuck_work_ends_after_the_user_leaves() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.goes_to(&[1]);
    focus(&mut rig, 1);
    rig.probe(copy);
    rig.step(Input::Probe(says("next")));
    rig.goes_to(&[3]);
    rig.pass(SWITCHED);
    assert_eq!(did(&mut rig), ["abandon work", "say next"]);
}

/// Work that failed is told from work given up, and that from work the user
/// left.
#[test]
fn each_way_blocking_work_fails_reaches_its_job() {
    type Ends = fn(&mut Rig, RequestNumber);
    let endings: [(Ends, &str); 3] = [
        (
            |rig, work| rig.step(Input::Worked(work, Some(WorkDone::Failed))),
            "say Err(Failed)",
        ),
        (
            |rig, work| rig.step(Input::Worked(work, None)),
            "say Err(NotStarted)",
        ),
        (
            |rig, _work| {
                rig.goes_to(&[3]);
                rig.pass(SWITCHED);
            },
            "say Err(Left)",
        ),
    ];
    for (ends, said) in endings {
        let mut rig = in_window(1);
        focus(&mut rig, 1);
        rig.probe(|mut cx: Cx| async move {
            let copied = cx.blocking(Clipboard::write("text".to_owned())).await;
            cx.say(format!("{copied:?}"));
            Ok(())
        });
        let work = rig.work.expect("work began");
        ends(&mut rig, work);
        assert!(rig.took().contains(&said.to_owned()), "{said}");
    }
}

/// Blocking work abandoned to a stuck clipboard answers no later work.
#[test]
fn late_blocking_work_is_not_the_next_works_answer() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.goes_to(&[1]);
    focus(&mut rig, 1);
    rig.probe(copy);
    let stuck = rig.work.expect("work began");
    rig.goes_to(&[3]);
    rig.pass(SWITCHED);
    rig.probe(copy);
    did(&mut rig);
    rig.step(Input::Worked(stuck, Some(WorkDone::Failed)));
    assert_eq!(did(&mut rig), [""; 0]);
    let work = rig.work.expect("work began");
    rig.step(Input::Worked(work, Some(WorkDone::Written(()))));
    assert_eq!(did(&mut rig), ["say ()"]);
}

#[test]
fn work_goes_on_while_the_user_stays() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.goes_to(&[1]);
    focus(&mut rig, 1);
    rig.probe(copy);
    rig.pass(HANDLING_DEADLINE * 2);
    assert_eq!(did(&mut rig), [""; 0]);
    let work = rig.work.expect("work began");
    rig.step(Input::Worked(work, Some(WorkDone::Written(()))));
    assert_eq!(did(&mut rig), ["say ()"]);
}

/// Running what is pending, or blocking work, starts a chain's time again.
#[test]
fn another_kind_of_wait_starts_the_time_again() {
    for pumps in [true, false] {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.goes_to(&[1]);
        rig.probe(move |mut cx: Cx| async move {
            let _ = cx.ask(&at(APP, 1), plan().0).await;
            if pumps {
                cx.run_pending(&Pressed::fixture()).await;
            } else {
                let _ = cx.blocking(Clipboard::read()).await;
            }
            let _ = cx.ask(&at(APP, 1), plan().0).await;
            cx.say("over");
            Ok(())
        });
        rig.pass(just_under(HANDLING_DEADLINE));
        rig.answer(APP, activated());
        if !pumps {
            let work = rig.work.expect("work began");
            rig.pass(Duration::from_secs(2));
            rig.step(Input::Worked(work, Some(WorkDone::Read(None))));
        }
        did(&mut rig);
        rig.pass(just_under(HANDLING_DEADLINE));
        assert_eq!(did(&mut rig), [""; 0]);
        rig.pass(Duration::from_micros(1));
        assert_eq!(did(&mut rig), ["say over"]);
    }
}

/// The pop-up has the keyboard focus, on a thread of its own.
#[test]
fn a_read_goes_on_under_a_pop_up_its_window_owns() {
    for window in [1, 2] {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.goes_to(&[1]);
        rig.step(Input::Probe(reads(window)));
        rig.step(Input::Probe(says("next")));
        did(&mut rig);
        rig.goes_to(&[2, 1]);
        rig.pass(SWITCHED);
        assert_eq!(did(&mut rig), [""; 0]);
    }
}

/// Core keeps no front window of its own.
#[test]
fn a_read_is_sent_whatever_window_an_event_says_is_in_front() {
    let mut rig = in_window(1);
    let follow = rig.listening();
    let front = Item::Event(Box::new(fixtures::foreground(3)));
    rig.item(Peer::Listener, follow, front);
    rig.step(Input::Probe(reads(1)));
    rig.pass(CHECK * 2);
    assert_eq!(did(&mut rig), ["ask 40 Activate"]);
}

#[test]
fn a_switch_alone_stops_no_records_request() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.goes_to(&[1]);
    call(&mut rig, 1);
    did(&mut rig);
    rig.goes_to(&[3]);
    rig.pass(SWITCHED);
    assert_eq!(did(&mut rig), [""; 0]);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), [Woke::Answered]);
}

// Giving up.

#[test]
fn a_wait_is_given_up_once_neither_window_is_in_use() {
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
            focus(&mut rig, window);
        }
        rig.probe(move |cx| ask(cx, APP, read));
        rig.took();
        match front {
            Some(window) => rig.goes_to(&[window]),
            None => rig.front = None,
        }
        rig.pass(just_under(CHECK));
        assert_eq!(rig.took(), [""; 0]);
        rig.pass(Duration::from_micros(1));
        let ended: &[&str] = if ends { &left } else { &[] };
        assert_eq!(rig.took(), ended, "{read} {focused:?} {front:?}");
        if !ends {
            rig.pass(HANDLING_DEADLINE);
            assert!(rig.took().contains(&"say NotResponding".to_owned()));
        }
    }
}

/// The focus's window keeps a wait going whether its node was found or its
/// reader has ended: the check judges the committed focus's window, kept in
/// its line in every state. Here the focus is in window 3, the read in 1.
#[test]
fn a_wait_is_kept_by_the_window_of_a_focus_unfound_or_detached() {
    let left = ["say Left", "cancel 40 Withdrawn"];
    let unfound: fn(&mut Rig) = |rig| {
        rig.change(|core| core.commit_focus_fixture(None, fixtures::window(3)));
    };
    let detached: fn(&mut Rig) = |rig| {
        focus_of(rig, OTHER, 3);
        rig.step(Input::PipeEnded(rig.generation(OTHER)));
        assert!(rig.change(|core| core.focus().detached()));
    };
    for (commits, state) in [(unfound, "unfound"), (detached, "detached")] {
        for (front, ends) in [(3, false), (4, true)] {
            let mut rig = in_window(1);
            commits(&mut rig);
            let window = rig.change(|core| core.focus().window().map(|it| it.handle.0));
            assert_eq!(window, Some(3), "{state}");
            rig.probe(|cx| ask(cx, APP, 1));
            rig.took();
            rig.goes_to(&[front]);
            rig.pass(just_under(CHECK));
            assert_eq!(rig.took(), [""; 0], "{state} {front}");
            rig.pass(Duration::from_micros(1));
            let ended: &[&str] = if ends { &left } else { &[] };
            assert_eq!(rig.took(), ended, "{state} {front}");
        }
    }
}

/// As a toast does, which is spoken though the user has left.
#[test]
fn a_job_waiting_in_line_behind_a_slow_read_still_reads() {
    let mut rig = in_window(1);
    rig.probe(|cx| ask(cx, APP, 1));
    rig.probe(|cx| ask(cx, OTHER, 5));
    rig.goes_to(&[3]);
    rig.took();
    rig.pass(CHECK);
    let mut did = rig.took();
    did.sort();
    assert_eq!(did, ["ask 50 Activate", "cancel 40 Withdrawn", "say Left"]);
    rig.answer(OTHER, activated());
    assert_eq!(rig.took(), ["say Ok(None)"]);
}

/// As the shell list's walk does, which its record asks for.
#[test]
fn giving_up_ends_no_records_request() {
    let mut rig = in_window(1);
    call(&mut rig, 1);
    rig.probe(|cx| ask(cx, OTHER, 1));
    rig.goes_to(&[3]);
    rig.took();
    rig.pass(SWITCHED);
    assert_eq!(rig.took(), ["say Left", "cancel 50 Withdrawn"]);
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), [Woke::Answered]);
}

/// The check is due already, for a record's request.
#[test]
fn a_wait_is_given_half_a_second_of_its_own() {
    let mut rig = in_window(3);
    call(&mut rig, 3);
    rig.pass(CHECK / 2);
    rig.probe(|cx| ask(cx, OTHER, 1));
    rig.took();
    rig.pass(CHECK / 2);
    assert_eq!(rig.checked.len(), 1);
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(CHECK);
    assert_eq!(rig.took(), ["say Left", "cancel 50 Withdrawn"]);
}

#[test]
fn only_a_request_with_a_window_or_blocking_work_is_checked() {
    let mut rig = in_window(3);
    rig.listening();
    rig.probe(|mut cx: Cx| async move {
        let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture()));
        let _ = cx.ask(Desktop, read).await;
        Ok(())
    });
    rig.pass(just_under(HANDLING_DEADLINE));
    assert_eq!(rig.checked, [[]; 0]);
    rig.pass(CHECK);
    rig.probe(copy);
    rig.pass(CHECK);
    assert_eq!(rig.checked, [[]]);
}

/// A slow read before it is no part of a copy's time.
#[test]
fn a_switch_ends_no_healthy_copy() {
    let mut rig = in_window(1);
    focus(&mut rig, 1);
    rig.probe(|mut cx: Cx| async move {
        let _ = cx.ask(&at(APP, 1), plan().0).await;
        copy(cx).await
    });
    rig.pass(CHECK * 3 + CHECK / 2);
    rig.answer(APP, activated());
    rig.goes_to(&[3]);
    did(&mut rig);
    rig.pass(just_under(CHECK));
    assert_eq!(did(&mut rig), [""; 0]);
    let work = rig.work.expect("work began");
    rig.step(Input::Worked(work, Some(WorkDone::Written(()))));
    assert_eq!(did(&mut rig), ["say ()"]);
}

/// Ending it by time needs no window in front, and a focus has no limit.
#[test]
fn work_with_no_focus_ends_at_the_deadline() {
    for focused in [false, true] {
        let mut rig = in_window(1);
        if focused {
            focus(&mut rig, 1);
        }
        rig.front = None;
        rig.probe(copy);
        rig.pass(just_under(HANDLING_DEADLINE));
        assert_eq!(did(&mut rig), [""; 0]);
        rig.pass(Duration::from_micros(1));
        let ended: &[&str] = if focused { &[] } else { &["abandon work"] };
        assert_eq!(did(&mut rig), ended);
    }
}

#[test]
fn a_check_waits_for_the_last_ones_answer() {
    let mut rig = in_window(1);
    rig.stalled = true;
    rig.probe(|cx| ask(cx, APP, 1));
    rig.pass(CHECK * 5);
    assert_eq!(rig.checked.len(), 1);
    rig.answer_check();
    rig.pass(just_under(CHECK));
    assert_eq!(rig.checked.len(), 1);
    rig.pass(Duration::from_micros(1));
    assert_eq!(rig.checked.len(), 2);
}

/// Hung requests end first, then the running job's wait, and only what is
/// still awaited then frees a reader.
#[test]
fn a_checks_answer_is_taken_in_order() {
    for (hung, said) in [(false, "say Left"), (true, "say NotResponding")] {
        let mut rig = in_window(3);
        call(&mut rig, 1);
        rig.probe(|cx| ask(cx, APP, 5));
        rig.took();
        if hung {
            rig.hung.push(fixtures::window(5).handle);
        }
        rig.pass(CHECK);
        assert_eq!(rig.took(), [said, "cancel 40 Withdrawn"]);
        assert_eq!(rig.woke(), []);
    }
}

// Freeing a reader.

/// The record's older request is about window `older`, and the running job's
/// about window `newer`.
#[test]
fn an_older_request_is_stopped_when_it_is_in_the_way() {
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
        if let Some((peer, window)) = focused {
            focus_of(&mut rig, peer, window);
        }
        if front.is_none() {
            rig.front = None;
        }
        call(&mut rig, older);
        rig.step(Input::Probe(reads(newer)));
        rig.took();
        rig.pass(just_under(CHECK));
        assert_eq!(rig.took(), [""; 0]);
        rig.pass(Duration::from_micros(1));
        let case = format!("{older} {newer} {focused:?} {front:?}");
        let stopped: &[&str] = if stops {
            &["cancel 40 ForegroundStop"]
        } else {
            &[]
        };
        assert_eq!(rig.took(), stopped, "{case}");
        rig.pass(CHECK * 2);
        assert_eq!(rig.took(), [""; 0], "{case}");
        rig.answer(APP, activated());
        let woke: &[Woke] = if stops {
            &[Woke::Unanswered(NotRead::Unanswered(Unanswered::Left))]
        } else {
            &[]
        };
        assert_eq!(rig.woke(), woke, "{case}");
    }
}

/// Its time counts from when its reader had started.
#[test]
fn a_request_frees_its_reader_half_a_second_after_it_was_sent() {
    let mut rig = Rig::new();
    rig.goes_to(&[3]);
    rig.does(|cx| cx.serve(APP));
    call(&mut rig, 1);
    rig.step(Input::Probe(reads(3)));
    rig.pass(CHECK + CHECK / 2);
    rig.ready(APP);
    did(&mut rig);
    rig.pass(CHECK / 2);
    assert_eq!(rig.checked.len(), 2);
    assert_eq!(did(&mut rig), [""; 0]);
    rig.pass(CHECK);
    assert_eq!(did(&mut rig), ["stop"]);
}

/// What withdraws a request about window 1.
type Withdraws = fn(&mut Rig);

#[test]
fn a_withdrawn_request_in_the_way_is_stopped_whatever_withdrew_it() {
    let withdrawals: [(&str, Withdraws); 4] = [
        ("its ticket dropped", |rig| {
            call(rig, 1);
            rig.change(|core| core.features.probe.keep_call(None));
        }),
        ("given up", |rig| {
            rig.step(Input::Probe(reads(1)));
            rig.pass(CHECK);
        }),
        ("out of time", |rig| {
            call(rig, 1);
            rig.pass(HANDLING_DEADLINE);
        }),
        ("its window hung", |rig| {
            call(rig, 1);
            rig.hung.push(fixtures::window(1).handle);
            rig.pass(CHECK);
        }),
    ];
    for (name, withdraws) in withdrawals {
        let mut rig = in_window(3);
        withdraws(&mut rig);
        did(&mut rig);
        rig.step(Input::Probe(reads(3)));
        rig.pass(SWITCHED);
        let mut stopped = did(&mut rig);
        stopped.sort();
        assert_eq!(stopped, ["ask 40 Activate", "stop"], "{name}");
    }
}

/// What may show that a withdrawn call has returned.
#[test]
fn a_withdrawn_request_is_forgotten_once_its_call_has_returned() {
    let shown: [(&str, Withdraws, bool); 3] = [
        (
            "a bare not there",
            |rig| rig.answer(APP, Outcome::NotThere),
            false,
        ),
        ("a result", |rig| rig.answer(APP, activated()), true),
        (
            "the program's exit",
            |rig| {
                rig.answer(APP, Outcome::NotThere);
                let follow = rig.listening();
                let gone = Item::ProcessExited { pid: Pid(40) };
                rig.item(Peer::Listener, follow, gone);
            },
            true,
        ),
    ];
    for (name, shows, forgotten) in shown {
        let mut rig = in_window(3);
        call(&mut rig, 1);
        rig.change(|core| core.features.probe.keep_call(None));
        rig.step(Input::Probe(reads(3)));
        shows(&mut rig);
        rig.step(Input::Probe(reads(3)));
        did(&mut rig);
        rig.pass(SWITCHED);
        let stopped: &[&str] = if forgotten { &[] } else { &["stop"] };
        assert_eq!(did(&mut rig), stopped, "{name}");
    }
}

/// The listener tells of an element of `program` in window `window`.
fn hears(rig: &mut Rig, follow: RequestNumber, program: u32, window: u64) {
    let tell = Tell {
        process: Pid(program),
        object: Told::Element {
            token: fixtures::sent(window, window),
            runtime_id: RuntimeId(vec![42]),
        },
        ..fixtures::tell(EventKind::Selection, window)
    };
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
}

/// Asks the listener about the older or the newer of the last two elements.
fn asks_of(rig: &mut Rig, which: usize) {
    rig.probe(move |mut cx: Cx| async move {
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let element = &elements[which].0;
        let subject = Subject::Token(element.clone(), Sealed::fixture());
        let _ = cx.ask(element, step::Activate { subject }).await;
        Ok(())
    });
}

/// Has the probe's record ask the listener about the older of them.
fn calls_of(rig: &mut Rig) {
    rig.does(|cx| {
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let element = &elements[0].0;
        let subject = Subject::Token(element.clone(), Sealed::fixture());
        let mut plan = Plan::new();
        plan.add(step::Activate { subject });
        cx.call(element, plan, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
    });
}

#[test]
fn the_listener_is_freed_by_program_and_not_by_window() {
    for (newer, stops) in [(60, true), (70, false)] {
        let mut rig = in_window(3);
        let follow = rig.listening();
        hears(&mut rig, follow, 60, 1);
        hears(&mut rig, follow, newer, 3);
        calls_of(&mut rig);
        asks_of(&mut rig, 1);
        rig.took();
        rig.pass(CHECK);
        let stopped: &[&str] = if stops {
            &["cancel Listener ForegroundStop"]
        } else {
            &[]
        };
        assert_eq!(rig.took(), stopped);
    }
}

/// Another program's reads are made by another worker.
#[test]
fn the_listener_forgets_a_withdrawn_request_by_program() {
    for exits in [false, true] {
        let mut rig = in_window(3);
        let follow = rig.listening();
        hears(&mut rig, follow, 60, 1);
        hears(&mut rig, follow, 60, 3);
        calls_of(&mut rig);
        rig.change(|core| core.features.probe.keep_call(None));
        hears(&mut rig, follow, 70, 5);
        asks_of(&mut rig, 1);
        rig.answer(Peer::Listener, activated());
        if exits {
            let gone = Item::ProcessExited { pid: Pid(60) };
            rig.item(Peer::Listener, follow, gone);
        }
        asks_of(&mut rig, 0);
        did(&mut rig);
        rig.pass(CHECK);
        let stopped: &[&str] = if exits { &[] } else { &["stop"] };
        assert_eq!(did(&mut rig), stopped);
    }
}

/// A result shows nothing of a call begun after its own.
#[test]
fn an_older_result_forgets_no_newer_withdrawn_request() {
    let mut rig = in_window(3);
    call(&mut rig, 1);
    let older = rig.last(APP);
    rig.step(Input::Probe(reads(1)));
    rig.pass(CHECK);
    rig.send(rig.generation(APP), fixtures::ended(older, activated()));
    rig.step(Input::Probe(reads(3)));
    did(&mut rig);
    rig.pass(CHECK);
    assert_eq!(did(&mut rig), ["stop"]);
}

#[test]
fn a_watch_is_never_checked() {
    let mut rig = in_window(1);
    focus(&mut rig, 1);
    rig.pass(CHECK * 2);
    assert_eq!(rig.checked, [[]; 0]);
}

/// Its reader's worker absorbs the wait, so the shell sends it to a window
/// that is hung.
#[test]
fn a_watch_has_no_due_time_and_no_window_to_refuse_it_for() {
    let mut rig = in_window(1);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!((rig.judged, rig.bound), (None, Some(Bound::Open)));
}

#[test]
fn an_outpost_that_ends_a_watch_is_kept() {
    let mut rig = in_window(1);
    focus(&mut rig, 1);
    rig.answer(APP, Outcome::Ended(EndReason::FollowEnded));
    assert_eq!(rig.took(), [""; 0]);
    let ended = Decision::WatchEnded(rig.last(APP), WatchEnd::Followed);
    assert_eq!(rig.decisions, [ended]);
    assert_eq!(rig.woke(), []);
}

#[test]
fn a_withdrawn_watch_in_the_way_is_stopped_once() {
    let mut rig = in_window(1);
    focus(&mut rig, 1);
    // The user goes to window 3, where the focus is not found.
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(3)));
    did(&mut rig);
    rig.goes_to(&[3]);
    rig.step(Input::Probe(reads(3)));
    rig.pass(SWITCHED);
    assert_eq!(did(&mut rig), ["ask 40 Activate", "stop"]);
}
