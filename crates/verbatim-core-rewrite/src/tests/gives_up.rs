//! A job that gives up with `?`, and what became of its key.

use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Missing, Results, StepOutcome, StepRefusal, Waited};
use verbatim_model::peer::{AfterKey, EndReason, NoAnswer, Outcome, Refusal, RequestNumber};

use super::{
    APP, OTHER, Rig, activated, ask, at, baseline, caret_key, caret_read, caret_watch, plan, says,
    unheld, watches,
};
use crate::machinery::driver::CHECK;
use crate::machinery::keys::RELEASE_AFTER;
use crate::probe::Job;
use crate::{Clipboard, Cx, Decision, Defect, Input, WaitPoint, WorkDone};

/// Waits in every way there is, and gives up if any wait has no answer.
async fn waits(mut cx: Cx) -> Result<(), NoAnswer> {
    cx.run_pending().await;
    let (plan, activate) = plan();
    let window = at(APP, 1);
    cx.ask(&window, plan).await?.get(activate)?;
    let from = baseline(&mut cx).await;
    let (question, watched) = AfterKey::new(caret_watch(from));
    let mut got = cx.send_key_then_ask(&window, question).await?;
    got.get(watched)?;
    cx.blocking(Clipboard::read()).await?;
    cx.say("went on");
    Ok(())
}

/// What a wait of [`waits`] is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum On {
    Question,
    Baseline,
    Watch,
    Work,
}

/// A rig whose job [`waits`] has a held key and has come to its wait for `on`.
fn waiting(on: On) -> (Rig, RequestNumber) {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.goes_to(&[1]);
    caret_key(&mut rig, waits);
    if on > On::Question {
        rig.answer(APP, activated());
    }
    if on > On::Baseline {
        rig.answer(APP, caret_read());
    }
    if on > On::Watch {
        let effect = Done::WaitForCaret(Waited::Effect);
        step(&mut rig, StepOutcome::Done(effect));
    }
    (rig, follow)
}

/// The application answers with the outcome of one step.
fn step(rig: &mut Rig, outcome: StepOutcome) {
    let steps = vec![outcome];
    rig.answer(APP, Outcome::Result(Results { steps }));
}

fn refuse(rig: &mut Rig, refusal: StepRefusal) {
    step(rig, StepOutcome::Refused(refusal));
}

/// Ends a wait, with the listener's follow given.
type End = fn(&mut Rig, RequestNumber);

/// Each way a question to a reader ends with no answer.
const UNANSWERED: [(NoAnswer, End); 15] = [
    (NoAnswer::NotThere, |rig, _| {
        rig.answer(APP, Outcome::NotThere);
    }),
    (NoAnswer::NotThere, |rig, _| {
        step(rig, StepOutcome::NotThere(Missing::Object));
    }),
    (NoAnswer::NotResponding, |rig, _| {
        rig.answer(APP, Outcome::NotResponding);
    }),
    (NoAnswer::NotResponding, |rig, _| {
        rig.pass(HANDLING_DEADLINE);
    }),
    (NoAnswer::Failed, |rig, _| step(rig, StepOutcome::Failed)),
    (NoAnswer::Left, |rig, _| {
        rig.goes_to(&[3]);
        rig.pass(CHECK * 2);
    }),
    (NoAnswer::Unsupported, |rig, _| {
        rig.answer(APP, Outcome::Refused(Refusal::Unsupported));
    }),
    (NoAnswer::Unsupported, |rig, _| {
        refuse(rig, StepRefusal::Unsupported);
    }),
    (NoAnswer::NoText, |rig, _| refuse(rig, StepRefusal::NoText)),
    (NoAnswer::NoSuchUnit, |rig, _| {
        refuse(rig, StepRefusal::NoSuchUnit);
    }),
    (NoAnswer::OutsideText, |rig, _| {
        refuse(rig, StepRefusal::OutsideText);
    }),
    (NoAnswer::Malformed, |rig, _| {
        rig.answer(APP, Outcome::Refused(Refusal::Malformed));
    }),
    (NoAnswer::Malformed, |rig, _| {
        let steps = Vec::new();
        rig.answer(APP, Outcome::Result(Results { steps }));
    }),
    (NoAnswer::ReaderEnded, |rig, _| {
        rig.step(Input::PipeEnded(rig.generation(APP)));
    }),
    (NoAnswer::WatchEnded, |rig, _| {
        rig.answer(APP, Outcome::Ended(EndReason::FollowEnded));
    }),
];

