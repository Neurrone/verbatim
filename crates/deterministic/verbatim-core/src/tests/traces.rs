//! Which trace each piece of Core's work is on
//! (ADR 0011, "Logging and latency"): its lines, its requests,
//! its sounds, and how a chain of traces is followed.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::time::Duration;

use verbatim_input::RaisedGesture;
use verbatim_model::objects::{FollowGroup, objid};
use verbatim_model::{Earcon, GestureId, Origin, SpeechMark, TraceId};
use verbatim_protocol::peer::{EventKind, Time, fixtures};
use verbatim_protocol::speech::SpeechAsk;

use super::APP;
use super::drain::{accepts, ids, reads, win};
use super::effects::{at, plan};
use super::front::focus;
use super::inputs::{activated, says};
use super::rig::{Did, Rig};
use crate::commands::{Refused, Resolved};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::probe::Job;
use crate::sim::Key;
use crate::{
    ControlInput, Cx, Decision, Effect, GaveUp, Input, KeySpeech, Peer, Posted, Press, Reducer,
    ReducerStart, Reply, Sounded, Speech, Tell,
};

/// Core, as the rig's guardian ran it.
const CORE: Origin = Origin::Core(NonZeroU32::MIN);

/// A delay of the tests'.
const DELAY: Duration = Duration::from_millis(10);

/// Each chain logged so far: a trace, and those it goes on from.
fn joined(rig: &Rig) -> Vec<(TraceId, Vec<TraceId>)> {
    let links = rig.logged.iter().filter_map(|(trace, decision)| {
        let Decision::Joined(from) = decision else {
            return None;
        };
        Some((trace.expect("a chain is on a trace"), from.clone()))
    });
    links.collect()
}

/// The trace of the utterance said `nth`.
fn said(rig: &Rig, nth: usize) -> TraceId {
    rig.unsaid[nth].trace()
}

/// A job's speech, its call, its watch and its line that it gave up are all
/// on its one trace.
#[test]
fn a_jobs_asks_and_lines_carry_its_trace() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    rig.sent_on.clear();
    rig.logged.clear();
    let did = rig.probe(|mut cx: Cx| async move {
        cx.say("job");
        cx.call(&at(APP, 1), plan().0, |_| says("called"))
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
        let node = cx.read(|core| core.focus().node()).expect("a focus");
        let node = node.test_node().clone();
        cx.watch(&node, FollowGroup::Base, |_| says("watched"))
            .keep(|core, watch| core.features.probe.keep_due(Some(watch)));
        let (asked, _) = plan();
        cx.ask(&at(APP, 1), asked).await.map_err(GaveUp::from)?;
        Ok(())
    });
    let asks = [
        "say job",
        "ask 40 Activate",
        "ask 40 Follow",
        "ask 40 Activate",
    ];
    assert_eq!(did, asks);
    let job = said(&rig, 0);
    assert_eq!(rig.sent_on, [job, job, job]);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone", "say called"]
    );
    let gave_up = rig
        .logged
        .iter()
        .find(|(_, decision)| matches!(decision, Decision::GaveUp(..)));
    assert_eq!(gave_up.expect("the job gave up").0, Some(job));
    rig.decided();
    rig.ended();
}

/// What Core asks for itself, a child's ping, its listener's first `Barrier`
/// and a tree dump, begins a trace of Core's each time, and so does the start
/// sound it plays.
#[test]
fn cores_own_asks_each_begin_a_trace_of_cores() {
    let mut rig = Rig::pooled();
    let origins: Vec<_> = rig.played.iter().map(|trace| trace.origin()).collect();
    assert_eq!(origins, [CORE], "the start sound's");
    rig.listening();
    rig.up(APP);
    let window = fixtures::window(3);
    let commit = move |core: &mut crate::Core| core.commit_focus_fixture(None, window);
    rig.change(commit).nothing();
    let before = rig.sent_on.len();
    assert!(before > 4, "the pool's pings and the listener's two");
    let dump = ControlInput::DumpTree {
        locations: false,
        reply: Reply::new(|_| {}),
    };
    assert_eq!(rig.step(Input::Control(dump)), ["ask 40 Read Subtree"]);
    assert_eq!(rig.sent_on.len(), before + 1, "and the dump's");
    assert!(rig.sent_on.iter().all(|trace| trace.origin() == CORE));
    let apart: BTreeSet<String> = rig.sent_on.iter().map(ToString::to_string).collect();
    assert_eq!(apart.len(), rig.sent_on.len());
}

/// A key's press, which the hook named `kb:verbatim+t`.
fn named(rig: &Rig, speech: KeySpeech) -> Press {
    let press = Key::at(rig.now).speech(speech).press();
    press.named(raised())
}

/// The gesture of the tests' key.
fn raised() -> RaisedGesture {
    RaisedGesture {
        gesture: GestureId::parse("kb:verbatim+t").expect("a gesture"),
    }
}

