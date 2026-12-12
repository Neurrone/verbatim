//! Programs keyed by their run (`docs/design/protocol.md`, change 19): what
//! a reused process id does to Core's records, its outposts and the names a
//! focus is committed under. Each was first run against the pid-keyed code,
//! where it failed.

use std::time::Duration;

use verbatim_model::{Pid, TypingEcho};
use verbatim_protocol::peer::{
    FromListener, NodeWindow, ProcessKey, ProcessRun, ServedBy, fixtures,
};

use super::peers::{opening, starts};
use super::settings::{NOTEPAD, commit, committed, with_programs, words};
use super::{APP, Rig, ask};
use crate::{AppOutpost, Input, Peer};

/// Process 40's run created at `created`.
fn run(created: u64) -> ProcessRun {
    ProcessRun {
        created,
        ..super::run(40)
    }
}

/// The listener tells of process 40's run `created`, and Core has it
/// watched, whoever listens.
#[track_caller]
fn told_run(rig: &mut Rig, created: u64) {
    let item = FromListener::Process(ProcessKey::Run(run(created)));
    assert_eq!(rig.tells(item), [format!("watch 40 created {created}")]);
}

fn records(rig: &mut Rig) -> Vec<String> {
    rig.read(|core| core.applications.records())
}

/// A job's request about run 1 after it exited, and its id went to run 2,
/// is asked of run 1's outpost, never of run 2's (sequence 18). The old code
/// asked the outpost of the id, run 2's.
#[test]
fn a_job_about_a_run_whose_id_was_reused_asks_no_outpost_of_the_new_run() {
    let mut rig = Rig::listening_with(&[]);
    told_run(&mut rig, 2);
    rig.up(AppOutpost::of(run(2)));
    // The job names run 1, by the key its input carried.
    assert_eq!(
        rig.probe(|cx| ask(cx, APP, 1)),
        ["open 40", "launch Outpost"]
    );
}

/// A listener restarts while run 1 exits and its id goes to run 2: the new
/// listener tells of run 2 before or after its watch tells run 1's exit,
/// and in either order Core holds run 2's record alone (sequence 16).
#[test]
fn a_listeners_restart_across_a_reuse_ends_the_old_runs_record_and_keeps_the_new_one() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "Ended(Listener, PeerGeneration(RequestNumber(2)))",
            "Exited(PeerGeneration(RequestNumber(2)), Deliberate(PipeClosed))",
        ] as &[&str],
        &[
            "Ended(Listener, PeerGeneration(RequestNumber(2)))",
            "Exited(PeerGeneration(RequestNumber(2)), Deliberate(PipeClosed))",
        ] as &[&str],
    ]
    .into_iter();
    for exited_first in [true, false] {
        let mut rig = Rig::listening_with(&[]);
        told_run(&mut rig, 1);
        assert_eq!(
            rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
            ["close gone"]
        );
        assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
        assert_eq!(starts(&mut rig), opening());
        // The new listener, launched though still starting, is told.
        let exits = |rig: &mut Rig| {
            let exited = rig.step(Input::ProgramExited(run(1)));
            assert_eq!(exited, ["exited Listener 40"]);
        };
        if exited_first {
            exits(&mut rig);
        }
        told_run(&mut rig, 2);
        if !exited_first {
            exits(&mut rig);
        }
        assert_eq!(
            records(&mut rig),
            ["7 created 1", "40 created 2"],
            "{exited_first}"
        );
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// A run's exit is told to no listener whose pipe is not open: not to one
/// ending, nor while the next one's launch is pending.
#[test]
fn a_runs_exit_is_told_to_no_listener_whose_pipe_is_not_open() {
    let mut rig = Rig::listening_with(&[]);
    told_run(&mut rig, 1);
    told_run(&mut rig, 2);
    let ending = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(ending)), ["close gone"]);
    // The ending listener is not told; the next is launched as Core steps.
    let exited = rig.step(Input::ProgramExited(run(1)));
    assert_eq!(exited, ["launch Listener"]);
    rig.step(Input::ProgramExited(run(2))).nothing();
    assert_eq!(starts(&mut rig), opening());
    assert_eq!(records(&mut rig), ["7 created 1"]);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Listener, PeerGeneration(RequestNumber(2)))",
            "Exited(PeerGeneration(RequestNumber(2)), Deliberate(PipeClosed))"
        ]
    );
}

/// The first focus in a program the listener has not yet told of is named
/// from its answer (sequence 17). The old code named it from the listener's
/// record, and so named none.
#[test]
fn the_first_focus_of_a_new_program_names_it_from_the_answer() {
    let mut rig = with_programs(&[("notepad", words(TypingEcho::Always))]);
    // Program 60 was never told of by a `Process`.
    assert_eq!(
        commit(&mut rig, 1, &[(60, NOTEPAD.1)]),
        committed(Some("profiles notepad"), (false, false), "c1")
    );
}

/// A record of an id as unopenable, whose exit is never told, ends at a
/// `Process` of an opened run of its id, which keeps its own.
#[test]
fn an_unopenable_record_ends_at_a_process_of_an_opened_run_of_its_id() {
    let mut rig = Rig::listening_with(&[]);
    let unopenable = FromListener::Process(ProcessKey::Unopenable(Pid(40)));
    // It is never watched.
    rig.tells(unopenable).nothing();
    assert_eq!(records(&mut rig), ["7 created 1", "40 unopenable"]);
    told_run(&mut rig, 2);
    assert_eq!(records(&mut rig), ["7 created 1", "40 created 2"]);
}

/// A request whose reader is an unopenable program is answered not there,
/// unsent: no outpost can be opened in it.
#[test]
fn a_request_of_an_unopenable_program_is_answered_not_there_unsent() {
    let mut rig = Rig::new();
    let thing = crate::Thing::from(&NodeWindow {
        process: ServedBy::Process(ProcessKey::Unopenable(Pid(40))),
        ..fixtures::window(1)
    });
    assert_eq!(super::things::asks(&mut rig, thing), ["say Err(NotThere)"]);
}
