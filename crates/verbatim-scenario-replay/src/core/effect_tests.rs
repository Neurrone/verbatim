//! What a replayed Core's effects do where its recording lacks a call, and
//! on the paths only a defect of Core's takes.

use verbatim_core_rewrite::{Clipboard, Effect, Input, LaunchTicket, ToChild, probe};
use verbatim_core_shell_logic::serve::Shell as _;
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
use verbatim_recording::recorder::testing::{TestLines as _, by};

use super::stop_tests::{GENERATION, running};
use super::{Core, State, Stopped};

/// Applies `effect` to `core` as a step of its loop would.
fn apply(core: &mut Core, effect: Effect) -> (Result<(), Stopped>, Vec<Input>) {
    let mut inline = Vec::new();
    let applied = core.shell.apply(effect, Time(0), &by(), &mut inline);
    (applied, inline)
}

/// Core's shell's own acts, each recorded as it is made: one the recording
/// does not hold stops the replayed Core there, its miss listed once.
#[test]
fn an_act_the_recording_lacks_stops_core() {
    let mut went_on = Vec::new();
    for (effect, call) in [
        (Effect::Ready, "Ready"),
        (Effect::ShowMenu, "CentreOfDesktop"),
        (Effect::SendKeys(Vec::new()), "SendKeys"),
        (Effect::ReleaseAtExit(Vec::new()), "ReleaseAtExit"),
    ] {
        let (mut core, judge) = running(|recorder| {
            recorder.send("the one line of its thread");
        });
        core.shell.ready.0 = Some("ready-1".into());
        let (applied, _) = apply(&mut core, effect);
        core.ended(&applied);
        if !matches!(core.state, State::Missed(_)) {
            went_on.push(call);
        }
        let judge = judge.borrow();
        assert!(
            matches!(judge.misses.as_slice(), [miss] if miss.contains(call)),
            "{call}: {:?}",
            judge.misses
        );
    }
    assert_eq!(went_on, Vec::<&str>::new());
}

/// A send moved behind its pipe's close, which Core's types leave open and
/// Core never makes, takes no place on the pipe, as live, and is a defect.
#[test]
fn a_message_after_its_pipes_close_takes_no_place() {
    let (mut core, judge) = running(|recorder| {
        recorder.send("the one line of its thread");
    });
    let open = LaunchTicket::fixture(GENERATION).launched(|_| {});
    let mut sends = Vec::new();
    let ping = ToUnassignedOutpost::Ping {
        number: GENERATION.0,
        deadline: None,
        handled: Handled::NoneYet,
        trace: "core-1:1".parse().unwrap(),
    };
    open.send(&mut sends, ToChild::Unassigned(ping), None);
    let (closed, _) = apply(&mut core, Effect::ClosePipe(open));
    assert!(closed.is_ok(), "{closed:?}");
    for send in sends {
        let (applied, inline) = apply(&mut core, send);
        assert!(applied.is_ok() && inline.is_empty(), "{applied:?}");
    }
    assert_eq!(core.written().count(), 0);
    let misses = &judge.borrow().misses;
    assert_eq!(misses.len(), 1, "{misses:?}");
}

/// Work of a kind Core's shell does not do yet is a defect, as a pressed
/// chord is, and is answered so.
#[test]
fn an_unbuilt_kind_of_work_is_a_defect() {
    let (mut core, judge) = running(|recorder| {
        recorder.send("the one line of its thread");
    });
    let reads = probe::Job::new("reads", |mut cx| async move {
        let _ = cx.blocking(Clipboard::read()).await;
        Ok(())
    });
    let State::Running(reducer) = &mut core.state else {
        panic!("Core runs");
    };
    let effects = reducer.step(Input::Probe(reads), Time(0));
    let work = effects
        .into_iter()
        .find(|effect| matches!(effect, Effect::Work(_)))
        .expect("the job asks for its work");
    let (applied, inline) = apply(&mut core, work);
    assert!(applied.is_ok(), "{applied:?}");
    assert!(
        matches!(inline.as_slice(), [Input::Worked(_)]),
        "{inline:?}"
    );
    let misses = &judge.borrow().misses;
    assert!(
        matches!(misses.as_slice(), [miss] if miss.contains("clipboard")),
        "{misses:?}"
    );
}
