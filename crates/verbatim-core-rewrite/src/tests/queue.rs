//! The waiting line, its hooks, and "run what's pending".

use std::time::Duration;

use verbatim_model::KeySeq;

use super::{APP, Rig, activated, ask, says};
use crate::probe::{Job, Stage};
use crate::{Arrival, Decision, Defect, Ended, EndedWaiting, Input, Tag};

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

/// It takes its own place, behind what arrived between the two.
#[test]
fn a_job_that_supersedes_replaces_every_queued_job_with_its_tag() {
    let mut rig = Rig::new();
    rig.up(APP);
    // The running job has the tag too, and is never removed.
    rig.step(Input::Probe(holding().tagged(Tag::MouseMove)));
    for (text, tag) in [
        ("first", Tag::MouseMove),
        ("between", Tag::Focus),
        ("second", Tag::MouseMove),
    ] {
        rig.step(Input::Probe(says(text).tagged(tag)));
    }
    let newest = says("newest").tagged(Tag::MouseMove).superseding();
    rig.step(Input::Probe(newest));
    rig.step(Input::Probe(says("kept").tagged(Tag::MouseMove)));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(
        rig.took(),
        ["say Ok(None)", "say between", "say newest", "say kept"]
    );
    let superseded = Decision::Superseded(Tag::MouseMove);
    assert_eq!(rig.decisions, [superseded, superseded]);
}

/// The round that begins as the first job of a pair starts holds the second.
#[test]
fn a_steady_pair_of_superseding_jobs_both_run() {
    let mut rig = Rig::new();
    rig.up(APP);
    let pair = |rig: &mut Rig| {
        for (name, tag) in [("A", Tag::MouseMove), ("B", Tag::Focus)] {
            let reads = Job::new(name, move |mut cx| async move {
                cx.apply(move |core| core.say(name)).await;
                ask(cx, Stage::Read, APP, 1).await
            });
            rig.step(Input::Probe(reads.tagged(tag).superseding()));
        }
    };
    pair(&mut rig);
    for _ in 0..6 {
        pair(&mut rig);
        rig.answer(APP, activated());
    }
    let took = rig.took();
    let ran: Vec<_> = took
        .iter()
        .filter(|it| ["say A", "say B"].contains(&it.as_str()))
        .collect();
    assert_eq!(
        ran,
        [
            "say A", "say A", "say B", "say A", "say B", "say A", "say B"
        ]
    );
}

#[test]
fn a_job_dropped_at_its_arrival_supersedes_none() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(says("kept").tagged(Tag::MouseMove)));
    let dropped = says("dropped").tagged(Tag::MouseMove).superseding();
    let dropped = dropped.arriving(|_queue| Arrival::Drop("a test's"));
    rig.step(Input::Probe(dropped));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say kept"]);
}

#[test]
fn an_entry_dropped_at_its_arrival_never_runs() {
    let mut rig = Rig::new();
    let dropped = says("dropped").arriving(|_queue| Arrival::Drop("a test's"));
    rig.step(Input::Probe(dropped));
    assert_eq!(rig.took(), [""; 0]);
    assert_eq!(rig.decisions, [Decision::Dropped("a test's")]);
}

/// Pumps once the running job ends, then says "resumed".
fn pumping() -> Job {
    Job::new("pumping", |mut cx| async move {
        cx.run_pending(Stage::Read).await;
        cx.apply(|core| core.say("resumed")).await;
        Ended::Done
    })
}

#[test]
fn a_pump_runs_what_waited_and_nothing_that_arrives_later() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(pumping()));
    let pushing = Job::new("pushing", |mut cx| async move {
        cx.apply(|core| {
            core.say("waited");
            core.push(says("later"));
        })
        .await;
        Ended::Done
    });
    rig.step(Input::Probe(pushing));
    rig.step(Input::Probe(says("waited too")));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(
        rig.took(),
        [
            "say Ok(None)",
            "say waited",
            "say waited too",
            "say resumed",
            "say later"
        ]
    );
}

/// The entries a foreground change ends leave no room for later ones.
#[test]
fn a_pump_whose_entries_end_unrun_resumes_before_later_arrivals() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(pumping()));
    rig.step(Input::Probe(holding()));
    for text in ["first", "second"] {
        let leaving = says(text).leaving("left", KeySeq::new(1));
        rig.step(Input::Probe(leaving));
    }
    rig.answer(APP, activated());
    rig.foreground(follow, 2);
    rig.step(Input::Probe(says("later")));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say resumed", "say later"]);
}

/// What the pump waits for is a round, so nothing replaces it.
#[test]
fn a_pump_runs_an_entry_whose_successor_arrives_meanwhile() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(pumping()));
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(says("older").tagged(Tag::Focus)));
    rig.answer(APP, activated());
    let newer = says("newer").tagged(Tag::Focus).superseding();
    rig.step(Input::Probe(newer));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(
        rig.took(),
        ["say Ok(None)", "say older", "say resumed", "say newer"]
    );
}

/// What arrives while the inner pump runs waits for both jobs to go on.
#[test]
fn a_pump_inside_a_pump_leaves_the_outer_one_nothing_to_wait_for() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(pumping()));
    rig.step(Input::Probe(pumping()));
    rig.step(Input::Probe(holding()));
    rig.answer(APP, activated());
    rig.step(Input::Probe(says("later")));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(
        rig.took(),
        ["say Ok(None)", "say resumed", "say resumed", "say later"]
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
    rig.foreground(follow, 2);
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
