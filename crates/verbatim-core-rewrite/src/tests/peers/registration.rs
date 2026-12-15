//! The listener's registration, its watches, and the programs told of at its
//! start.

use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::batch::{Malformed, Missing, Results, StepOutcome};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::{FromListener, Outcome, PeerGeneration, ProcessKey};

use super::{opening, starts};
use crate::machinery::tickets::after;
use crate::tests::APP;
use crate::tests::effects::{Reply, just_under};
use crate::tests::inputs::{activated, ask, registered, vitals};
use crate::tests::rig::Rig;
use crate::{Decision, Input, Peer};

const RESTARTS: [&str; 2] = ["close gone", "launch Listener"];

#[test]
fn each_listener_is_asked_its_registration_once() {
    let mut rig = Rig::new();
    assert_eq!(starts(&mut rig), opening());
    let deadline = Some(after(rig.now, HANDLING_DEADLINE));
    assert_eq!(rig.deadlines.last(), Some(&deadline));
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening());
    rig.answer(Peer::Listener, registered()).nothing();
    rig.pass(Duration::from_mins(1)).nothing();
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

/// What the reducer logs as it ends the listener `listener` to run it again:
/// first that its answer was `malformed`, when it was.
fn run_again(listener: PeerGeneration, malformed: bool) -> Vec<Decision> {
    let logged = Decision::Malformed(listener, Some(Malformed::Kind));
    let ended = [
        Decision::Ended(Peer::Listener, listener),
        Decision::Exited(listener, ChildEnd::Deliberate(ReaderEnd::PipeClosed)),
    ];
    malformed
        .then_some(logged)
        .into_iter()
        .chain(ended)
        .collect()
}

/// Each way that a request ends without a result.
fn endings() -> [Outcome<Results>; 4] {
    [
        Outcome::NotThere,
        Outcome::NotResponding,
        Outcome::Refused,
        Outcome::Ended,
    ]
}

/// A listener that does not answer its first `Barrier` `Idle` is ended,
/// as one whose desktop registration failed is: nothing is heard without
/// it (`docs/design/protocol.md`, change 4).
#[test]
fn a_listener_whose_registration_is_not_answered_is_run_again_once() {
    let missing = vec![StepOutcome::NotThere(Missing::Object)];
    let wrong = [Vec::new(), missing].map(crate::tests::inputs::answered);
    let wrong = wrong.into_iter().chain([activated()]).map(Reply::from);
    let wrong = wrong.chain([vitals(false, 0)]);
    let answers = endings()
        .into_iter()
        .map(Reply::from)
        .chain(wrong)
        .map(Some);
    for outcome in answers.chain([None]) {
        let label = format!("{outcome:?}");
        let mut rig = Rig::new();
        assert_eq!(starts(&mut rig), opening(), "{label}");
        let listener = rig.generation(Peer::Listener);
        let wrong = matches!(
            outcome,
            Some(Reply::Steps(Outcome::Result(_)) | Reply::Pong(_))
        );
        let ended = match outcome {
            Some(outcome) => rig.answer(Peer::Listener, outcome),
            None => rig.pass(just_under(HANDLING_DEADLINE)),
        };
        let passed = ended.and(rig.pass(Duration::from_micros(1)));
        assert_eq!(
            rig.decided(),
            crate::tests::effects::lines(&run_again(listener, wrong)),
            "{label}"
        );
        assert_eq!(passed, RESTARTS, "{label}");
        assert_eq!(starts(&mut rig), opening(), "{label}");
        rig.answer(Peer::Listener, registered()).nothing();
        rig.pass(Duration::from_mins(1)).nothing();
    }
}

#[test]
fn a_registration_answered_just_in_time_ends_nothing() {
    let mut rig = Rig::new();
    assert_eq!(starts(&mut rig), opening());
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    rig.answer(Peer::Listener, registered()).nothing();
    rig.pass(HANDLING_DEADLINE).nothing();
}

/// The listener tells of it, before its first event, and Core has it
/// watch it.
#[track_caller]
fn tells_of(rig: &mut Rig, pid: u32) {
    let item = FromListener::Process(ProcessKey::Run(crate::tests::rig::run(pid)));
    assert_eq!(rig.tells(item), [format!("watch {pid} created 1")]);
}

/// A run is watched once, by Core's shell, whatever listener told of it:
/// a new listener is asked no watch, and a run's exit is stepped as it
/// comes (`docs/design/protocol.md`, change 4).
#[test]
fn a_new_listener_is_asked_no_watch_of_the_programs_core_holds() {
    let mut rig = Rig::new();
    let exits = |rig: &mut Rig, pid| {
        let exited = rig.step(Input::ProgramExited(crate::tests::rig::run(pid)));
        assert_eq!(exited, [format!("exited Listener {pid}")]);
    };
    rig.listening();
    tells_of(&mut rig, 60);
    tells_of(&mut rig, 70);
    exits(&mut rig, 60);
    let first_listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(first_listener)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening());
    exits(&mut rig, 70);
    assert_eq!(
        rig.read(|core| core.applications.records()),
        ["7 created 1"]
    );
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    assert_eq!(
        rig.decided(),
        crate::tests::effects::lines(&[
            Decision::Ended(Peer::Listener, first_listener),
            Decision::Exited(first_listener, closed),
        ])
    );
}

/// A program told of just before its listener ends, whose record is made
/// in turn behind a job that waits, is watched as the record is made,
/// whatever listener runs then.
#[test]
fn a_program_told_of_as_its_listener_ends_is_watched_as_its_record_is_made() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let item = FromListener::Process(ProcessKey::Run(crate::tests::rig::run(60)));
    rig.tells(item).nothing();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "watch 60 created 1"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening());
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

/// The listener's message that is no answer is taken while its child
/// starts, before its first `Ping`'s answer, and counted
/// (`docs/design/protocol.md`, sequence 14).
#[test]
fn a_starting_listeners_process_is_taken_and_counted() {
    let mut rig = Rig::new();
    let listener = rig.generation(Peer::Listener);
    rig.silent.insert(listener);
    assert_eq!(rig.ready(Peer::Listener), ["ask Listener Ping"]);
    let told = FromListener::Process(ProcessKey::Run(crate::tests::rig::run(60)));
    assert_eq!(rig.tells(told), ["watch 60 created 1"]);
    rig.answer(Peer::Listener, vitals(false, 0)).nothing();
    let held = &rig.peers[&listener].held;
    let second = verbatim_protocol::peer::Position(std::num::NonZeroU64::new(2).expect("2"));
    assert_eq!(
        held.handled,
        verbatim_protocol::peer::Handled::Through(second)
    );
}
