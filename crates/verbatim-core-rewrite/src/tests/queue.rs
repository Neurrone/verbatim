//! The waiting line, its hooks, and "run what's pending".

use std::time::Duration;

use verbatim_model::event_kind::EventKind;

use super::{APP, Rig, activated, ask, ids, says};
use crate::probe::{Happened, Job};
use crate::{Defect, Ended, Input, Peer};

/// A probe that waits for an answer of the application's.
fn holding() -> Job {
    Job::new("holding", |cx| ask(cx, APP, 1))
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

/// The events told, as they show.
fn told(rig: &Rig) -> Vec<Happened> {
    rig.driver.core().features.probe.told().to_vec()
}

/// The name changes of the listener's elements `tokens`, as they show.
fn names(rig: &Rig, tokens: &[u64]) -> Vec<Happened> {
    let listener = rig.generation(Peer::Listener);
    let names = ids(tokens).into_iter().map(|id| {
        let element = format!("{id:?} of {listener:?}");
        Happened::new(EventKind::NameChange, Some(element))
    });
    names.collect()
}

#[test]
fn a_newer_event_takes_the_last_place() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.tell(follow, EventKind::NameChange, 1);
    let between = Job::new("between", |mut cx| async move {
        let told = cx.read(|core| core.features.probe.told().len()).await;
        cx.apply(move |core| core.say(format!("{told} told"))).await;
        Ended::Done
    });
    rig.step(Input::Probe(between));
    rig.tell(follow, EventKind::NameChange, 2);
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say 0 told"]);
    assert_eq!(told(&rig), names(&rig, &[2]));
}

/// So a steady stream of events never keeps one of their jobs from running.
#[test]
fn an_event_of_the_current_round_is_not_replaced() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(holding()));
    rig.tell(follow, EventKind::NameChange, 1);
    rig.answer(APP, activated());
    rig.tell(follow, EventKind::NameChange, 2);
    rig.answer(APP, activated());
    assert_eq!(told(&rig), names(&rig, &[1, 2]));
}

/// Pumps once the running job ends, then says "resumed".
fn pumping() -> Job {
    Job::new("pumping", |mut cx| async move {
        cx.run_pending().await;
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

/// What the pump waits for is a round, so nothing replaces it.
#[test]
fn a_pump_runs_an_entry_whose_successor_arrives_meanwhile() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.step(Input::Probe(holding()));
    rig.step(Input::Probe(pumping()));
    rig.step(Input::Probe(holding()));
    rig.tell(follow, EventKind::NameChange, 1);
    rig.answer(APP, activated());
    rig.tell(follow, EventKind::NameChange, 2);
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say resumed"]);
    assert_eq!(told(&rig), names(&rig, &[1, 2]));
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
            cx.run_pending().await;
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
        cx.run_pending().await;
        cx.apply(|core| core.say("resumed")).await;
        Ended::Done
    });
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    let dump = rig.driver.dump();
    let front = dump.front().expect("a job runs");
    assert_eq!(front.job(), "holding");
    assert!(front.at().file().ends_with("tests.rs"), "{front:?}");
    let [paused] = dump.paused() else {
        panic!("one is paused");
    };
    assert_eq!(paused.job(), "probe");
    assert!(paused.at().file().ends_with("queue.rs"), "{paused:?}");
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "say resumed"]);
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
fn a_wake_waits_its_turn() {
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
