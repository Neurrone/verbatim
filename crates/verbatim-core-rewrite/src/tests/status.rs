//! Core's status for the control plane, read from its records, and the end
//! of a program's outpost told at its exit (`docs/design/protocol.md`,
//! change 9).

use std::time::Duration;

use verbatim_protocol::peer::ProcessRun;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::fixtures;

use super::{APP, CHILD, OTHER, OWN, Rig, ask, vitals};
use crate::OutpostState::{Ready, Restarting, Starting};
use crate::probe::Job;
use crate::{Cx, Input, OutpostState};

/// The outposts the status lists, each with its program, state and
/// process.
fn outposts(rig: &Rig) -> Vec<(ProcessRun, OutpostState)> {
    let status = rig.reducer.status();
    let outposts = status.outposts().iter();
    let listed = outposts.map(|outpost| (outpost.program(), outpost.state()));
    listed.collect()
}

/// A program's outpost is listed in each state of its child, and while
/// Core wants it run again, as the design's table says: starting while its
/// program is opened, while its process is launched, and with its process
/// once it runs; ready once up; restarting while it ends and while its run
/// again waits out.
#[test]
fn the_status_lists_a_programs_outpost_in_each_state() {
    let mut rig = Rig::new();
    assert_eq!(outposts(&rig), []);
    // Its program's opening is the shell's next input.
    let serve = Job::new("probe", |mut cx: Cx| async move {
        cx.serve(APP.peer());
        Ok(())
    });
    let opening = rig.reducer.step(Input::Probe(serve), rig.now);
    assert_eq!(outposts(&rig), [(APP.run(), Starting(None))]);
    let opening = opening.into_iter();
    let shown: Vec<_> = opening.filter_map(|effect| rig.effect(effect)).collect();
    assert_eq!(shown, ["open 40"]);
    // Opened, its launch held by the shell.
    let opened = rig.shell.pop_front().expect("its program opened");
    assert_eq!(rig.step(opened), ["launch Outpost"]);
    assert_eq!(outposts(&rig), [(APP.run(), Starting(None))]);
    // Its process runs, its first `Ping` unanswered.
    let outpost = rig.generation(APP);
    rig.silent.insert(outpost);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    assert_eq!(outposts(&rig), [(APP.run(), Starting(Some(CHILD)))]);
    rig.answer(APP, vitals(false, 0)).nothing();
    assert_eq!(outposts(&rig), [(APP.run(), Ready(CHILD))]);
    // Its pipe ended, its exit awaited.
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    assert_eq!(outposts(&rig), [(APP.run(), Restarting)]);
    // Exited, its run again waits out its first failure's wait.
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    assert_eq!(outposts(&rig), [(APP.run(), Restarting)]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(outposts(&rig), [(APP.run(), Starting(None))]);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))",
            "Exited(PeerGeneration(RequestNumber(4)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// An outpost whose child has exited, while the job that counts its failure
/// waits behind another, holds no child and waits out nothing yet: it is
/// listed as restarting, since Core still wants it run.
#[test]
fn an_outpost_exited_behind_a_waiting_job_is_listed_restarting() {
    let mut rig = Rig::with(&[APP, OTHER]);
    assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
    let outpost = rig.generation(APP);
    // The shell steps its exit at once.
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let listed = [(APP.run(), Restarting), (OTHER.run(), Ready(CHILD))];
    assert_eq!(outposts(&rig), listed);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))",
            "Exited(PeerGeneration(RequestNumber(4)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// Core's own outpost is listed, the outposts with no program are not, and
/// the status is ready from the step at which Core says it is.
#[test]
fn the_status_is_ready_once_core_says_it_is() {
    let mut rig = Rig::pooled();
    rig.listening();
    assert_eq!(rig.step(Input::Hooked), ["work FocusWindow(Focus)"]);
    super::startup::finds_none(&mut rig);
    let own = [(OWN, Ready(CHILD))];
    assert_eq!(outposts(&rig), own);
    assert!(!rig.reducer.status().ready());
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    assert_eq!(rig.change(commit), ["ready"]);
    assert_eq!(outposts(&rig), own);
    assert!(rig.reducer.status().ready());
}

/// A program's outpost's end is told once, at its child's exit, with why it
/// ended, not at its pipe's end; one whose program is gone is told too, and
/// is then no longer listed.
#[test]
fn a_programs_outpost_is_told_ended_at_its_exit() {
    for end in [
        ChildEnd::Crashed(0xC000_0005),
        ChildEnd::Deliberate(ReaderEnd::ProgramGone),
    ] {
        let mut rig = Rig::with(&[APP]);
        let outpost = rig.generation(APP);
        rig.lingering.insert(outpost);
        assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
        assert_eq!(rig.ended(), [""; 0], "{end:?}");
        rig.step(Input::Exited(outpost, end)).nothing();
        assert_eq!(rig.ended(), [format!("40 {end:?}")], "{end:?}");
        let logged = ["Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))".to_owned(), format!("Exited(PeerGeneration(RequestNumber(4)), {end:?})")];
        assert_eq!(rig.decided(), logged, "{end:?}");
        let gone = end == ChildEnd::Deliberate(ReaderEnd::ProgramGone);
        let listed: &[_] = if gone {
            &[]
        } else {
            &[(APP.run(), Restarting)]
        };
        assert_eq!(outposts(&rig), listed, "{end:?}");
    }
}

/// An outpost with no program is told ended to no one: it reads no
/// program.
#[test]
fn an_unassigned_outposts_end_is_not_told() {
    let mut rig = Rig::pooled();
    let unassigned = *rig.pooled.first().expect("an outpost of the pool");
    let closed = rig.step(Input::PipeEnded(unassigned));
    assert_eq!(closed, ["close unassigned", "launch Outpost"]);
    assert_eq!(rig.ended(), [""; 0]);
    assert_eq!(
        rig.decided(),
        [
            "Ended(UnassignedOutpost, PeerGeneration(RequestNumber(5)))",
            "Exited(PeerGeneration(RequestNumber(5)), Deliberate(PipeClosed))"
        ]
    );
}
