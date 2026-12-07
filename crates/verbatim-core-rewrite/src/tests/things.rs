//! What a question may be about, and how its reader is run and let go of.

use std::time::Duration;

use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::{
    Id, IdRef, Item, Keeper, Node, NodeWindow, Outcome, Part, PeerGeneration, ProcessKey,
    ProcessRun, ProgramOf, ServedBy, Tell, Told, fixtures, step,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::MsaaIds;
use verbatim_model::tell::TellWindow;
use verbatim_model::{HANDLING_DEADLINE, Pid, WindowHandle};

use super::Did;
use super::{APP, OTHER, Rig, activated, ask, at, just_under, plan};
use crate::machinery::driver::CHECK;
use crate::machinery::event::Event;
use crate::probe::Nothing;
use crate::{Cx, Desktop, Input, Peer, Thing};

const RUNS_APP: &str = "ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })";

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
    let item = Item::Event(Box::new(tell));
    let heard = fixtures::item(fixtures::request(1), 1, item).parse(reader, None, &mut Vec::new());
    match heard.part {
        Part::Item {
            item: Item::Event(tell),
            ..
        } => *tell,
        part => panic!("{part:?}"),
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
        (Thing::from(&node), APP, Some(2)),
        (element(Some(3)), APP, Some(3)),
        (element(None), OTHER, Some(7)),
        (Thing::from(&event(listener, msaa)), OTHER, Some(7)),
        (Thing::from(&event(listener, followed)), OTHER, Some(7)),
        (Thing::from(&nowhere), OTHER, None),
        (Thing::from(&at(OTHER, 5)), OTHER, Some(5)),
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
    rig.step(Input::PipeEnded(app)).nothing();
    assert_eq!(
        rig.pass(Duration::ZERO),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    rig.ready(APP).nothing();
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
}

#[test]
fn a_question_about_a_program_that_is_gone_asks_the_supervisor_each_time() {
    let mut rig = Rig::new();
    for _ in 0..2 {
        assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), [RUNS_APP]);
        assert_eq!(
            rig.answer(Peer::Supervisor, Outcome::NotThere),
            ["say NotThere"]
        );
        assert!(!rig.driver.core().peers().wants(APP));
    }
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

/// The application's outpost ends, is run again, and is answered that its
/// program is gone. The listener tells of the exit before the step `told`.
fn closes(told: usize) -> Rig {
    let steps: [fn(&mut Rig) -> Did; 3] = [
        |rig| {
            let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
            ended.and(rig.pass(Duration::ZERO))
        },
        |rig| rig.answer(Peer::Supervisor, Outcome::NotThere),
        Rig::done,
    ];
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    for (place, step) in steps.into_iter().enumerate() {
        if place == told {
            let before = (rig.driver.dump(), rig.decisions.len());
            let exited = Item::ProcessExited(fixtures::RUN);
            let told = rig.item(Peer::Listener, follow, exited);
            let after = (rig.driver.dump(), rig.decisions.len());
            assert_eq!(after, before, "Core ends and logs nothing");
            told.nothing();
        }
        let runs: &[&str] = if place == 0 { &[RUNS_APP] } else { &[] };
        assert_eq!(step(&mut rig), runs);
    }
    rig
}

#[test]
fn an_exit_told_before_its_readers_end_or_after_it_leaves_the_same() {
    let left = [0, 1, 2].map(|told| {
        let rig = closes(told);
        let peers = format!("{:?}", rig.driver.core().peers());
        (rig.driver.dump(), peers)
    });
    assert_eq!(left[0], left[1]);
    assert_eq!(left[0], left[2]);
}

#[test]
fn a_program_with_a_closed_ones_number_gets_its_own_reader() {
    let mut rig = closes(0);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), [RUNS_APP]);
    assert_eq!(rig.ready(APP), ["ask 40 Activate"]);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

/// The supervisor may first wait for an old one to exit.
#[test]
fn a_reader_that_hangs_as_it_starts_is_ended_and_run_again() {
    for (peer, runs) in [
        (APP, RUNS_APP),
        (Peer::Listener, "ask Supervisor Serve Listener"),
    ] {
        for ready in [false, true] {
            let mut rig = Rig::new();
            // The listener is served as Core starts.
            let served: &[&str] = if peer == APP { &[RUNS_APP] } else { &[] };
            assert_eq!(rig.does(move |cx| cx.serve(peer)), served);
            rig.pass(Duration::from_secs(21)).nothing();
            let started = rig.generation(peer);
            let pid = Pid(1);
            rig.item(Peer::Supervisor, started.0, Item::Started { pid })
                .nothing();
            rig.pass(just_under(HANDLING_DEADLINE)).nothing();
            if ready {
                rig.ready(peer).nothing();
            }
            let passed = rig.pass(HANDLING_DEADLINE);
            if ready {
                passed.nothing();
                assert_eq!(rig.generation(peer), started);
            } else {
                assert_eq!(passed, ["cancel Supervisor Withdrawn", runs]);
            }
        }
    }
}

#[test]
fn a_ready_reader_told_of_as_started_is_not_ended() {
    let mut rig = Rig::new();
    rig.up(APP);
    let app = rig.generation(APP);
    rig.item(Peer::Supervisor, app.0, Item::Started { pid: Pid(1) })
        .nothing();
    rig.pass(HANDLING_DEADLINE).nothing();
    assert_eq!(rig.generation(APP), app);
}
