//! Whether a reader is still there, as Core asks it with a `Ping`: one that
//! answers, answers late or never does, in each state it is asked in.

use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};

use crate::machinery::jobs::tickets::after;
use crate::machinery::reducer::{PROBED_FOR, SILENT_FOR};
use crate::tests::APP;
use crate::tests::effects::{Said, just_under, reply};
use crate::tests::inputs::{activated, ask, vitals};
use crate::tests::pool::pooled;
use crate::tests::rig::{Did, Rig};
use crate::{Input, Peer};
use verbatim_protocol::peer::PeerGeneration;

/// `reader` says it is there, in answer to `ping`, once Core has ended it.
#[track_caller]
fn answers_late(rig: &mut Rig, reader: PeerGeneration, ping: RequestNumber) -> Did {
    let Said::Outpost(answer) = reply(reader, rig, ping, vitals(0)) else {
        panic!("an outpost was asked");
    };
    rig.step(Input::Outpost(reader, answer))
}

/// The listener and an outpost of the pool, asked and never answering, are
/// ended once the time to answer is up, and replaced, as a program's outpost is.
#[test]
fn a_listener_or_a_spare_outpost_that_never_answers_is_ended_and_replaced() {
    for (spare, asked, replaced) in [
        (
            false,
            "ask Listener Ping",
            ["close gone", "launch Listener"],
        ),
        (
            true,
            "ask unassigned Ping",
            ["close unassigned", "launch Outpost"],
        ),
    ] {
        let mut rig = Rig::pooled();
        rig.listening();
        let reader = if spare {
            pooled(&rig)[0]
        } else {
            rig.generation(Peer::Listener)
        };
        rig.silent.insert(reader);
        assert_eq!(rig.pass(SILENT_FOR), [asked]);
        rig.pass(just_under(PROBED_FOR)).nothing();
        assert_eq!(rig.pass(Duration::from_micros(1)), replaced);
        let name = if spare {
            "UnassignedOutpost.1"
        } else {
            "Listener.1"
        };
        let logged = [
            format!("ended {name}"),
            format!("exited {name} Deliberate(PipeClosed)"),
        ];
        assert_eq!(rig.decided(), logged);
    }
}

/// An answer that comes once its reader was judged dead saves nothing: it is
/// dropped unread while the reader ends, and logged as late once it has exited.
/// The next run is asked and judged by its own.
#[test]
fn an_answer_after_the_reader_was_judged_dead_changes_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    let dead = rig.generation(APP);
    rig.silent.insert(dead);
    rig.lingering.insert(dead);
    assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
    let ping = rig.last(APP);
    assert_eq!(rig.pass(PROBED_FOR), ["close gone"]);
    assert_eq!(rig.reducer.serving(APP.peer()), None);
    answers_late(&mut rig, dead, ping).nothing();
    assert_eq!(rig.decided(), ["ended 40.1"]);
    let exited = Input::Exited(dead, ChildEnd::Deliberate(ReaderEnd::PipeClosed));
    rig.step(exited).nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    rig.silent.insert(rig.generation(APP));
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    let next = rig.generation(APP);
    // The old run's answer is not taken for the next one's.
    answers_late(&mut rig, dead, ping).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), [""; 0]);
    assert_eq!(rig.answer(APP, vitals(0)), ["ask 40 Activate"]);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.generation(APP), next);
    assert_eq!(
        rig.decided(),
        [
            "exited 40.1 Deliberate(PipeClosed)",
            "late request 1 of 40.1"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A reader that starts is asked as its process runs, and may answer until its
/// start's deadline: answered just before it, the reader is up, is asked what
/// waited, and is asked again only once it has been silent.
#[test]
fn a_starting_reader_that_answers_just_in_time_is_up() {
    let mut rig = starting();
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    assert_eq!(rig.answer(APP, vitals(0)), ["ask 40 Activate"]);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    rig.pass(just_under(SILENT_FOR)).nothing();
    assert_eq!(rig.pass(Duration::from_micros(1)), ["ask 40 Ping"]);
}

/// The first `Ping` of a reader's run carries the time by which its start must be
/// done, counted from its launch and not from when its process ran.
#[test]
fn a_readers_first_ping_is_due_when_its_start_must_be_done() {
    let mut rig = Rig::listening_with(&[]);
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    let up_by = after(rig.now, HANDLING_DEADLINE);
    rig.silent.insert(rig.generation(APP));
    rig.pass(Duration::from_secs(1)).nothing();
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    assert_eq!(rig.deadlines.last(), Some(&Some(up_by)));
}

/// One that never answers is ended at that deadline, with what waited for it,
/// and its answer after that saves nothing.
#[test]
fn a_starting_reader_that_never_answers_is_ended_with_what_waited_for_it() {
    let mut rig = starting();
    let (dead, ping) = (rig.generation(APP), rig.last(APP));
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        ["close gone", "say ReaderEnded", "open 40", "launch Outpost"]
    );
    answers_late(&mut rig, dead, ping).nothing();
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)",
            "late request 1 of 40.1"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The application's outpost, whose process runs and is asked whether it is
/// there, with a request that waits for its answer.
#[track_caller]
fn starting() -> Rig {
    let mut rig = Rig::listening_with(&[]);
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    rig.silent.insert(rig.generation(APP));
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    rig
}
