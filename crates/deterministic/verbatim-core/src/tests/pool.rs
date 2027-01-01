//! The outposts Core keeps ready with no program, and Core's readiness.

use std::time::Duration;

use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};

use super::inputs::ask;
use super::rig::Rig;
use super::{APP, OWN};
use crate::{AppOutpost, Input, Peer, Posted};

/// The pool's outposts that are up, oldest first.
pub(super) fn pooled(rig: &Rig) -> Vec<PeerGeneration> {
    let pooled = rig.pooled.iter().copied();
    pooled
        .filter(|generation| rig.reducer.pooled(*generation))
        .collect()
}

/// A program opened is given the oldest outpost of the pool that is up, in
/// one step: it is written its program and then what waited for it, and the
/// pool launches its replacement.
#[test]
fn an_opened_program_takes_the_oldest_unassigned_outpost_and_the_pool_refills() {
    let mut rig = Rig::pooled();
    let oldest = pooled(&rig)[0];
    let taken = ["open 40", "assign 40", "ask 40 Activate", "launch Outpost"];
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), taken);
    assert_eq!(rig.generation(APP), oldest);
    assert_eq!(rig.reducer.pool(), (2, 2));
}

/// With no outpost of the pool up, a program's outpost is launched for it,
/// assigned as it runs.
#[test]
fn a_program_opened_while_the_pool_starts_is_launched_its_own() {
    let mut rig = Rig::pooled();
    rig.hold_pool = true;
    for pid in [50, 60] {
        let run = AppOutpost::of(super::rig::run(pid));
        rig.up(run);
    }
    assert_eq!(rig.reducer.pool(), (2, 0));
    assert_eq!(
        rig.probe(|cx| ask(cx, APP, 1)),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
}

/// An outpost of the pool that ends before it is taken is counted until its
/// exit, and then replaced after the pool's backoff: at its exit for the
/// first failure, a second later for the next.
#[test]
fn an_unassigned_outpost_that_ends_is_replaced_after_its_exit_and_the_backoff() {
    let mut rig = Rig::pooled();
    let ends = pooled(&rig)[0];
    rig.lingering.insert(ends);
    assert_eq!(rig.step(Input::PipeEnded(ends)), ["close unassigned"]);
    assert_eq!(rig.reducer.pool(), (2, 1));
    // The first failure's replacement waits nothing.
    let exited = Input::Exited(ends, ChildEnd::Deliberate(ReaderEnd::PipeClosed));
    assert_eq!(rig.step(exited), ["launch Outpost"]);
    assert_eq!(rig.reducer.pool(), (2, 2));
    let again = pooled(&rig)[0];
    assert_eq!(rig.step(Input::PipeEnded(again)), ["close unassigned"]);
    rig.pass(super::effects::just_under(Duration::from_secs(1)))
        .nothing();
    assert_eq!(rig.pass(Duration::from_micros(1)), ["launch Outpost"]);
    assert_eq!(rig.reducer.pool(), (2, 2));
    assert_eq!(
        rig.decided(),
        [
            "ended UnassignedOutpost.1",
            "exited UnassignedOutpost.1 Deliberate(PipeClosed)",
            "ended UnassignedOutpost.2",
            "exited UnassignedOutpost.2 Deliberate(PipeClosed)"
        ]
    );
}

/// Once Core has run for longer than a failure is counted for, an outpost of the
/// pool that fails again and again waits longer each time, whether its pipe ends or
/// its launch fails.
#[test]
fn an_unassigned_outpost_that_keeps_failing_waits_longer_each_time_however_old_core_is() {
    let pipe_ends = |rig: &mut Rig| {
        let newest = pooled(rig).pop().expect("one is up");
        rig.step(Input::PipeEnded(newest))
    };
    let ended = |number| {
        [
            format!("ended UnassignedOutpost.{number}"),
            format!("exited UnassignedOutpost.{number} Deliberate(PipeClosed)"),
        ]
    };
    for launch_fails in [false, true] {
        let mut rig = Rig::pooled();
        rig.listening();
        rig.pass(Duration::from_mins(1)).nothing();
        rig.hold_pool = launch_fails;
        // The first failure's replacement waits nothing.
        assert_eq!(pipe_ends(&mut rig), ["close unassigned", "launch Outpost"]);
        assert_eq!(rig.decided(), ended(2));
        for (number, wait) in [(3, 1), (4, 2), (5, 4)] {
            if launch_fails {
                let (&launched, _) = rig.launches.last_key_value().expect("one is launched");
                rig.launch_failed(launched).nothing();
                assert_eq!(rig.decided(), ended(number)[..1]);
            } else {
                assert_eq!(pipe_ends(&mut rig), ["close unassigned"]);
                assert_eq!(rig.decided(), ended(number));
            }
            rig.pass(super::effects::just_under(Duration::from_secs(wait)))
                .nothing();
            assert_eq!(rig.pass(Duration::from_micros(1)), ["launch Outpost"]);
        }
    }
}

/// Core says it is ready once, at the step that makes the last of its facts
/// hold: a synthesizer running, its keyboard hook installed, its listener's desktop
/// registration made, its first focus committed, its own outpost and two of the pool up.
#[test]
fn core_says_it_is_ready_once_when_its_facts_hold() {
    let mut rig = Rig::pooled();
    rig.listening();
    assert_eq!(
        rig.step(Input::Posted(Posted::Hooked)),
        ["work FocusWindow(Focus)"]
    );
    super::startup::finds_none(&mut rig);
    assert_eq!(rig.commits_window(), ["ready"]);
    rig.commits_window().nothing();
    rig.step(Input::Posted(Posted::Hooked)).nothing();
}

/// None of the facts alone, nor all but the hook's, makes it ready.
/// A committed focus leaves the startup none to read.
#[test]
fn core_is_not_ready_while_any_fact_is_missing() {
    // Its own outpost is not up, so neither is the pool.
    let mut rig = Rig::listening_with(&[]);
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    rig.commits_window().nothing();
    // Its own outpost has ended, with the pool's two still up.
    let mut rig = Rig::pooled();
    rig.listening();
    let own = rig.generation(Peer::Outpost(OWN));
    rig.lingering.insert(own);
    assert_eq!(rig.step(Input::PipeEnded(own)), ["close gone"]);
    assert_eq!(rig.reducer.pool(), (2, 2));
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    rig.commits_window().nothing();
    assert_eq!(rig.decided(), ["ended 7.1"]);
    // The hook is not installed.
    let mut rig = Rig::pooled();
    rig.listening();
    rig.commits_window().nothing();
    // No listener has answered its registration.
    let mut rig = Rig::pooled();
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    rig.commits_window().nothing();
    assert_eq!(rig.ready(Peer::Listener), ["ready"]);
    // Its listener is up, but has yet to answer its registration.
    let mut rig = Rig::pooled();
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    rig.commits_window().nothing();
    assert_eq!(super::peers::starts(&mut rig), super::peers::opening());
    assert_eq!(
        rig.answer(Peer::Listener, super::inputs::registered()),
        ["ready"]
    );
}

/// With every other fact true, Core is not ready while fewer than two
/// outposts of the pool are up, and is once the second is.
#[test]
fn core_is_not_ready_while_the_pool_has_fewer_than_two_up() {
    let mut rig = Rig::pooled();
    let ends = pooled(&rig)[0];
    rig.lingering.insert(ends);
    assert_eq!(rig.step(Input::PipeEnded(ends)), ["close unassigned"]);
    assert_eq!(rig.reducer.pool(), (2, 1));
    rig.listening();
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    rig.commits_window().nothing();
    let exited = Input::Exited(ends, ChildEnd::Deliberate(ReaderEnd::PipeClosed));
    let ready = ["launch Outpost", "ready"];
    assert_eq!(rig.step(exited), ready);
    assert_eq!(
        rig.decided(),
        [
            "ended UnassignedOutpost.1",
            "exited UnassignedOutpost.1 Deliberate(PipeClosed)"
        ]
    );
}

/// A `Ping` asked of an outpost of the pool and still unanswered when the
/// outpost is given its program is answered after its `Assign`, and Core
/// takes the answer as the assigned outpost's: the outpost is heard, and
/// what waited is asked of it.
#[test]
fn a_ping_unanswered_at_assign_is_taken_after_it() {
    let mut rig = Rig::pooled();
    rig.knows(APP);
    let oldest = pooled(&rig)[0];
    rig.silent.insert(oldest);
    let pinged = rig.pass(crate::machinery::reducer::SILENT_FOR);
    assert_eq!(pinged, ["ask unassigned Ping"]);
    let ping = rig.asked.last().copied().expect("a ping");
    assert_eq!(ping.0, oldest);
    let taken = ["open 40", "assign 40", "ask 40 Activate", "launch Outpost"];
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), taken);
    assert_eq!(rig.generation(APP), oldest);
    // Written before its `Assign`, read after it: neither malformed nor
    // late.
    assert_eq!(rig.decided(), [""; 0]);
    let answer = super::effects::reply(oldest, &rig, ping.1, super::inputs::vitals(0));
    rig.sending(oldest, answer);
    rig.done().nothing();
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.defects.is_empty(), "{:?}", rig.defects);
    assert_eq!(
        rig.answer(APP, super::inputs::activated()),
        ["say Ok(None)"]
    );
}
