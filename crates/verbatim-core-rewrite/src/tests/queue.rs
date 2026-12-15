//! The job queue: its waiting jobs, its hooks, and "run what's pending".

use crate::Drain;
use crate::commands::Pressed;
use std::time::Duration;

use verbatim_protocol::peer::EventKind;

use super::APP;
use super::inputs::{activated, ask, ids, says};
use super::rig::Rig;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::probe::{self, Happened, Job};
use crate::{Defect, Input, Peer};

/// A probe that waits for an answer of the application's.
fn holding() -> Job {
    Job::new("holding", |cx| ask(cx, APP, 1))
}

#[test]
fn entries_run_one_at_a_time_in_arrival_order() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.step(Input::Probe(says("second"))).nothing();
    rig.step(Input::Probe(says("third"))).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say second", "say third"]
    );
}

/// The events told, as they show.
fn told(rig: &Rig) -> Vec<Happened> {
    rig.reducer.core().features.probe.told().to_vec()
}

/// The name changes of the listener's elements `tokens`, as they show.
fn names(rig: &Rig, tokens: &[u64]) -> Vec<Happened> {
    let listener = rig.generation(Peer::Listener);
    let names = ids(tokens).into_iter().map(|id| {
        let element = format!("{id:?} of {listener:?}");
        Happened::new(EventKind::UiaElementSelected, Some(element))
    });
    names.collect()
}

#[test]
fn a_newer_event_takes_the_last_place() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    let between = Job::new("between", |mut cx| async move {
        let told = cx.read(|core| core.features.probe.told().len());
        cx.say(format!("{told} told"));
        Ok(())
    });
    rig.step(Input::Probe(between)).nothing();
    rig.tell(EventKind::UiaElementSelected, 2).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)", "say 0 told"]);
    assert_eq!(told(&rig), names(&rig, &[2]));
    assert_eq!(
        rig.decided(),
        ["replaced Listener(PeerGeneration(RequestNumber(2)))"]
    );
}

/// So a steady stream of events never keeps one of their jobs from running.
#[test]
fn an_event_of_the_current_round_is_not_replaced() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.step(Input::Probe(holding())).nothing();
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    rig.tell(EventKind::UiaElementSelected, 2).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(told(&rig), names(&rig, &[1]));
    // The newer joined during the round, so it waits for the pump its
    // arrival asked for, 10 ms after the round's end (`core.py` 1047 to 1048).
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(told(&rig), names(&rig, &[1, 2]));
}

/// Pumps once the running job ends, then says "resumed".
fn pumping() -> Job {
    Job::new("pumping", |mut cx| async move {
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        cx.say("resumed");
        Ok(())
    })
}

#[test]
fn a_pump_runs_what_waited_and_nothing_that_arrives_later() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.step(Input::Probe(pumping())).nothing();
    let pushing = Job::new("pushing", |mut cx| async move {
        cx.say("waited");
        cx.queue(says("later"));
        Ok(())
    });
    rig.step(Input::Probe(pushing)).nothing();
    rig.step(Input::Probe(says("waited too"))).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        [
            "say Ok(None)",
            "say waited",
            "say waited too",
            "say resumed"
        ]
    );
    // A job a job queues waits for the pump it asked for.
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["say later"]);
}

/// What the pump waits for is a round, so nothing replaces it.
#[test]
fn a_pump_runs_an_entry_whose_successor_arrives_meanwhile() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.step(Input::Probe(pumping())).nothing();
    rig.step(Input::Probe(holding())).nothing();
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    rig.tell(EventKind::UiaElementSelected, 2).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say resumed"]
    );
    assert_eq!(told(&rig), names(&rig, &[1]));
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(told(&rig), names(&rig, &[1, 2]));
}

/// What arrives while the inner pump runs waits for both jobs to go on.
#[test]
fn a_pump_inside_a_pump_leaves_the_outer_one_nothing_to_wait_for() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.step(Input::Probe(pumping())).nothing();
    rig.step(Input::Probe(pumping())).nothing();
    rig.step(Input::Probe(holding())).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    rig.step(Input::Probe(says("later"))).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say resumed", "say resumed", "say later"]
    );
}

#[test]
fn a_pump_inside_a_pump_resumes_first() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    for name in ["outer", "inner"] {
        rig.probe(move |mut cx| async move {
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            cx.say(name);
            Ok(())
        })
        .nothing();
    }
    rig.step(Input::Probe(says("last"))).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say last", "say inner", "say outer"]
    );
}

#[test]
fn a_pump_waits_for_the_requests_of_the_jobs_it_runs() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx| async move {
            cx.queue(holding());
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            cx.say("resumed");
            Ok(())
        }),
        ["ask 40 Activate"]
    );
    let dump = rig.reducer.dump();
    let front = dump.front().expect("a job runs");
    assert_eq!(front.job(), "holding");
    assert_eq!(front.at().file(), super::inputs::RIG_FILE, "{front:?}");
    let [paused] = dump.paused() else {
        panic!("one is paused");
    };
    assert_eq!(paused.job(), "probe");
    assert!(paused.at().file().ends_with("queue.rs"), "{paused:?}");
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say resumed"]
    );
}

/// A job that resumes from a pump and then asks waits on its own turn: at
/// its ask, for its own request, and no longer paused.
#[test]
fn a_job_that_asks_after_its_pump_waits_at_its_ask() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx| async move {
            cx.queue(holding());
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            ask(cx, APP, 2).await
        }),
        ["ask 40 Activate"]
    );
    let first = rig.last(APP);
    assert_eq!(rig.reducer.dump().awaited(), Some(first));
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    let second = rig.last(APP);
    assert_ne!(first, second);
    let dump = rig.reducer.dump();
    let front = dump.front().expect("a job runs");
    assert_eq!(front.job(), "probe");
    assert_eq!(
        front.at().file(),
        super::inputs::RIG_FILE,
        "it waits in `ask`: {front:?}"
    );
    assert_eq!(dump.paused(), []);
    assert_eq!(dump.awaited(), Some(second));
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.reducer.dump().front(), None);
}

#[test]
fn a_job_waiting_on_anything_but_its_context_is_ended() {
    let mut rig = Rig::new();
    rig.defects = vec![Defect::StrayWait];
    rig.probe(|_cx| async {
        std::future::pending::<()>().await;
        Ok(())
    })
    .nothing();
    assert_eq!(rig.step(Input::Probe(says("next"))), ["say next"]);
    assert_eq!(rig.defects, []);
}

#[test]
fn a_wake_waits_its_turn() {
    let mut rig = Rig::with(&[APP]);
    rig.does(|cx| {
        cx.queue_after(Duration::from_millis(10), probe::fired)
            .keep(|core, due| core.features.probe.keep_due(Some(due)));
    })
    .nothing();
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.pass(Duration::from_millis(20)).nothing();
    assert_eq!(rig.reducer.dump().waiting(), 1);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.woke(), [crate::probe::Woke::Fired]);
}

#[test]
fn a_dropped_time_wakes_nothing() {
    let mut rig = Rig::new();
    rig.does(|cx| {
        cx.queue_after(Duration::from_millis(10), probe::fired)
            .keep(|core, due| core.features.probe.keep_due(Some(due)));
    })
    .nothing();
    rig.change(|core| core.features.probe.keep_due(None))
        .nothing();
    rig.pass(Duration::from_millis(20)).nothing();
    assert_eq!(rig.woke(), []);
}
