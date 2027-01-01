//! What each piece of news of a child does in each state of its start, and
//! that news of a state it has left does nothing.

use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::PeerGeneration;

use crate::machinery::reducer::Leaving;
use crate::tests::effects::just_under;
use crate::tests::inputs::{activated, ask};
use crate::tests::rig::{Rig, run};
use crate::tests::{APP, INTEGRITY};
use crate::{Input, Integrity, Peer, Unopened};

/// A rig whose application's outpost has its program being opened, which the
/// test answers, and a request that waits for it.
#[track_caller]
fn opening() -> (Rig, PeerGeneration) {
    let mut rig = Rig::listening_with(&[]);
    rig.held_opens.insert(40);
    assert_eq!(rig.serve(APP), ["open 40"]);
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    let outpost = rig.generation(APP);
    (rig, outpost)
}

const fn opened(outpost: PeerGeneration) -> Input {
    Input::Opened(outpost, run(40), Integrity::Level(INTEGRITY))
}

/// A program opened late has its outpost launched, which has the whole time to
/// start from then.
#[test]
fn an_outpost_has_its_whole_time_to_start_from_its_programs_opening() {
    let (mut rig, outpost) = opening();
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    assert_eq!(rig.step(opened(outpost)), ["launch Outpost"]);
    // What waited has its own time, from when it was asked.
    let waited = rig.pass(just_under(HANDLING_DEADLINE));
    assert_eq!(waited, ["say NotResponding"]);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    assert_eq!(rig.generation(APP), outpost);
}

/// A program not opened in time is given up with what waited, and its opening
/// then launches nothing.
#[test]
fn a_program_not_opened_in_time_is_given_up() {
    let (mut rig, outpost) = opening();
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    let given_up = ["say ReaderEnded", "open 40"];
    assert_eq!(rig.pass(Duration::from_micros(1)), given_up);
    rig.step(opened(outpost)).nothing();
    rig.step(Input::Unopened(outpost, Unopened::Gone)).nothing();
    assert_ne!(rig.generation(APP), outpost);
    assert_eq!(rig.decided(), ["ended 40.1"]);
}

/// A program that cannot be opened is gone: what waited is answered as of one
/// not there, and nothing runs again.
#[test]
fn what_waited_for_a_program_not_opened_is_answered_not_there() {
    let (mut rig, outpost) = opening();
    let unopened = || Input::Unopened(outpost, Unopened::Gone);
    assert_eq!(rig.step(unopened()), ["say NotThere"]);
    rig.step(unopened()).nothing();
    rig.pass(Duration::from_mins(1)).nothing();
    assert!(!rig.reducer.core().peers().wants(APP.peer()));
    assert_eq!(rig.decided(), ["not opened 40.1 Gone"]);
}

/// An opening told again once the outpost is launched, runs or is up changes
/// nothing.
#[test]
fn an_opening_told_again_changes_nothing() {
    let (mut rig, outpost) = opening();
    let again = |rig: &mut Rig| {
        rig.step(opened(outpost)).nothing();
        rig.step(Input::Unopened(outpost, Unopened::Gone)).nothing();
        assert_eq!(rig.generation(APP), outpost);
    };
    assert_eq!(rig.step(opened(outpost)), ["launch Outpost"]);
    again(&mut rig);
    rig.silent.insert(outpost);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    again(&mut rig);
    let there = crate::tests::inputs::vitals(0);
    assert_eq!(rig.answer(APP, there), ["ask 40 Activate"]);
    again(&mut rig);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

/// A child ended before it is up ends what waited for it, in each state of its
/// start: as of a program not there when its program exits, and as of a reader
/// that ended when its pipe does. Only one whose process runs has a pipe to
/// close, and a program's exit runs nothing again.
#[test]
fn a_child_ended_in_each_state_of_its_start_ends_what_waited() {
    let exits = || Input::ProgramExited(run(40));
    for launched in [false, true] {
        let (mut rig, outpost) = opening();
        if launched {
            assert_eq!(rig.step(opened(outpost)), ["launch Outpost"]);
        }
        let did = rig.step(exits());
        assert_eq!(did, ["exited Listener 40", "say NotThere"], "{launched}");
        assert_eq!(rig.decided(), ["ended 40.1"], "{launched}");
        rig.step(opened(outpost)).nothing();
        rig.pass(Duration::from_mins(1)).nothing();
    }
    for exited in [false, true] {
        let (mut rig, outpost) = opening();
        assert_eq!(rig.step(opened(outpost)), ["launch Outpost"]);
        rig.silent.insert(outpost);
        assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
        let (input, did): (_, &[&str]) = if exited {
            let did = &["exited Listener 40", "close gone", "say NotThere"];
            (exits(), did)
        } else {
            (
                Input::PipeEnded(outpost),
                &["close gone", "say ReaderEnded"],
            )
        };
        assert_eq!(rig.step(input), did, "{exited}");
        let again: &[&str] = if exited { &[] } else { &["open 40"] };
        assert_eq!(rig.pass(Duration::ZERO), again, "{exited}");
        let logged = ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"];
        assert_eq!(rig.decided(), logged, "{exited}");
        assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"], "{exited}");
    }
}

/// A Core that quits ends the child whose program is being opened and the one
/// whose process runs, and leaves the one being launched.
#[test]
fn a_quit_ends_each_child_but_one_being_launched() {
    for (stage, closed, ended) in [
        ("opening", false, true),
        ("launching", false, false),
        ("running", true, true),
    ] {
        let (mut rig, outpost) = opening();
        if stage != "opening" {
            assert_eq!(rig.step(opened(outpost)), ["launch Outpost"]);
        }
        if stage == "running" {
            rig.silent.insert(outpost);
            assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
        }
        rig.lingering.insert(rig.generation(Peer::Listener));
        rig.lingering.insert(outpost);
        let did = [
            &["close gone"][..],
            if closed { &["close gone"] } else { &[] },
            if ended { &["say ReaderEnded"] } else { &[] },
            &["stop all speech", "exit with the exit sound"],
        ];
        let quit = Input::Quit(Leaving::Quit);
        assert_eq!(rig.step(quit), did.concat(), "{stage}");
        let logged: &[&str] = if ended { &["ended 40.1"] } else { &[] };
        let logged = [&["ended Listener.1"], logged].concat();
        assert_eq!(rig.decided(), logged, "{stage}");
    }
}
