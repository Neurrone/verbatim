//! A child's exit, waited for, late or never come.

use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::fixtures;

use crate::machinery::reducer::{SHUTDOWN_LIMIT, TERMINATED_BOUND};
use crate::tests::APP;
use crate::tests::effects::just_under;
use crate::tests::inputs::{activated, ask};
use crate::tests::rig::Rig;
use crate::{Decision, Defect, Input};
use verbatim_protocol::peer::end::SNAPSHOT_LIMIT;

/// A peer's end has two halves: its pipe's end answers its requests at
/// once, and its run again waits for its child's exit, so the address is
/// empty when the next child starts.
#[test]
fn a_peers_run_again_waits_for_its_childs_exit() {
    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["close gone", "say ReaderEnded"]
    );
    rig.pass(just_under(SHUTDOWN_LIMIT)).nothing();
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(
        rig.decided(),
        crate::tests::effects::lines(&[
            Decision::Ended(APP.peer(), outpost),
            Decision::Exited(outpost, closed)
        ])
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// An ending child that does not exit is ended at the shutdown limit, and
/// dropped at the bound after it, which leaves its snapshot its whole time; its late exit changes nothing.
#[test]
fn a_child_that_never_exits_is_ended_then_dropped_and_its_late_exit_changes_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    rig.pass(just_under(SHUTDOWN_LIMIT)).nothing();
    assert_eq!(rig.pass(Duration::from_micros(1)), ["end gone Hung"]);
    rig.pass(just_under(SNAPSHOT_LIMIT + TERMINATED_BOUND))
        .nothing();
    rig.defects.push(Defect::NeverExited(outpost));
    let again = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(Duration::from_micros(1)), again);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    let next = rig.generation(APP);
    rig.step(Input::Exited(outpost, ChildEnd::EndedByCore))
        .nothing();
    assert_eq!(rig.generation(APP), next);
    let late = Decision::Exited(outpost, ChildEnd::EndedByCore);
    assert_eq!(
        rig.decided(),
        crate::tests::effects::lines(&[Decision::Ended(APP.peer(), outpost), late])
    );
    assert_eq!(rig.defects, []);
}

/// What an ending child sends after its pipe was closed is dropped unread.
#[test]
fn a_frame_of_an_ending_child_is_dropped() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let (outpost, number) = (rig.generation(APP), rig.last(APP));
    rig.lingering.insert(outpost);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["close gone", "say ReaderEnded"]
    );
    assert_eq!(rig.decided(), ["ended 40 4"]);
    let answer = fixtures::outpost(fixtures::ended(number, activated()));
    rig.step(Input::Outpost(outpost, answer)).nothing();
    assert_eq!(rig.decided(), [""; 0]);
}

/// A process launched for a generation Core gave up at its start deadline
/// is ended unwritten, its pipe closed.
#[test]
fn a_late_launch_is_ended() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    let late = rig.generation(APP);
    let given_up = ["launch Listener", "open 40", "launch Outpost"];
    assert_eq!(rig.pass(HANDLING_DEADLINE), given_up);
    let launched = rig.launched(late);
    assert_eq!(rig.step(launched), ["close gone", "end gone Unwanted"]);
    assert_eq!(
        rig.decided(),
        [
            "ended Listener 2",
            "ended 40 4",
            "exited 4 Deliberate(PipeClosed)"
        ]
    );
}

/// A program that exits while its outpost's launch is pending leaves a
/// healthy outpost no one wants: it is ended as its launch answers, for that
/// reason, and never run again.
#[test]
fn an_outpost_whose_program_exits_during_its_launch_is_ended() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    let outpost = rig.generation(APP);
    rig.step(Input::ProgramExited(crate::tests::rig::run(40)))
        .nothing();
    let launched = rig.launched(outpost);
    assert_eq!(rig.step(launched), ["close gone", "end gone Unwanted"]);
    assert_eq!(
        rig.decided(),
        ["ended 40 4", "exited 4 Deliberate(PipeClosed)"]
    );
}

/// Each way a child exits is logged; one that found Core's message
/// malformed is a defect of Core's, and one whose program is gone takes the
/// `Gone` path, with no run again.
#[test]
fn each_childs_end_is_logged_and_a_gone_program_is_forgotten() {
    for (end, again) in [
        (ChildEnd::Deliberate(ReaderEnd::PipeClosed), true),
        (ChildEnd::Deliberate(ReaderEnd::Malformed), true),
        (ChildEnd::Crashed(0xC000_0005), true),
        (ChildEnd::Unknown(7), true),
        (ChildEnd::Deliberate(ReaderEnd::ProgramGone), false),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let outpost = rig.generation(APP);
        rig.lingering.insert(outpost);
        assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
        if end == ChildEnd::Deliberate(ReaderEnd::Malformed) {
            rig.defects.push(Defect::WroteMalformed(outpost));
        }
        rig.step(Input::Exited(outpost, end)).nothing();
        let runs: &[&str] = if again {
            &["open 40", "launch Outpost"]
        } else {
            &[]
        };
        assert_eq!(rig.pass(Duration::ZERO), runs, "{end:?}");
        assert_eq!(
            rig.reducer.core().peers().wants(APP.peer()),
            again,
            "{end:?}"
        );
        let logged = [
            Decision::Ended(APP.peer(), outpost),
            Decision::Exited(outpost, end),
        ];
        assert_eq!(
            rig.decided(),
            crate::tests::effects::lines(&logged),
            "{end:?}"
        );
        assert_eq!(rig.defects, [], "{end:?}");
        assert_eq!(rig.ended(), [format!("40 {end:?}")], "{end:?}");
    }
}

/// An exit stepped while the child is up, with no pipe's end before it,
/// ends its record alone: its pipe is closed for the shell, and it is run
/// again, as after a pipe's end.
#[test]
fn an_exit_with_no_pipes_end_before_it_ends_the_child() {
    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    let end = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    assert_eq!(rig.step(Input::Exited(outpost, end)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    let logged = [
        Decision::Exited(outpost, end),
        Decision::Ended(APP.peer(), outpost),
    ];
    assert_eq!(rig.decided(), crate::tests::effects::lines(&logged));
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
