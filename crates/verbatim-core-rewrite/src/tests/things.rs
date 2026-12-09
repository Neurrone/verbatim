//! What a question may be about, and how its reader is run and let go of.

use std::time::Duration;

use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{
    FromListener, Id, IdRef, Keeper, Node, NodeWindow, PeerGeneration, ProcessKey, ProcessRun,
    ProgramOf, ServedBy, Tell, Told, fixtures, step,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::MsaaIds;
use verbatim_model::{HANDLING_DEADLINE, Pid, WindowHandle};

use super::Did;
use super::{APP, OTHER, Rig, activated, ask, at, just_under, plan};
use crate::machinery::event::Event;
use crate::machinery::reducer::CHECK;
use crate::probe::Nothing;
use crate::{Cx, Decision, Desktop, Input, Peer, Thing};
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};

const RUNS_APP: [&str; 2] = ["open 40", "launch Outpost"];

/// Asks about `about`, and says how that ended.
#[track_caller]
pub(super) fn asks(rig: &mut Rig, about: Thing) -> Did {
    rig.probe(move |mut cx: Cx| async move {
        let got = cx.ask(about, plan().0).await;
        cx.say(format!("{:?}", got.map(|_answers| ())));
        Ok(())
    })
}

/// An event of the other application's, in window 7, whose top-level window
/// is 8 and root owner 9, as Core's jobs see it. It names `object`, which
/// `reader` sent.
fn event(reader: PeerGeneration, object: Told) -> Event {
    Event::parse(told(reader, object)).expect("an event of the desktop's follow")
}

/// The same, as told.
fn told(reader: PeerGeneration, object: Told) -> Tell {
    let mut tell = fixtures::foreground(7);
    if let TellWindow::Found(facts) = &mut tell.window {
        facts.root.handle = WindowHandle(8);
        facts.root_owner.handle = WindowHandle(9);
    }
    tell.process = ProcessKey::Run(ProcessRun {
        pid: Pid(50),
        created: 1,
    });
    tell.object = object;
    let heard = FromListener::Event(Box::new(tell));
    match heard.parse(reader, None, &mut Vec::new()) {
        FromListener::Event(tell) => *tell,
        message @ (FromListener::Answer(_)
        | FromListener::Process(_)
        | FromListener::ProcessExited(_)) => panic!("{message:?}"),
    }
}

#[test]
fn a_thing_says_which_reader_is_asked_and_in_which_window() {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    rig.up(OTHER);
    let (listener, app) = (rig.generation(Peer::Listener), rig.generation(APP));
    let runtime_id = || RuntimeId(vec![42]);
    let element = |window| {
        let token = match window {
            Some(window) => fixtures::sent(1, window),
            None => IdRef::sent(Id::mint(Keeper::Root, 1), None),
        };
        let runtime_id = runtime_id();
        Thing::from(&event(listener, Told::Element { token, runtime_id }))
    };
    // A node as the application's outpost sends it.
    let Told::Node(node) = told(app, Told::Node(fixtures::sent(1, 2))).object else {
        panic!("a node");
    };
    let msaa = Told::Msaa(MsaaIds {
        window: WindowHandle(6),
        object: 0,
        child: 0,
    });
    let runtime_id = runtime_id();
    let followed = Told::Followed { runtime_id };
    let mut nowhere = told(
        listener,
        Told::Followed {
            runtime_id: RuntimeId(Vec::new()),
        },
    );
    nowhere.window = TellWindow::NoWindow;
    let nowhere = Event::parse(nowhere).expect("an event of the desktop's follow");
    for (about, peer, window) in [
        (Thing::from(&node), APP.peer(), Some(2)),
        (element(Some(3)), APP.peer(), Some(3)),
        (element(None), OTHER.peer(), Some(7)),
        (Thing::from(&event(listener, msaa)), OTHER.peer(), Some(7)),
        (
            Thing::from(&event(listener, followed)),
            OTHER.peer(),
            Some(7),
        ),
        (Thing::from(&nowhere), OTHER.peer(), None),
        (Thing::from(&at(OTHER, 5)), OTHER.peer(), Some(5)),
        (Desktop.into(), Peer::Listener, None),
    ] {
        let case = format!("{about:?}");
        let asked = [format!("ask {} Activate", rig.name(rig.generation(peer)))];
        assert_eq!(asks(&mut rig, about), asked, "{case}");
        assert_eq!(
            rig.asked.last().map(|asked| asked.0),
            Some(rig.generation(peer)),
            "{case}"
        );
        assert_eq!(rig.judged, window.map(WindowHandle), "{case}");
        assert_eq!(rig.answer(peer, activated()), ["say Ok(())"]);
    }
}