/// A key's line is on the trace its job runs on, and is written before
/// anything of that job's; a key that only passes begins no trace.
#[test]
fn a_gestures_line_carries_its_keys_trace() {
    let mut rig = Rig::new();
    let press = named(&rig, KeySpeech::Untouched);
    let runs = Resolved::Runs(says("command").into());
    let effects = rig
        .reducer
        .step(Input::Pressed(press, runs), rig.now)
        .into_effects();
    let place = |wanted: fn(&Effect) -> bool| effects.iter().position(wanted);
    let line = place(|effect| matches!(effect, Effect::Tell(Tell::Gesture(..))));
    let speech = place(|effect| matches!(effect, Effect::Say(_)));
    assert!(line.is_some() && line < speech, "{effects:?}");
    let press = named(&rig, KeySpeech::Untouched);
    let runs = Resolved::Runs(says("again").into());
    assert_eq!(rig.step(Input::Pressed(press, runs)), ["say again"]);
    assert_eq!(rig.gestures, [(Some(said(&rig, 0)), raised())]);
    let press = named(&rig, KeySpeech::Untouched);
    let passes = Resolved::Refused(Refused::Passes);
    rig.step(Input::Pressed(press, passes)).nothing();
    assert_eq!(rig.gestures.last(), Some(&(None, raised())));
}

/// Every effect of one piece of work answers its trace: the key's line, its
/// job's start, what the job says, what it asks a reader and the work it has
/// done, and so do a sound and a logged decision.
#[test]
fn an_effect_answers_the_trace_of_its_work() {
    let mut rig = Rig::with(&[APP]);
    let press = named(&rig, KeySpeech::Untouched);
    let command = Job::new("command", |mut cx| async move {
        cx.say("says");
        cx.call(&at(APP, 1), plan().0, |_| says("called"))
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
        let _ = cx.blocking(super::work::SOME).await;
        Ok(())
    });
    let runs = Resolved::Runs(command.into());
    let effects = rig
        .reducer
        .step(Input::Pressed(press, runs), rig.now)
        .into_effects();
    let [
        Effect::Tell(Tell::Gesture(Some(job), _)),
        Effect::Tell(Tell::Started(_)),
        Effect::Say(_),
        Effect::Send(_),
        Effect::Work(_),
    ] = effects[..]
    else {
        panic!("{effects:?}");
    };
    let answered: Vec<_> = effects.iter().map(Effect::trace).collect();
    assert_eq!(answered, [Some(job); 5]);
    let sound = Effect::Play(Sounded::fixture(Earcon::Error, job));
    let line = Effect::Tell(Tell::Decided(Some(job), Decision::Joined(Vec::new())));
    assert_eq!([sound.trace(), line.trace()], [Some(job); 2]);
}

/// The listener tells an MSAA event of `kind` on window `window`'s client
/// object, which asks for a delayed pump.
#[track_caller]
fn changes(rig: &mut Rig, kind: EventKind, window: u64) {
    rig.heard(win(kind, ids(window, objid::CLIENT, 0)))
        .nothing();
}

/// The pump runs on the oldest event it sorts, and names the others.
#[test]
fn a_pump_runs_on_its_oldest_event_and_names_the_others() {
    let mut rig = Rig::listening_with(&[APP]);
    for window in [9, 10, 11] {
        changes(&mut rig, EventKind::NameChange, window);
    }
    rig.sent_on.clear();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9, 10, 11])]);
    let [first, second, third] = rig.told[..] else {
        panic!("three events: {:?}", rig.told);
    };
    assert_eq!(rig.sent_on, [first], "the pump's work is on its trace");
    assert_eq!(joined(&rig), [(first, vec![second, third])]);
    accepts(&mut rig, &[9, 10, 11]).nothing();
    rig.ran.clear();
    rig.decided();
}

/// An event replaced before the pump is none it sorts, so the pump runs on
/// the next.
#[test]
fn a_pump_runs_on_the_event_that_replaced_its_oldest() {
    let mut rig = Rig::listening_with(&[APP]);
    changes(&mut rig, EventKind::NameChange, 9);
    changes(&mut rig, EventKind::NameChange, 9);
    rig.sent_on.clear();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(rig.sent_on, [rig.told[1]]);
    assert_eq!(joined(&rig), []);
    accepts(&mut rig, &[9]).nothing();
    rig.ran.clear();
    rig.decided();
}

/// The text of `trace`'s number.
fn number(trace: TraceId) -> u64 {
    let text = trace.to_string();
    let (_, number) = text.rsplit_once(':').expect("a number");
    number.parse().expect("a number")
}

/// Says a word from a probe: its trace's number.
#[track_caller]
fn next_number(rig: &mut Rig) -> u64 {
    assert_eq!(rig.step(Input::Probe(says("next"))), ["say next"]);
    number(rig.unsaid.last().expect("said").trace())
}

