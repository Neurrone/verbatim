//! A job that gives up with `?`, and what became of its key.

use crate::commands::Pressed;
use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Missing, Results, StepOutcome, StepRefusal, Waited};
use verbatim_model::peer::{
    AbortedBy, EndReason, Outcome, Refusal, RequestNumber, StepFailed, Unanswered,
};

use super::{
    APP, Did, OTHER, Rig, activated, ask, at, baseline, caret_key, caret_read, caret_watch, plan,
    says, unheld, watches,
};
use crate::machinery::driver::CHECK;
use crate::machinery::keys::RELEASE_AFTER;
use crate::probe::Job;
use crate::{
    Clipboard, Cx, Decision, Defect, GaveUp, Input, KeyEffect, Peer, WaitPoint, WorkDone,
    WorkFailed,
};

/// Waits in every way there is, and gives up if any wait has no answer.
async fn waits(mut cx: Cx) -> Result<(), GaveUp> {
    cx.run_pending(&Pressed::fixture()).await;
    let (plan, activate) = plan();
    let window = at(APP, 1);
    cx.ask(&window, plan).await?.get(activate)?;
    let from = baseline(&mut cx).await;
    let focus = cx
        .read(|core| core.focus().node())
        .expect("a focus is committed");
    let (question, watched) = focus.after_key(caret_watch(from));
    let mut got = cx.send_key_then_ask(question).await?;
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
    rig.focus_app();
    assert_eq!(caret_key(&mut rig, waits), ["ask 40 Activate"]);
    if on > On::Question {
        assert_eq!(rig.answer(APP, activated()), ["ask 40 Caret"]);
    }
    if on > On::Baseline {
        let watched = ["keys held 1", "ask 40 WaitForCaret"];
        assert_eq!(rig.answer(APP, caret_read()), watched);
    }
    if on > On::Watch {
        let effect = Done::WaitForCaret(Waited::Effect);
        let worked = step(&mut rig, StepOutcome::Done(effect));
        assert_eq!(worked, ["work ReadClipboard"]);
    }
    (rig, follow)
}

/// The application answers with the outcome of one step.
#[track_caller]
fn step(rig: &mut Rig, outcome: StepOutcome) -> Did {
    let steps = vec![outcome];
    rig.answer(APP, Outcome::Result(Results { steps }))
}

#[track_caller]
fn refuse(rig: &mut Rig, refusal: StepRefusal) -> Did {
    step(rig, StepOutcome::Refused(refusal))
}

/// Ends a wait, with the listener's follow given.
type End = fn(&mut Rig, RequestNumber) -> Did;

/// What an ending and the job queued after it do, but for the key the job
/// releases as it gives up.
type Said = &'static [&'static str];

/// The job queued after the ending speaks, and nothing else is done.
const NEXT: Said = &["say next"];

/// A request given up for its time or its window is cancelled first.
const WITHDRAWN: Said = &["cancel 40 Withdrawn", "say next"];

/// Why a question to a reader has no answer: its request, or its step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fails {
    Request(Unanswered),
    Step(StepFailed),
}

/// Each way a question to a reader ends with no answer.
const UNANSWERED: [(Fails, End, Said); 15] = [
    (
        Fails::Request(Unanswered::NotThere),
        |rig, _| rig.answer(APP, Outcome::NotThere),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::NotThere),
        |rig, _| step(rig, StepOutcome::NotThere(Missing::Object)),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::NotResponding),
        |rig, _| rig.answer(APP, Outcome::NotResponding),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::NotResponding),
        |rig, _| rig.pass(HANDLING_DEADLINE),
        WITHDRAWN,
    ),
    (
        Fails::Step(StepFailed::Failed),
        |rig, _| step(rig, StepOutcome::Failed),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::Left),
        |rig, _| {
            rig.goes_to(&[3]);
            rig.pass(CHECK * 2)
        },
        WITHDRAWN,
    ),
    (
        Fails::Request(Unanswered::Malformed),
        |rig, _| rig.answer(APP, Outcome::Refused(Refusal::Unsupported)),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::Unsupported)),
        |rig, _| refuse(rig, StepRefusal::Unsupported),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::NoText)),
        |rig, _| refuse(rig, StepRefusal::NoText),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::NoSuchUnit)),
        |rig, _| refuse(rig, StepRefusal::NoSuchUnit),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::OutsideText)),
        |rig, _| refuse(rig, StepRefusal::OutsideText),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::Malformed),
        |rig, _| rig.answer(APP, Outcome::Refused(Refusal::Malformed)),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::Malformed),
        |rig, _| {
            let steps = Vec::new();
            rig.answer(APP, Outcome::Result(Results { steps }))
        },
        NEXT,
    ),
    (
        Fails::Request(Unanswered::ReaderEnded),
        |rig, _| {
            let mut ended = rig.step(Input::PipeEnded(rig.generation(APP)));
            assert_eq!(ended.lines.remove(0), "close gone");
            ended
        },
        // The ended outpost's replacement is asked for at the next wake.
        &["say next", "open 40", "launch Outpost"],
    ),
    (
        Fails::Request(Unanswered::Malformed),
        |rig, _| rig.answer(APP, Outcome::Ended(EndReason::FollowEnded)),
        NEXT,
    ),
];