/// Core judges by each fact of it.
#[test]
fn an_events_window_is_the_one_it_was_found_in() {
    let msaa = Told::Followed {
        runtime_id: RuntimeId(Vec::new()),
    };
    let rig = Rig::new();
    let tell = event(rig.generation(Peer::Listener), msaa);
    let window = NodeWindow {
        handle: WindowHandle(7),
        top_level: WindowHandle(8),
        root_owner: WindowHandle(9),
        // Served by the event's process, which the tell names.
        process: ServedBy::Process(ProcessKey::Run(ProcessRun {
            pid: Pid(50),
            created: 1,
        })),
        // A tell's window facts name no program.
        program: ProgramOf::NotRead,
        thread: verbatim_model::peer::fixtures::thread(41),
        desktop: false,
    };
    let about = format!("{:?}", Thing::from(&tell));
    assert!(about.contains(&format!("{window:?}")), "{about}");
}

#[test]
fn a_question_about_what_no_reader_has_is_never_sent() {
    let mut rig = Rig::new();
    rig.up(APP);
    let app = rig.generation(APP);
    assert_eq!(rig.step(Input::PipeEnded(app)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    let unserved = NodeWindow {
        process: ServedBy::Unreadable,
        ..fixtures::window(1)
    };
    for about in [
        Thing::from(&fixtures::sent::<Node>(1, 1)),
        Thing::from(&unserved),
    ] {
        assert_eq!(asks(&mut rig, about), ["say Err(NotThere)"]);
    }
    assert_eq!(
        rig.decided(),
        ["ended 40 4", "exited 4 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_question_about_a_program_that_is_gone_opens_it_each_time() {
    let mut rig = Rig::new();
    rig.unopenable.insert(40);
    for _ in 0..2 {
        let did = rig.probe(|cx| ask(cx, APP, 1));
        assert_eq!(did, ["open 40", "say NotThere"]);
        assert!(!rig.reducer.core().peers().wants(APP.peer()));
    }
    assert_eq!(rig.decided(), ["ended 40 5", "ended 40 7"]);
}

/// The question is one step, which names nothing.
#[test]
fn a_question_about_a_window_that_hangs_ends() {
    let mut rig = Rig::new();
    rig.up(APP);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let subject = verbatim_model::peer::batch::Subject::Focus(Sealed::fixture());
            let read = step::Read::<Nothing>::of(subject);
            let got = cx.ask(&at(APP, 1), read).await;
            cx.say(format!("{:?}", got.map(|_read| ())));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    rig.hung.push(WindowHandle(1));
    let did = ["say Err(Unanswered(NotResponding))", "cancel 40 Withdrawn"];
    assert_eq!(rig.pass(CHECK), did);
}

/// The application exits: its outpost's pipe ends, its child exits, and
/// the listener tells of the exit before the step `told`. An exit told
/// first closes the pipe itself; an exit told before the child's exits
/// runs it no more; one told after finds it run again, its program gone as
/// the shell opens it (`docs/design/protocol.md`, change 1, sequence 8).
fn closes(told: usize) -> Rig {
    let steps: [fn(&mut Rig) -> Did; 3] = [
        |rig| {
            let outpost = *rig.lingering.first().expect("its child lingers");
            rig.step(Input::PipeEnded(outpost))
        },
        |rig| {
            let outpost = *rig.lingering.first().expect("its child lingers");
            let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
            let exited = rig.step(Input::Exited(outpost, closed));
            exited.and(rig.pass(Duration::ZERO))
        },
        Rig::done,
    ];
    let closed: &[&str] = &["close gone"];
    let (runs, tells): ([&[&str]; 3], &[&str]) = match told {
        0 => ([&[], &[], &[]], closed),
        1 => ([closed, &[], &[]], &[]),
        _ => ([closed, &["open 40"], &[]], &[]),
    };
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    rig.unopenable.insert(40);
    rig.lingering.insert(rig.generation(APP));
    for (place, step) in steps.into_iter().enumerate() {
        if place == told {
            let exited = FromListener::ProcessExited(fixtures::RUN);
            assert_eq!(rig.tells(exited), tells, "{told}");
        }
        assert_eq!(step(&mut rig), runs[place], "{told} {place}");
    }
    rig.unopenable.clear();
    rig.lingering.clear();
    rig
}

/// A program's exit told while its outpost is up ends the outpost, and
/// answers what was asked of it as of a program not there; its child's
/// exit counts no failure and runs no outpost again.
#[test]
fn a_programs_exit_ends_its_outpost_and_answers_it_as_not_there() {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    let exited = FromListener::ProcessExited(fixtures::RUN);
    assert_eq!(rig.tells(exited), ["close gone", "say NotThere"]);
    assert_eq!(
        rig.decided(),
        super::lines(&[Decision::Ended(APP.peer(), outpost)])
    );
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    rig.pass(HANDLING_DEADLINE).nothing();
    assert!(!rig.reducer.core().peers().wants(APP.peer()));
    assert_eq!(rig.decided(), ["exited 6 Deliberate(PipeClosed)"]);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The other order: the outpost's pipe ends first, which answers its
/// request as of a reader that ended and counts a failure at its exit; the
/// program's exit told before the outpost is run again runs none.
#[test]
fn a_programs_exit_told_after_its_outposts_end_runs_no_outpost_again() {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["close gone", "say ReaderEnded"]
    );
    let exited = FromListener::ProcessExited(fixtures::RUN);
    rig.tells(exited).nothing();
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    rig.pass(HANDLING_DEADLINE).nothing();
    assert!(!rig.reducer.core().peers().wants(APP.peer()));
    assert_eq!(
        rig.decided(),
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn an_exit_told_before_its_readers_end_or_after_it_leaves_the_same() {
    let left = [0, 1, 2].map(|told| {
        let mut rig = closes(told);
        // Told after it left, the exit is of a program whose outpost Core
        // had begun to run again, which it ends unlaunched.
        let again: &[&str] = if told == 2 { &["ended 40 8"] } else { &[] };
        let logged = [&["ended 40 6", "exited 6 Deliberate(PipeClosed)"], again].concat();
        assert_eq!(rig.decided(), logged, "told {told}");
        assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"], "told {told}");
        let peers = format!("{:?}", rig.reducer.core().peers());
        (rig.reducer.dump(), peers)
    });
    assert_eq!(left[0], left[1]);
    assert_eq!(left[0], left[2]);
}

#[test]
fn a_program_with_a_closed_ones_number_gets_its_own_reader() {
    let mut rig = closes(0);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), RUNS_APP);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(
        rig.decided(),
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A reader whose process is not launched by its deadline is given up at
/// once, and run again.
#[test]
fn a_reader_that_hangs_as_it_starts_is_ended_and_run_again() {
    let mut rig = Rig::new();
    // The listener is launched as Core starts.
    assert_eq!(rig.serve(APP), RUNS_APP);
    let started = [Peer::Listener, APP.peer()].map(|peer| rig.generation(peer));
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    let runs = ["launch Listener", "open 40", "launch Outpost"];
    assert_eq!(rig.pass(Duration::from_micros(1)), runs);
    for (peer, started) in [Peer::Listener, APP.peer()].into_iter().zip(started) {
        assert_ne!(rig.generation(peer), started);
    }
    // Each is dropped with no pipe to close.
    let ended = [
        Decision::Ended(Peer::Listener, started[0]),
        Decision::Ended(APP.peer(), started[1]),
    ];
    assert_eq!(rig.decided(), super::lines(&ended));
}

/// A reader launched that does not answer its first `Ping` by its deadline
/// is closed, and run again at its exit.
#[test]
fn a_reader_launched_that_never_answers_is_closed_and_run_again() {
    let mut rig = Rig::new();
    rig.listening();
    assert_eq!(rig.serve(APP), RUNS_APP);
    let started = rig.generation(APP);
    rig.silent.insert(started);
    rig.pass(Duration::from_secs(1)).nothing();
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    let left = HANDLING_DEADLINE.saturating_sub(Duration::from_secs(1));
    rig.pass(just_under(left)).nothing();
    let passed = rig.pass(Duration::from_micros(1));
    assert_eq!(passed, ["close gone", "open 40", "launch Outpost"]);
    assert_ne!(rig.generation(APP), started);
    assert_eq!(
        rig.decided(),
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A reader up is not ended at its start's deadline. A second launch of it
/// cannot be stepped, since its launch's ticket became its open pipe.
#[test]
fn a_ready_reader_is_not_ended_at_its_start_deadline() {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    let app = rig.generation(APP);
    rig.pass(HANDLING_DEADLINE).nothing();
    assert_eq!(rig.generation(APP), app);
}
