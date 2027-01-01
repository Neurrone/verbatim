//! A job's timed wait, its clock, and the direct jobs.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use verbatim_model::KeySeq;
use verbatim_protocol::peer::EventKind;

use super::APP;
use super::drain::win;
use super::inputs::{activated, ask, says, unheld};
use super::msaa::client;
use super::rig::Rig;
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::jobs::tickets::after;
use crate::probe::Job;
use crate::{Cx, Drain, Input, Pressed, Wake};

/// The sleep of the tests, as NVDA's caret wait sleeps.
const SLEEP: Duration = Duration::from_millis(10);

/// One microsecond, the clock's step.
const TICK: Duration = Duration::from_micros(1);

/// The last time before [`SLEEP`] is due.
const BEFORE: Duration = Duration::from_micros(9_999);

/// Sleeps, then says "woke".
async fn sleeps(mut cx: Cx) -> Result<(), crate::GaveUp> {
    cx.sleep(SLEEP).await;
    cx.say("woke");
    Ok(())
}

/// A probe that waits for an answer of the application's.
fn holding() -> Job {
    Job::new("holding", |cx| ask(cx, APP, 1))
}

#[test]
fn a_sleeping_job_keeps_the_front_until_its_time() {
    let mut rig = Rig::new();
    rig.probe(sleeps).nothing();
    rig.step(Input::Probe(says("waiting"))).nothing();
    assert_eq!(rig.reducer.dump().waiting(), 1);
    rig.pass(BEFORE).nothing();
    assert_eq!(rig.pass(TICK), ["say woke", "say waiting"]);
}

#[test]
fn a_command_that_joins_during_a_sleep_runs_after_it() {
    let mut rig = Rig::new();
    rig.probe(sleeps).nothing();
    unheld(&mut rig, says("command")).nothing();
    assert_eq!(rig.pass(SLEEP), ["say woke", "say command"]);
}

/// The reducer takes an event's arrival while a job sleeps, so it waits in
/// the queue, where it runs once the sleep ends.
#[test]
fn the_reducer_takes_inputs_while_a_job_sleeps() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.probe(sleeps).nothing();
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    assert_eq!(rig.reducer.dump().waiting(), 1);
    assert_eq!(rig.pass(SLEEP), ["say woke"]);
    // It asked for a pump as it joined, timed from the round's end.
    assert_eq!(rig.reducer.core().features.probe.told().len(), 0);
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(rig.reducer.core().features.probe.told().len(), 1);
}

/// A job that ends while its sleep is begun lets its timer go, and nothing
/// wakes Core for it.
#[test]
fn a_sleeping_job_dropped_drops_its_timer() {
    let mut rig = Rig::new();
    rig.probe(|mut cx: Cx| async move {
        let mut sleep = pin!(cx.sleep(SLEEP));
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(sleep.as_mut().poll(&mut context), Poll::Pending);
        Ok(())
    })
    .nothing();
    let sleeps = rig
        .reducer
        .next_due()
        .map(|wake| !matches!(wake, Wake::Timer(_)));
    assert_ne!(sleeps, Some(true), "the sleep's timer was let go");
    rig.pass(SLEEP).nothing();
}

/// What the shell asked to be reminded of comes once, at the time it last asked for.
#[test]
fn the_shell_is_reminded_once_at_the_time_it_last_asked_for() {
    let mut rig = Rig::new();
    for _ in 0..2 {
        rig.step(Input::Remind(SLEEP)).nothing();
        rig.pass(BEFORE).nothing();
    }
    assert_eq!(rig.pass(TICK), ["reminded"]);
    rig.pass(SLEEP).nothing();
}

/// The job's clock is the stamp of the step that resumed it, the same
/// however often it is read in one turn.
#[test]
fn a_jobs_clock_is_its_resuming_steps_stamp() {
    let mut rig = Rig::new();
    let began = rig.now;
    rig.probe(move |mut cx: Cx| async move {
        assert_eq!(cx.now(), began);
        cx.sleep(Duration::from_millis(3)).await;
        let woke = cx.now();
        assert_eq!(cx.now(), woke);
        cx.say(format!("{}", woke.since(began).expect("in order")));
        Ok(())
    })
    .nothing();
    assert_eq!(rig.pass(Duration::from_millis(3)), ["say 3000"]);
}

/// A direct job due while no job runs runs at its time, ahead of an entry
/// that joined in the same step, and is told as a start of its own.
#[test]
fn a_direct_job_runs_ahead_of_the_waiting_entries() {
    let mut rig = Rig::new();
    rig.does(|cx| cx.run_ahead_after(SLEEP, || says("direct")))
        .nothing();
    rig.pass(BEFORE).nothing();
    rig.starts();
    rig.now = after(rig.now, TICK);
    assert_eq!(
        rig.step(Input::Probe(says("waiting"))),
        ["say direct", "say waiting"]
    );
    assert_eq!(
        rig.starts(),
        ["direct, no event, nowhere", "waiting, no event, nowhere"]
    );
}