/// The other ways a caret watch does, while it is out.
const WATCH_ENDS: [(KeyEffect, End, Said); 2] = [
    (
        KeyEffect::Ended(AbortedBy::Command),
        |rig, _| unheld(rig, says("command")),
        &["say command", "cancel 40 Withdrawn", "say next"],
    ),
    (
        KeyEffect::Ended(AbortedBy::Focus),
        |rig, follow| {
            rig.tell(follow, EventKind::UiaFocus, 1)
                .and(focus_gone(rig))
        },
        &[
            "ask Listener Read Ancestors",
            "cancel 40 Withdrawn",
            "say next",
        ],
    ),
];

/// And the ways it does unasked, from the read before it, whose key is
/// released by the ending.
const NEVER_ASKED: [(KeyEffect, End, Said); 4] = [
    (
        KeyEffect::Ended(AbortedBy::Command),
        |rig, _| unheld(rig, says("command")).and(rig.answer(APP, caret_read())),
        &["keys held 1", "say command", "say next"],
    ),
    (
        KeyEffect::Ended(AbortedBy::Focus),
        |rig, follow| {
            let told = rig.tell(follow, EventKind::UiaFocus, 1);
            told.and(rig.answer(APP, caret_read())).and(focus_gone(rig))
        },
        &["keys held 1", "ask Listener Read Ancestors", "say next"],
    ),
    (
        KeyEffect::KeySent,
        |rig, _| rig.pass(RELEASE_AFTER).and(rig.answer(APP, caret_read())),
        &["keys held 1", "say next"],
    ),
    (
        KeyEffect::NeverSent,
        |rig, _| {
            rig.step(Input::KeysReset)
                .and(rig.answer(APP, caret_read()))
        },
        NEXT,
    ),
];

/// Each way blocking work ends with no answer.
const WORK_ENDS: [(WorkFailed, End, Said); 4] = [
    (
        WorkFailed::Failed,
        |rig, _| worked(rig, Some(WorkDone::Failed)),
        NEXT,
    ),
    (
        WorkFailed::Malformed,
        |rig, _| worked(rig, Some(WorkDone::Written(()))),
        NEXT,
    ),
    (WorkFailed::NotStarted, |rig, _| worked(rig, None), NEXT),
    (
        WorkFailed::Left,
        |rig, _| {
            rig.goes_to(&[3]);
            rig.pass(HANDLING_DEADLINE + CHECK)
        },
        &["abandon work", "say next"],
    ),
];

#[track_caller]
fn worked(rig: &mut Rig, done: Option<WorkDone>) -> Did {
    let work = rig.work.expect("work began");
    rig.step(Input::Worked(work, done))
}

/// The focus job that ended the caret watch reads the focus's element,
/// which is gone, and gives up.
#[track_caller]
fn focus_gone(rig: &mut Rig) -> Did {
    rig.answer(Peer::Listener, Outcome::NotThere)
}

/// Why each job but the focus job gave up, and where it last waited.
fn gave_up(rig: &Rig) -> Vec<(&'static str, Option<WaitPoint>, GaveUp)> {
    let decisions = rig.decisions.iter();
    let gave_up = decisions.filter_map(|decision| match decision {
        Decision::GaveUp(job, at, why) if *job != "focus" => Some((*job, *at, *why)),
        _ => None,
    });
    gave_up.collect()
}

/// A call's endings, each with what the job gives up for.
type Endings = Vec<(GaveUp, End, Said)>;

/// Each call's endings, as the job gives up for them.
fn endings() -> [(On, On, Endings); 5] {
    let asked = UNANSWERED.map(|(fails, end, did)| match fails {
        Fails::Request(why) => (GaveUp::from(why), end, did),
        Fails::Step(why) => (GaveUp::from(why), end, did),
    });
    let after_key = UNANSWERED.map(|(fails, end, did)| match fails {
        Fails::Request(why) => (GaveUp::from(KeyEffect::Unanswered(why)), end, did),
        Fails::Step(why) => (GaveUp::from(why), end, did),
    });
    let effects = |ends: &[(KeyEffect, End, Said)]| {
        let ends = ends.iter();
        ends.map(|(why, end, did)| (GaveUp::from(*why), *end, *did))
            .collect()
    };
    let work = WORK_ENDS.map(|(why, end, did)| (GaveUp::from(why), end, did));
    // A wait refused at once waited at the call after the read that led to it.
    [
        (On::Question, On::Question, asked.to_vec()),
        (On::Watch, On::Watch, after_key.to_vec()),
        (On::Watch, On::Watch, effects(&WATCH_ENDS)),
        (On::Baseline, On::Watch, effects(&NEVER_ASKED)),
        (On::Work, On::Work, work.to_vec()),
    ]
}

