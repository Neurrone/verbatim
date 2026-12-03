//! The waiting line, its hooks, and "run what's pending".

use std::time::Duration;

use verbatim_model::KeySeq;
use verbatim_model::peer::{EndCause, Item, fixtures};

use super::{APP, Rig, activated, ask, says};
use crate::probe::{Job, Stage};
use crate::{Arrival, Decision, Defect, Ended, EndedWaiting, Input, Peer};

/// A probe that waits for an answer of the application's.
fn holding() -> Job {
    Job::new("holding", |cx| ask(cx, Stage::Read, APP, 1))
}

#[test]
fn entries_run_one_at_a_time_in_arrival_order() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(says("second")));
    rig.step(Input::Probe(says("third")));
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say second", "say third"]);
}

#[test]
fn a_merged_entry_keeps_the_place_of_the_one_it_replaces() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(says("old")));
    rig.step(Input::Probe(says("between")));
    let newer = says("new").arriving(|queue| {
        let mut waiting = queue.waiting();
        Arrival::Merge(waiting.next().expect("one waits").0)
    });
    rig.step(Input::Probe(newer));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say new", "say between"]);
}

#[test]
fn an_entry_dropped_at_its_arrival_never_runs() {
    let mut rig = Rig::new();
    let dropped = says("dropped").arriving(|_queue| Arrival::Drop("a test's"));
    rig.step(Input::Probe(dropped));
    assert_eq!(rig.took(), [""; 0]);
    assert_eq!(rig.decisions, [Decision::Dropped("a test's")]);
}

/// "Run what's pending" takes one entry more than waited, as NVDA's
/// `flushQueue` does, and the rest wait for the paused job.
#[test]
fn a_pump_runs_what_waited_and_one_more_before_its_job_goes_on() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.probe(|mut cx| async move {
        cx.run_pending(Stage::Read).await;
        cx.apply(|core| core.say("resumed")).await;
        Ended::Done
    });
    let pushing = Job::new("pushing", |mut cx| async move {
        cx.apply(|core| {
            core.say("waited");
            core.push(says("one more"));
            core.push(says("after"));
        })
        .await;
        Ended::Done
    });
    rig.step(Input::Probe(pushing));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(
        rig.took(),
        [
            "say Ok(None)",
            "say waited",
            "say one more",
            "say resumed",
            "say after"
        ]
    );
}

#[test]
fn a_pump_inside_a_pump_resumes_first() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    for name in ["outer", "inner"] {
        rig.probe(move |mut cx| async move {
            cx.run_pending(Stage::Read).await;
            cx.apply(move |core| core.say(name)).await;
            Ended::Done
        });
    }
    rig.step(Input::Probe(says("last")));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(
        rig.took(),
        ["say Ok(None)", "say last", "say inner", "say outer"]
    );
}

#[test]
fn a_pump_waits_for_the_requests_of_the_jobs_it_runs() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|mut cx| async move {
        cx.apply(|core| core.push(holding())).await;
        cx.run_pending(Stage::Caret).await;
        cx.apply(|core| core.say("resumed")).await;
        Ended::Done
    });
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    let dump = rig.driver.dump();
    assert_eq!(dump.front(), Some(Stage::Read.into()));
    assert_eq!(dump.paused(), [Some(Stage::Caret.into())]);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say resumed"]);
}

/// A waiting entry ended by the foreground passes its held key, ahead of
/// the entries still waiting.
#[test]
fn a_foreground_change_ends_the_entries_that_do_not_stay() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Pressed(super::keys::held(1)));
    let leaving = says("leaving").leaving("left", KeySeq::new(1));
    rig.step(Input::Probe(leaving));
    rig.step(Input::Probe(says("staying")));
    rig.took();
    let tell = fixtures::foreground(follow, 2, &[]);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
    assert_eq!(rig.took(), ["keys held 1"]);
    let ended = Decision::EndedWaiting(EndedWaiting::Foreground("left"));
    assert!(rig.decisions.contains(&ended));
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say staying"]);
}

#[test]
fn a_job_waiting_on_anything_but_its_context_is_ended() {
    let mut rig = Rig::new();
    rig.defects = vec![Defect::StrayWait];
    rig.probe(|_cx| async {
        std::future::pending::<()>().await;
        Ended::Done
    });
    rig.step(Input::Probe(says("next")));
    assert_eq!(rig.took(), ["say next"]);
    assert_eq!(rig.defects, []);
}

#[test]
fn an_entry_merged_with_none_joins_the_line() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(says("gone")));
    let view = rig.driver.core().queue_view();
    let gone = view.waiting().next().expect("one waits").0;
    rig.answer(APP, activated());
    rig.took();
    let merged = says("merged").arriving(move |_queue| Arrival::Merge(gone));
    rig.defects = vec![Defect::MergedWithNone];
    rig.step(Input::Probe(merged));
    assert_eq!(rig.took(), ["say merged"]);
    assert_eq!(rig.defects, []);
}

/// A wake joins the line, where no hook sees it or ends it.
#[test]
fn a_wake_waits_its_turn_unseen() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.apply(|core| {
        let key = crate::features::RecordKey::Probe;
        let due = core.due_in(Duration::from_millis(10), key);
        core.features.probe.keep_due(Some(due));
    });
    rig.step(Input::Probe(holding()));
    rig.pass(Duration::from_millis(20));
    assert_eq!(rig.driver.dump().waiting(), 1);
    assert_eq!(rig.driver.core().queue_view().waiting().count(), 0);
    assert!(!rig.driver.core().queue_view().raises(EndCause::LaterKey));
    rig.answer(APP, activated());
    assert_eq!(rig.woke(), [crate::probe::Woke::Fired]);
}

#[test]
fn a_dropped_time_wakes_nothing() {
    let mut rig = Rig::new();
    rig.apply(|core| {
        let key = crate::features::RecordKey::Probe;
        let due = core.due_in(Duration::from_millis(10), key);
        core.features.probe.keep_due(Some(due));
    });
    rig.apply(|core| core.features.probe.keep_due(None));
    rig.pass(Duration::from_millis(20));
    assert_eq!(rig.woke(), []);
}
