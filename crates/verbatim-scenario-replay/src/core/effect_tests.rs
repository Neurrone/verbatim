//! What a replayed Core's effects do where its recording lacks a call, and
//! on the paths only a defect of Core's takes.

use verbatim_core_rewrite::commands::Resolved;
use verbatim_core_rewrite::{
    Clipboard, Effect, Input, KeySpeech, LaunchTicket, Press, ToChild, probe,
};
use verbatim_core_shell_logic::serve::Shell as _;
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
use verbatim_recording::line::Kind;
use verbatim_recording::recorder::testing::{TestLines as _, by};
use verbatim_windows_calls::api::route::Route;

use super::stop_tests::{GENERATION, running, running_to};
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
            recorder.send(Route::CoreInbox, "the one line of its thread");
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

/// Core's quit, which its thread writes after its last step, proves that its
/// last turn ran to its end: a message, a key or speech the replay adds there
/// is listed, the speech by the comparison of what was said. Without it the
/// live Core may have stopped before each, and each is excused.
#[test]
fn what_the_replay_adds_to_the_last_turn_of_a_core_that_quit_is_listed() {
    for quit in [true, false] {
        for (what, found) in [
            ("a message", (0, 1, 0)),
            ("a key", (1, 0, 0)),
            ("speech", (0, 0, 1)),
        ] {
            let (mut core, judge) = running_to(false, |recorder| {
                recorder.input();
                if quit {
                    recorder.quits();
                }
            });
            let take = {
                let world = core.world().borrow();
                let mut lines = world.process().lines.iter();
                lines
                    .position(|line| matches!(line.kind, Kind::Take(_)))
                    .unwrap()
            };
            let thread = core.world().borrow().process().thread_of(take).unwrap();
            core.world().borrow_mut().enter(thread, take);
            let effect = match what {
                "a message" => a_message(),
                "a key" => Effect::SendKeys(Vec::new()),
                _ => some_speech(),
            };
            let _ = apply(&mut core, effect);
            let judge = judge.borrow();
            let listed = (
                judge.misses.len(),
                judge.departures.len(),
                core.spoken().len(),
            );
            let found = if quit { found } else { (0, 0, 0) };
            assert_eq!(listed, found, "{what}, quit {quit}: {judge:?}");
            let excused = usize::from(!quit);
            assert_eq!(judge.excused.len(), excused, "{what}: {judge:?}");
        }
    }
}

/// A send to the child of [`running`].
fn a_message() -> Effect {
    let open = LaunchTicket::fixture(GENERATION).launched(|_| {});
    let mut sends = Vec::new();
    let ping = ToUnassignedOutpost::Ping {
        number: GENERATION.0,
        deadline: None,
        handled: Handled::NoneYet,
        trace: "core-1:1".parse().unwrap(),
    };
    open.send(&mut sends, ToChild::Unassigned(ping), None);
    sends.pop().unwrap()
}

/// The speech of a job that says a word.
fn some_speech() -> Effect {
    let (mut core, _) = running(|recorder| {
        recorder.send(Route::CoreInbox, "the one line of its thread");
    });
    let State::Running(reducer) = &mut core.state else {
        panic!("Core runs");
    };
    let says = probe::Job::new("says", |mut cx| async move {
        cx.say("a word");
        Ok(())
    });
    let press = Press::new(
        verbatim_model::KeySeq::new(1),
        None,
        Time(0),
        KeySpeech::Untouched,
        false,
    );
    let mut effects = Vec::new();
    for input in [
        Input::Time,
        Input::Pressed(press, Resolved::Runs(says.into())),
    ] {
        effects.extend(reducer.step(input, Time(0)));
    }
    let says = |effect: &Effect| matches!(effect, Effect::Say(..));
    effects.into_iter().find(says).unwrap()
}

/// A send moved behind its pipe's close, which Core's types leave open and
/// Core never makes, takes no place on the pipe, as live, and is a defect.
#[test]
fn a_message_after_its_pipes_close_takes_no_place() {
    let (mut core, judge) = running(|recorder| {
        recorder.send(Route::CoreInbox, "the one line of its thread");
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
        recorder.send(Route::CoreInbox, "the one line of its thread");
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