/// A question's job releases its key as it gives up; the others sent it
/// before their wait, or their ending releases it.
#[test]
fn a_job_that_gives_up_at_any_wait_sends_its_key_once_and_says_nothing() {
    for (from, at, endings) in endings() {
        let at = waiting(at).0.driver.dump().front();
        for (place, (why, end, did)) in endings.iter().enumerate() {
            let label = format!("{from:?}, ending {place}, {why:?}");
            let (mut rig, follow) = waiting(from);
            let ended = end(&mut rig, follow);
            let next = ended.and(rig.step(Input::Probe(says("next"))));
            assert_eq!(gave_up(&rig), [("probe", at, *why)], "{label}");
            let passed = next.and(rig.pass(RELEASE_AFTER));
            let released = (from == On::Question).then_some("keys held 1");
            let did: Vec<_> = released.into_iter().chain(did.iter().copied()).collect();
            assert_eq!(passed, did, "{label}");
            assert!(rig.idle(), "{label}");
        }
    }
}

#[test]
fn a_job_whose_waits_are_all_answered_goes_on() {
    let (mut rig, _) = waiting(On::Work);
    let worked = worked(&mut rig, Some(WorkDone::Read(None)));
    assert_eq!(worked, ["say went on"]);
    assert_eq!(gave_up(&rig), []);
}

#[test]
fn a_job_that_never_waited_gives_up_at_no_place() {
    let mut rig = Rig::new();
    let failed = GaveUp::from(StepFailed::Failed);
    rig.probe(move |_cx| async move { Err(failed) }).nothing();
    assert_eq!(gave_up(&rig), [("probe", None, failed)]);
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
#[track_caller]
fn pressed<F: Future<Output = Result<(), GaveUp>> + 'static>(
    rig: &mut Rig,
    key: Key,
    script: impl FnOnce(Cx) -> F + Send + 'static,
) -> Did {
    if key == Key::NeverHeld {
        unheld(rig, Job::new("probe", script))
    } else {
        caret_key(rig, script)
    }
}

/// And has that become of it while the job waits.
#[track_caller]
fn becomes(rig: &mut Rig, key: Key) -> Did {
    match key {
        // Nothing is done to it.
        Key::Held | Key::NeverHeld => rig.done(),
        Key::Late => rig.pass(RELEASE_AFTER),
        Key::Dropped => rig.step(Input::KeysReset),
    }
}

/// Sends its key, and again, and then reads and speaks.
async fn sends(mut cx: Cx) -> Result<(), GaveUp> {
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
        assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
        pressed(&mut rig, key, sends).nothing();
        let late: &[&str] = match key {
            Key::Late => &["keys held 1"],
            _ => &[],
        };
        assert_eq!(becomes(&mut rig, key), late, "{key:?}");
        let did: &[&str] = match key {
            Key::Held => &["say Ok(None)", "keys held 1", "ask 40 Activate"],
            Key::Late | Key::NeverHeld => &["say Ok(None)", "ask 40 Activate"],
            Key::Dropped => &["say Ok(None)"],
        };
        assert_eq!(rig.answer(OTHER, activated()), did, "{key:?}");
        if key == Key::Dropped {
            let why = GaveUp::from(crate::NeverSent);
            assert_eq!(gave_up(&rig), [("probe", None, why)]);
        } else {
            assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"], "{key:?}");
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
            rig.focus_app();
            assert_eq!(pressed(&mut rig, key, watches), ["ask 40 Caret"]);
            if focus {
                rig.tell(follow, EventKind::UiaFocus, 1).nothing();
            }
            if command {
                unheld(&mut rig, says("command")).nothing();
            }
            let late: &[&str] = match key {
                Key::Late => &["keys held 1"],
                _ => &[],
            };
            assert_eq!(becomes(&mut rig, key), late, "{label}");
            let mut took = rig.answer(APP, caret_read());
            let mut did = match (key, command, focus) {
                (Key::Held, false, false) => vec!["keys held 1", "ask 40 WaitForCaret"],
                (Key::Held, true, _) => vec!["keys held 1", "say Ended(Command)"],
                (Key::Held, false, true) => vec!["keys held 1", "say Ended(Focus)"],
                (Key::Late | Key::NeverHeld, ..) => vec!["say KeySent"],
                (Key::Dropped, ..) => vec!["say NeverSent"],
            };
            if focus {
                // The focus job, which came first, reads the focus's element,
                // which is gone.
                did.push("ask Listener Read Ancestors");
                took.push(focus_gone(&mut rig));
            }
            if command {
                did.push("say command");
            }
            assert_eq!(took, did, "{label}");
        }
    }
}

/// Only a defect of the driver's loses one. Its entry ends, so its key goes.
#[test]
fn an_entry_whose_job_is_lost_is_a_defect_and_ends() {
    let mut rig = Rig::new();
    rig.up(APP);
    assert_eq!(
        caret_key(&mut rig, |cx| ask(cx, APP, 1)),
        ["ask 40 Activate"]
    );
    rig.driver.lose_job();
    rig.defects = vec![Defect::LostJob];
    rig.step(Input::Probe(says("next"))).nothing();
    assert_eq!(rig.answer(APP, activated()), ["keys held 1", "say next"]);
    assert_eq!(rig.defects, []);
}