/// The other ways a caret watch does, while it is out.
const WATCH_ENDS: [(NoAnswer, End); 2] = [
    (NoAnswer::CommandWaiting, |rig, _| {
        unheld(rig, says("command"));
    }),
    (NoAnswer::FocusWaiting, |rig, follow| {
        rig.tell(follow, EventKind::UiaFocus, 1);
    }),
];

/// And the ways it does unasked, from the read before it.
const NEVER_ASKED: [(NoAnswer, End); 4] = [
    (NoAnswer::CommandWaiting, |rig, _| {
        unheld(rig, says("command"));
        rig.answer(APP, caret_read());
    }),
    (NoAnswer::FocusWaiting, |rig, follow| {
        rig.tell(follow, EventKind::UiaFocus, 1);
        rig.answer(APP, caret_read());
    }),
    (NoAnswer::KeySent, |rig, _| {
        rig.pass(RELEASE_AFTER);
        rig.answer(APP, caret_read());
    }),
    (NoAnswer::KeyNeverSent, |rig, _| {
        rig.step(Input::KeysReset);
        rig.answer(APP, caret_read());
    }),
];

/// Each way blocking work ends with no answer.
const WORK_ENDS: [(NoAnswer, End); 4] = [
    (NoAnswer::Failed, |rig, _| {
        worked(rig, Some(WorkDone::Failed));
    }),
    (NoAnswer::Malformed, |rig, _| {
        worked(rig, Some(WorkDone::Written(())));
    }),
    (NoAnswer::NotResponding, |rig, _| worked(rig, None)),
    (NoAnswer::Left, |rig, _| {
        rig.goes_to(&[3]);
        rig.pass(HANDLING_DEADLINE + CHECK);
    }),
];

fn worked(rig: &mut Rig, done: Option<WorkDone>) {
    let work = rig.work.expect("work began");
    rig.step(Input::Worked(work, done));
}

/// Why each job gave up, and where it last waited.
fn gave_up(rig: &Rig) -> Vec<(&'static str, Option<WaitPoint>, NoAnswer)> {
    let decisions = rig.decisions.iter();
    let gave_up = decisions.filter_map(|decision| match decision {
        Decision::GaveUp(job, at, why) => Some((*job, *at, *why)),
        _ => None,
    });
    gave_up.collect()
}

#[test]
fn a_job_that_gives_up_at_any_wait_sends_its_key_once_and_says_nothing() {
    // A wait refused at once waited at the call after the read that led to it.
    for (from, at, endings) in [
        (On::Question, On::Question, &UNANSWERED[..]),
        (On::Watch, On::Watch, &UNANSWERED),
        (On::Watch, On::Watch, &WATCH_ENDS),
        (On::Baseline, On::Watch, &NEVER_ASKED),
        (On::Work, On::Work, &WORK_ENDS),
    ] {
        let at = waiting(at).0.driver.dump().front();
        for (place, (why, end)) in endings.iter().enumerate() {
            let label = format!("{from:?}, ending {place}, {why:?}");
            let (mut rig, follow) = waiting(from);
            end(&mut rig, follow);
            rig.step(Input::Probe(says("next")));
            assert_eq!(gave_up(&rig), [("probe", at, *why)], "{label}");
            rig.pass(RELEASE_AFTER);
            let took = rig.took();
            let keys = took.iter().filter(|did| did.starts_with("keys"));
            let sent = usize::from(*why != NoAnswer::KeyNeverSent);
            assert_eq!(keys.count(), sent, "{label}: {took:?}");
            let said = took.iter().filter(|did| did.starts_with("say"));
            let said: Vec<_> = said.filter(|did| *did != "say command").collect();
            assert_eq!(said, ["say next"], "{label}");
            assert!(rig.idle(), "{label}");
        }
    }
}

#[test]
fn a_job_whose_waits_are_all_answered_goes_on() {
    let (mut rig, _) = waiting(On::Work);
    rig.took();
    worked(&mut rig, Some(WorkDone::Read(None)));
    assert_eq!(rig.took(), ["say went on"]);
    assert_eq!(gave_up(&rig), []);
}

#[test]
fn a_job_that_never_waited_gives_up_at_no_place() {
    let mut rig = Rig::new();
    rig.probe(|_cx| async { Err(NoAnswer::Failed) });
    assert_eq!(gave_up(&rig), [("probe", None, NoAnswer::Failed)]);
}

