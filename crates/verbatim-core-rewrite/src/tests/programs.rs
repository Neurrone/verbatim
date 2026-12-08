//! Programs keyed by their run (`docs/design/protocol.md`, change 19): what
//! a reused process id does to Core's records, its outposts and the names a
//! focus is committed under. Each was first run against the pid-keyed code,
//! where it failed.

use std::time::Duration;

use verbatim_model::peer::{
    Item, NodeWindow, ProcessKey, ProcessRun, RequestNumber, ServedBy, fixtures,
};
use verbatim_model::request::{Probe, ProviderAnswer};
use verbatim_model::{Pid, TypingEcho, WindowHandle};

use super::peers::{first, opening, starts};
use super::settings::{NOTEPAD, commit, committed, with_programs, words};
use super::{APP, Rig, ask};
use crate::{Input, Peer};

/// Process 40's run created at `created`.
fn run(created: u64) -> ProcessRun {
    ProcessRun {
        pid: Pid(40),
        created,
    }
}

/// The listener tells of process 40's run `created`, and Core has it
/// watched, whoever listens.
#[track_caller]
fn told_run(rig: &mut Rig, watch: RequestNumber, created: u64) {
    let item = Item::Process(ProcessKey::Run(run(created)));
    assert_eq!(
        rig.item(Peer::Listener, watch, item),
        [format!("watch Listener 40 created {created}")]
    );
}

fn records(rig: &mut Rig) -> Vec<String> {
    rig.read(|core| core.applications.records())
}

/// A job's request about run 1 after it exited, and its id went to run 2,
/// is asked of run 1's outpost, never of run 2's (sequence 18). The old code
/// asked the outpost of the id, run 2's.
#[test]
fn a_job_about_a_run_whose_id_was_reused_asks_no_outpost_of_the_new_run() {
    let mut rig = Rig::new();
    let watch = rig.listening();
    told_run(&mut rig, watch, 2);
    rig.up(Peer::Outpost(run(2)));
    // The job names run 1, by the key its input carried.
    assert_eq!(
        rig.probe(|cx| ask(cx, APP, 1)),
        ["open 40", "launch Outpost"]
    );
}

/// A job's probe of a window of run 1, written by the key its input
/// carried after run 1 exited and its id went to run 2, writes no verdict
/// into run 2's record (sequence 18).
#[test]
fn a_job_about_a_run_whose_id_was_reused_writes_no_verdict_into_the_new_runs_record() {
    let mut rig = Rig::new();
    let watch = rig.listening();
    told_run(&mut rig, watch, 2);
    let probe = Probe {
        window: WindowHandle(3),
        thread: 41,
        answer: ProviderAnswer::Provider,
        began_us: rig.now.0,
    };
    rig.change(move |core| {
        let now = core.now;
        let job = ProcessKey::Run(run(1));
        core.applications.write_probes(job, &[probe], now);
    })
    .nothing();
    let standing = rig.read(|core| {
        let new = ProcessKey::Run(run(2));
        core.applications.standing(new, WindowHandle(3), core.now)
    });
    assert_eq!(standing, None);
}

/// A listener restarts while run 1 exits and its id goes to run 2: the new
/// listener tells of run 2 before or after its watch tells run 1's exit,
/// and in either order Core holds run 2's record alone (sequence 16).
#[test]
fn a_listeners_restart_across_a_reuse_ends_the_old_runs_record_and_keeps_the_new_one() {
    for exited_first in [true, false] {
        let mut rig = Rig::new();
        let watch = rig.listening();
        told_run(&mut rig, watch, 1);
        assert_eq!(
            rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
            ["close gone"]
        );
        assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
        assert_eq!(starts(&mut rig), opening(first(), &[run(1)]));
        let watch = rig.asked[rig.asked.len() - 2].1;
        let exits = |rig: &mut Rig| {
            rig.item(Peer::Listener, watch, Item::ProcessExited(run(1)))
                .nothing();
        };
        if exited_first {
            exits(&mut rig);
        }
        told_run(&mut rig, watch, 2);
        if !exited_first {
            exits(&mut rig);
        }
        assert_eq!(
            records(&mut rig),
            ["7 created 1", "40 created 2"],
            "{exited_first}"
        );
    }
}

/// The first focus in a program the listener has not yet told of is named
/// from its answer (sequence 17). The old code named it from the listener's
/// record, and so named none.
#[test]
fn the_first_focus_of_a_new_program_names_it_from_the_answer() {
    let (mut rig, follow) = with_programs(&[("notepad", words(TypingEcho::Always))]);
    // Program 60 was never told of by a `Process`.
    assert_eq!(
        commit(&mut rig, follow, 1, &[(60, NOTEPAD.1)]),
        committed(Some("profiles notepad"), false)
    );
}

/// A record of an id as unopenable, whose exit is never told, ends at a
/// `Process` of an opened run of its id, which keeps its own.
#[test]
fn an_unopenable_record_ends_at_a_process_of_an_opened_run_of_its_id() {
    let mut rig = Rig::new();
    let watch = rig.listening();
    let unopenable = Item::Process(ProcessKey::Unopenable(Pid(40)));
    // It is never watched.
    rig.item(Peer::Listener, watch, unopenable).nothing();
    assert_eq!(records(&mut rig), ["7 created 1", "40 unopenable"]);
    told_run(&mut rig, watch, 2);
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
