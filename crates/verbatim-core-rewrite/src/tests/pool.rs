//! The outposts Core keeps ready with no program, and Core's readiness
//! (`docs/design/protocol.md`, change 2).

use std::time::Duration;

use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::{PeerGeneration, fixtures};

use super::{APP, Rig, ask};
use crate::{AppOutpost, Input, Peer};

/// The pool's outposts that are up, oldest first.
fn pooled(rig: &Rig) -> Vec<PeerGeneration> {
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
        let run = AppOutpost::of(super::run(pid));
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
    rig.pass(super::just_under(Duration::from_secs(1)))
        .nothing();
    assert_eq!(rig.pass(Duration::from_micros(1)), ["launch Outpost"]);
    assert_eq!(rig.reducer.pool(), (2, 2));
    assert_eq!(
        rig.decided(),
        [
            "Ended(UnassignedOutpost, PeerGeneration(RequestNumber(5)))",
            "Exited(PeerGeneration(RequestNumber(5)), Deliberate(PipeClosed))",
            "Ended(UnassignedOutpost, PeerGeneration(RequestNumber(6)))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
        ]
    );
}

/// No outpost of the pool runs while Verbatim's own outpost is not up.
#[test]
fn the_pool_waits_for_verbatims_own_outpost() {
    let mut rig = Rig::new();
    assert_eq!(rig.reducer.pool(), (0, 0));
    rig.listening();
    rig.up(APP);
    rig.pass(Duration::from_mins(1)).nothing();
    assert_eq!(rig.reducer.pool(), (0, 0));
}

/// Core says it is ready once, at the step that makes the last of its five
/// facts hold: its keyboard hook installed, its listener's desktop
/// registration made, its first focus committed, its own outpost and two of the pool up.
#[test]
fn core_says_it_is_ready_once_when_its_five_facts_hold() {
    let mut rig = Rig::pooled();
    rig.listening();
    assert_eq!(rig.step(Input::Hooked), ["work FocusWindow(Focus)"]);
    super::startup::finds_none(&mut rig);
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    assert_eq!(rig.change(commit), ["ready"]);
    rig.change(commit).nothing();
    rig.step(Input::Hooked).nothing();
}

/// None of the facts alone, nor all but the hook's, makes it ready.
#[test]
fn core_is_not_ready_while_any_fact_is_missing() {
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    // Its own outpost is not up, so neither is the pool.
    let mut rig = Rig::listening_with(&[]);
    rig.step(Input::Hooked).nothing();
    rig.change(commit).nothing();
    // The hook is not installed.
    let mut rig = Rig::pooled();
    rig.listening();
    rig.change(commit).nothing();
    // No listener has answered its registration.
    let mut rig = Rig::pooled();
    rig.step(Input::Hooked).nothing();
    rig.change(commit).nothing();
    let ready = ["work FocusWindow(Focus)", "ready"];
    assert_eq!(rig.ready(Peer::Listener), ready);
    // Its listener is up, but has yet to answer its registration.
    let mut rig = Rig::pooled();
    rig.step(Input::Hooked).nothing();
    rig.change(commit).nothing();
    assert_eq!(super::peers::starts(&mut rig), super::peers::opening());
    let ready = ["work FocusWindow(Focus)", "ready"];
    assert_eq!(rig.answer(Peer::Listener, super::registered()), ready);
}

/// With every other fact true, Core is not ready while fewer than two
/// outposts of the pool are up, and is once the second is.
#[test]
fn core_is_not_ready_while_the_pool_has_fewer_than_two_up() {
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    let mut rig = Rig::pooled();
    let ends = pooled(&rig)[0];
    rig.lingering.insert(ends);
    assert_eq!(rig.step(Input::PipeEnded(ends)), ["close unassigned"]);
    assert_eq!(rig.reducer.pool(), (2, 1));
    rig.listening();
    rig.step(Input::Hooked).nothing();
    rig.change(commit).nothing();
    let exited = Input::Exited(ends, ChildEnd::Deliberate(ReaderEnd::PipeClosed));
    let ready = ["launch Outpost", "work FocusWindow(Focus)", "ready"];
    assert_eq!(rig.step(exited), ready);
    assert_eq!(
        rig.decided(),
        [
            "Ended(UnassignedOutpost, PeerGeneration(RequestNumber(5)))",
            "Exited(PeerGeneration(RequestNumber(5)), Deliberate(PipeClosed))"
        ]
    );
}

/// A `Ping` asked of an outpost of the pool and still unanswered when the
/// outpost is given its program is answered after its `Assign`, and Core
/// takes the answer as the assigned outpost's: the outpost is heard, and
/// what waited is asked of it (`docs/design/protocol.md`, change 3).
#[test]
fn a_ping_unanswered_at_assign_is_taken_after_it() {
    let mut rig = Rig::pooled();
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
    let answer = super::reply(oldest, &rig, ping.1, super::vitals(false, 0));
    rig.sending(oldest, answer);
    rig.done().nothing();
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.defects.is_empty(), "{:?}", rig.defects);
    assert_eq!(rig.answer(APP, super::activated()), ["say Ok(None)"]);
}
