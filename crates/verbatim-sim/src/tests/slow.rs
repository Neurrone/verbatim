use verbatim_core_rewrite::features::RecordKey;
use verbatim_core_rewrite::probe::{Job, Nothing, Stage, Woke};
use verbatim_core_rewrite::{Cx, Ended, Peer};
use verbatim_model::peer::batch::Subject;
use verbatim_model::peer::step;

use super::{APPS, PLAIN};
use crate::Choices;
use crate::choices::Chooser;
use crate::fake::Happened;
use crate::jobs::{self, Awaits, Read, Then};
use crate::run::{Sim, after};

const SECOND: u64 = 1_000_000;

/// A run with two applications, of windows 1 and 2 and windows 3 and 4, where
/// every choice is the plainest and nothing more happens by itself.
fn quiet() -> Sim {
    let profile = super::Profile { acts: 0, ..PLAIN };
    let mut sim = Sim::new(profile, Chooser::listed(&Choices::default()));
    sim.begin();
    passes(&mut sim, SECOND);
    sim
}

/// Lets this many microseconds pass.
fn passes(sim: &mut Sim, time: u64) {
    let until = after(sim.now, time);
    while sim.possible().iter().any(|(at, _)| *at <= until) {
        sim.next();
    }
    sim.now = until;
    assert_eq!(sim.broken, None);
}

/// Has `window` handle no message for this long.
fn stalls(sim: &mut Sim, window: u64, time: u64) {
    let now = sim.now.0;
    let mut apps = sim.apps.iter_mut();
    let app = apps.find(|app| app.windows.contains(&window));
    app.expect("a window of one").stalls = (window, now..now + time);
}

fn read(window: u64, then: Then) -> Read {
    Read {
        peer: Peer::Outpost(APPS[0]),
        window,
        stage: Stage::Read,
        then,
    }
}

/// How often a call was stopped.
fn stops(sim: &Sim) -> usize {
    let lines = sim.log.iter();
    lines
        .map(|line| line.matches("ForegroundStop").count())
        .sum()
}

#[test]
fn another_window_of_a_frozen_program_speaks_within_a_second() {
    let mut sim = quiet();
    sim.front = Some(1);
    stalls(&mut sim, 1, 4 * SECOND);
    sim.queue(jobs::reads(read(1, Then::LetGo), sim.found.0.clone()));
    passes(&mut sim, SECOND * 7 / 10);
    sim.front = Some(2);
    sim.queue(jobs::reads(read(2, Then::Activate), sim.found.0.clone()));
    passes(&mut sim, SECOND);
    assert_eq!((sim.spoken.len(), stops(&sim)), (1, 1));
}

#[test]
fn a_slow_background_read_costs_the_focus_no_object() {
    let mut sim = quiet();
    sim.front = Some(1);
    sim.queue(jobs::reads(read(1, Then::Keep), sim.found.0.clone()));
    passes(&mut sim, SECOND);
    stalls(&mut sim, 2, 3 * SECOND);
    sim.queue(Job::new("slow call", |mut cx: Cx| async move {
        cx.apply(|core| {
            let subject = Subject::Focus;
            let (asked, _) = jobs::plan(2, step::Activate { subject });
            let call = core.call(Peer::Outpost(APPS[0]), asked, RecordKey::Probe);
            core.features.probe.keep_call(Some(call));
        })
        .await;
        Ended::Done
    }));
    sim.press(read(1, Then::LetGo));
    passes(&mut sim, 4 * SECOND);
    assert_eq!(stops(&sim), 0);
    let woke = |sim: &Sim| sim.core.core().features.probe.woke().last().cloned();
    sim.queue(jobs::calls(Peer::Outpost(APPS[0]), 1, Awaits::Answer));
    passes(&mut sim, SECOND);
    assert_eq!(woke(&sim), Some(Woke::Answered));
}

#[test]
fn a_slow_read_in_the_listener_stops_no_other_programs() {
    let mut sim = quiet();
    sim.front = Some(3);
    for window in [1, 3] {
        sim.happens(window, Happened::Focus);
        passes(&mut sim, SECOND);
        stalls(&mut sim, window, 3 * SECOND);
    }
    sim.queue(Job::new("slow reads", |mut cx: Cx| async move {
        let elements = cx
            .read(|core| core.features.probe.elements().to_vec())
            .await;
        let reads = |at: usize| step::Read::<Nothing>::of(&elements[at].0);
        let older = reads(0).with_node();
        cx.apply(|core| {
            let older = core.call(Peer::Listener, older, RecordKey::Probe);
            core.features.probe.keep_read(older);
        })
        .await;
        let read = cx.ask(Stage::Read, Peer::Listener, reads(1)).await;
        cx.apply(move |core| core.say(format!("{}", read.is_ok())))
            .await;
        Ended::Done
    }));
    passes(&mut sim, 5 * SECOND);
    assert_eq!((sim.spoken.len(), stops(&sim)), (1, 0));
}