/// A direct job due while a job runs waits for it, then runs ahead of the
/// entries that joined before its time came.
#[test]
fn a_direct_job_due_while_a_job_runs_goes_next() {
    let mut rig = Rig::with(&[APP]);
    rig.does(|cx| cx.run_ahead_after(SLEEP, || says("direct")))
        .nothing();
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.step(Input::Probe(says("waiting"))).nothing();
    rig.pass(SLEEP).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say direct", "say waiting"]
    );
}

/// It runs ahead of what a paused job waits for too, and of that job.
#[test]
fn a_direct_job_runs_ahead_of_what_a_paused_job_waits_for() {
    let mut rig = Rig::with(&[APP]);
    rig.does(|cx| cx.run_ahead_after(SLEEP, || says("direct")))
        .nothing();
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    let pauses = Job::new("pauses", |mut cx| async move {
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        cx.say("resumed");
        Ok(())
    });
    rig.step(Input::Probe(pauses)).nothing();
    rig.step(Input::Probe(holding())).nothing();
    rig.step(Input::Probe(says("waited"))).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    rig.pass(SLEEP).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say direct", "say waited", "say resumed"]
    );
}

/// A pump that has events to sort and a direct job run in the order the one was
/// asked for and the other's time came.
#[test]
fn a_pump_and_a_direct_job_run_in_the_order_they_were_asked() {
    for pump_first in [false, true] {
        let mut rig = Rig::listening_with(&[APP]);
        rig.does(|cx| cx.run_ahead_after(SLEEP, || says("direct")))
            .nothing();
        assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
        let focus = || win(EventKind::MsaaFocus, client(0));
        if pump_first {
            rig.heard(focus()).nothing();
        }
        rig.pass(SLEEP).nothing();
        if !pump_first {
            rig.heard(focus()).nothing();
        }
        rig.starts();
        let answered = rig.answer(APP, activated());
        let lines = answered.lines.clone();
        assert_eq!(answered, lines);
        let first = rig.starts().into_iter().next();
        let direct = first.is_some_and(|first| first.starts_with("direct"));
        assert_eq!(direct, !pump_first);
    }
}

/// Its speech belongs to the newest key as it starts, not as its time came.
#[test]
fn a_direct_job_starts_with_the_newest_key() {
    let mut rig = Rig::with(&[APP]);
    rig.does(|cx| cx.run_ahead_after(SLEEP, || says("direct")))
        .nothing();
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    rig.pass(SLEEP).nothing();
    let silent = Job::new("command", |_cx| async { Ok(()) });
    unheld(&mut rig, silent).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)", "say direct"]);
    let newest = rig.reducer.core().queue.newest_key();
    assert_ne!(newest, KeySeq::NONE_YET);
    assert_eq!(rig.latest_key, newest);
}

/// What the world-change check finds of a job that reads a fact, sleeps
/// and then acts.
#[cfg(feature = "sim")]
mod judged {
    use verbatim_protocol::peer::EventKind;

    use super::{Rig, SLEEP};
    use crate::machinery::jobs::tickets::after;
    use crate::{Core, Cx, Decision, Defect, Effect, GaveUp, Input, Tell};

    fn told(core: &Core) -> usize {
        core.features.probe.told().len()
    }

    /// How many reads the check finds carried across the sleep of the job
    /// `script`, which acts once it wakes.
    fn carried<F: Future<Output = Result<(), GaveUp>> + 'static>(
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) -> usize {
        let mut rig = Rig::new();
        rig.probe(script).nothing();
        rig.now = after(rig.now, SLEEP);
        let effects = rig
            .reducer
            .step(Input::Time, rig.now)
            .into_effects()
            .into_iter();
        effects
            .filter(|effect| {
                matches!(
                    effect,
                    Effect::Tell(Tell::Decided(
                        _,
                        Decision::Defect(Defect::Carried(_, Some(_)))
                    ))
                )
            })
            .count()
    }

    /// What the job changed itself before its sleep is no change across it.
    #[test]
    fn a_read_the_job_itself_changed_is_not_carried() {
        let found = carried(|mut cx| async move {
            let _ = cx.read(told);
            cx.change(|core| {
                core.features
                    .probe
                    .tell(EventKind::UiaElementSelected, None);
            });
            cx.sleep(SLEEP).await;
            cx.say("woke");
            Ok(())
        });
        assert_eq!(found, 0);
    }

    /// The step that ends the sleep changes the time read before it.
    #[test]
    fn a_read_changed_during_a_sleep_is_carried() {
        let found = carried(|mut cx| async move {
            let _ = cx.read(Core::now);
            cx.sleep(SLEEP).await;
            cx.say("woke");
            Ok(())
        });
        assert_eq!(found, 1);
    }
}