/// A focus on a menu bar asks for a pump and is refused as it arrives, so
/// the pump has no event and runs on a trace of Core's.
#[test]
fn a_pump_with_no_event_begins_a_trace_of_cores() {
    let mut rig = Rig::listening_with(&[APP]);
    let before = next_number(&mut rig);
    rig.heard(win(EventKind::MsaaFocus, ids(9, -3, 0)))
        .nothing();
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(next_number(&mut rig), before + 2, "the pump took one");
    assert_eq!(rig.decided(), ["refused MenuBar"]);
    assert_eq!(rig.logged.last().expect("the refusal").0, Some(rig.told[0]));
}

/// The last utterance's trace is Core's, and goes on from that of the first
/// utterance, as one chain names it.
#[track_caller]
fn goes_on(rig: &Rig) {
    let asked = said(rig, 0);
    let went_on = rig.unsaid.last().expect("said").trace();
    assert_ne!(went_on, asked);
    assert_eq!(went_on.origin(), CORE);
    assert_eq!(joined(rig), [(went_on, vec![asked])]);
}

/// Runs a probe that says "asks" and then does `script`.
#[track_caller]
fn asks(rig: &mut Rig, script: impl FnOnce(&mut Cx) + Send + 'static) -> Did {
    rig.does(move |cx| {
        cx.say("asks");
        script(cx);
    })
}

/// The job of an answer that came after its asker ended names the trace
/// that asked.
#[test]
fn a_late_answer_names_the_trace_that_asked() {
    let mut rig = Rig::with(&[APP]);
    let did = asks(&mut rig, |cx| {
        cx.call(&at(APP, 1), plan().0, |_| says("answered"))
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
    });
    assert_eq!(did, ["say asks", "ask 40 Activate"]);
    let did = rig.answer(APP, activated());
    assert_eq!(rig.pumped(did), ["say answered"]);
    goes_on(&rig);
}

/// So does the job of a time, queued behind the others or run ahead of
/// them.
#[test]
fn a_timers_job_names_the_trace_that_asked() {
    let mut rig = Rig::new();
    let did = asks(&mut rig, |cx| {
        cx.queue_after(DELAY, || says("due"))
            .keep(|core, due| core.features.probe.keep_due(Some(due)));
    });
    assert_eq!(did, ["say asks"]);
    assert_eq!(rig.pass(DELAY + PUMP_MAX_DELAY), ["say due"]);
    goes_on(&rig);
    let mut rig = Rig::new();
    let did = asks(&mut rig, |cx| cx.run_ahead_after(DELAY, || says("due")));
    assert_eq!(did, ["say asks"]);
    assert_eq!(rig.pass(DELAY), ["say due"]);
    goes_on(&rig);
}

/// So does the job of a mark speech reached, with the trace its utterance
/// was said on.
#[test]
fn a_marks_job_names_the_trace_its_utterance_was_said_on() {
    let mut rig = Rig::new();
    let did = rig.does(|cx| {
        let marked = Speech::at_mark(says("at mark")).then("text");
        cx.say_marked(marked)
            .keep(|core, marks| core.features.probe.keep_call(Some(marks)));
    });
    assert_eq!(did, ["say text"]);
    let did = rig.step(super::inputs::mark_reached(1, SpeechMark::FIRST, rig.now));
    assert_eq!(rig.pumped(did), ["say at mark"]);
    goes_on(&rig);
}

/// A new Core, which has stepped nothing.
fn started() -> Reducer {
    Reducer::new(Time(0), ReducerStart::of_test())
}

/// Core asks for its synthesizer before anything else, then plays the start
/// sound before anything else it plays or says.
#[test]
fn the_synthesizer_is_asked_for_first_and_then_the_start_sound() {
    let effects = started().step(Input::Time, Time(0)).into_effects();
    let [Effect::Speech(SpeechAsk::ApplySpeech { .. }), first, ..] = &effects[..] else {
        panic!("{effects:?}");
    };
    let started = matches!(first, Effect::Play(start)
        if start.earcon() == Earcon::Start && start.trace().origin() == CORE);
    assert!(started, "{effects:?}");
}

/// The trace of the error sound that `effects` are.
fn one_error(effects: &[Effect]) -> TraceId {
    let [Effect::Play(sounded)] = effects else {
        panic!("one sound: {effects:?}");
    };
    assert_eq!(sounded.earcon(), Earcon::Error);
    sounded.trace()
}

/// An error line plays one sound on an idle Core and does nothing else, so
/// that it cannot log an error in turn: on the line's trace, or with none on
/// one of Core's.
#[test]
fn an_error_line_plays_one_sound_and_nothing_else() {
    let mut rig = Rig::new();
    let line = fixtures::TRACE;
    let effects = rig
        .reducer
        .step(
            Input::Posted(Posted::ErrorLogged { line: Some(line) }),
            rig.now,
        )
        .into_effects();
    let played = one_error(&effects);
    assert_eq!(played, line);
    let effects = rig
        .reducer
        .step(Input::Posted(Posted::ErrorLogged { line: None }), rig.now)
        .into_effects();
    let played = one_error(&effects);
    assert_eq!(played.origin(), CORE);
    let peer = Peer::Listener;
    assert!(rig.reducer.serving(peer).is_some(), "Core runs on");
}