/// What becomes of the key before its job sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Held,
    Late,
    NeverHeld,
    Dropped,
}

const KEYS: [Key; 4] = [Key::Held, Key::Late, Key::NeverHeld, Key::Dropped];

/// Presses a key whose job runs `script`, or queues it for no key.
fn pressed<F: Future<Output = Result<(), NoAnswer>> + 'static>(
    rig: &mut Rig,
    key: Key,
    script: impl FnOnce(Cx) -> F + Send + 'static,
) {
    if key == Key::NeverHeld {
        unheld(rig, Job::new("probe", script));
    } else {
        caret_key(rig, script);
    }
}

/// And has that become of it while the job waits.
fn becomes(rig: &mut Rig, key: Key) {
    match key {
        Key::Held | Key::NeverHeld => {}
        Key::Late => rig.pass(RELEASE_AFTER),
        Key::Dropped => rig.step(Input::KeysReset),
    }
}

/// Sends its key, and again, and then reads and speaks.
async fn sends(mut cx: Cx) -> Result<(), NoAnswer> {
    cx.send_key()?;
    cx.send_key()?;
    ask(cx, APP, 1).await
}

#[test]
fn sending_a_key_fails_only_when_it_will_never_be_sent() {
    for key in KEYS {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.up(OTHER);
        rig.probe(|cx| ask(cx, OTHER, 1));
        pressed(&mut rig, key, sends);
        becomes(&mut rig, key);
        let late: &[&str] = match key {
            Key::Late => &["ask 50 Activate", "keys held 1"],
            _ => &["ask 50 Activate"],
        };
        assert_eq!(rig.took(), late, "{key:?}");
        rig.answer(OTHER, activated());
        let did: &[&str] = match key {
            Key::Held => &["say Ok(None)", "keys held 1", "ask 40 Activate"],
            Key::Late | Key::NeverHeld => &["say Ok(None)", "ask 40 Activate"],
            Key::Dropped => &["say Ok(None)"],
        };
        assert_eq!(rig.took(), did, "{key:?}");
        if key == Key::Dropped {
            let why = NoAnswer::KeyNeverSent;
            assert_eq!(gave_up(&rig), [("probe", None, why)]);
        } else {
            rig.answer(APP, activated());
            assert_eq!(rig.took(), ["say Ok(None)"], "{key:?}");
            assert_eq!(gave_up(&rig), []);
        }
        assert!(rig.idle());
    }
}

/// With a command, a focus or both waiting, the focus first.
#[test]
fn a_keys_effect_is_asked_only_of_a_key_sent_in_time_with_nothing_waiting() {
    for key in KEYS {
        for (command, focus) in [(false, false), (true, false), (false, true), (true, true)] {
            let label = format!("{key:?}, command {command}, focus {focus}");
            let mut rig = Rig::new();
            let follow = rig.listening();
            rig.up(APP);
            pressed(&mut rig, key, watches);
            if focus {
                rig.tell(follow, EventKind::UiaFocus, 1);
            }
            if command {
                unheld(&mut rig, says("command"));
            }
            becomes(&mut rig, key);
            rig.took();
            rig.answer(APP, caret_read());
            let mut did = match (key, command, focus) {
                (Key::Held, false, false) => vec!["keys held 1", "ask 40 WaitForCaret"],
                (Key::Held, true, _) => vec!["keys held 1", "say CommandWaiting"],
                (Key::Held, false, true) => vec!["keys held 1", "say FocusWaiting"],
                (Key::Late | Key::NeverHeld, ..) => vec!["say KeySent"],
                (Key::Dropped, ..) => vec!["say KeyNeverSent"],
            };
            if command {
                did.push("say command");
            }
            assert_eq!(rig.took(), did, "{label}");
        }
    }
}

/// Only a defect of the driver's loses one. Its entry ends, so its key goes.
#[test]
fn an_entry_whose_job_is_lost_is_a_defect_and_ends() {
    let mut rig = Rig::new();
    rig.up(APP);
    caret_key(&mut rig, |cx| ask(cx, APP, 1));
    rig.driver.lose_job();
    rig.defects = vec![Defect::LostJob];
    rig.step(Input::Probe(says("next")));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["keys held 1", "say next"]);
    assert_eq!(rig.defects, []);
}
