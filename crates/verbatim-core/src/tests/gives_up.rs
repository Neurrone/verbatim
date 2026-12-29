//! A job that gives up with `?`, and what became of its key.

use crate::Drain;
use crate::commands::Pressed;
use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{Missing, StepOutcome, StepRefusal};
use verbatim_protocol::peer::{Outcome, StepFailed, Unanswered};

use super::inputs::TIMED_OUT;

use super::effects::{at, plan};
use super::inputs::{
    activated, ask, baseline, caret_key, caret_read, caret_step, says, unheld, watches,
};
use super::rig::{Did, Rig};
use super::{APP, OTHER};
use crate::machinery::keys::RELEASE_AFTER;
use crate::machinery::reducer::CHECK;
use crate::probe::Job;
use crate::{Cx, Decision, GaveUp, Input, KeyEffect, Peer, WorkDone, WorkFailed, WorkLeft};

/// Waits in every way there is, and gives up if any wait has no answer.
async fn waits(mut cx: Cx) -> Result<(), GaveUp> {
    cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
    let (plan, activate) = plan();
    let window = at(APP, 1);
    cx.ask(&window, plan).await?.get(activate)?;
    let from = baseline(&mut cx).await;
    let focus = cx
        .read(|core| core.focus().node())
        .expect("a focus is committed");
    let _ = from;
    cx.send_caret_key()?;
    let mut question = focus.plan();
    let caret = question
        .about_text(caret_step)
        .expect("the focus has a text");
    cx.caret_pass(question).await?.get(caret)?;
    cx.blocking(super::work::SOME).await??;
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
fn waiting(on: On) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    rig.goes_to(&[1]);
    rig.focus_app();
    assert_eq!(caret_key(&mut rig, waits), ["ask 40 Activate"]);
    if on > On::Question {
        assert_eq!(rig.answer(APP, activated()), ["ask 40 Caret"]);
    }
    if on > On::Baseline {
        let watched = ["keys held 1", "ask 40 Caret"];
        assert_eq!(rig.answer(APP, caret_read()), watched);
    }
    if on > On::Watch {
        let worked = rig.answer(APP, caret_read());
        assert_eq!(worked, [super::work::BEGUN]);
    }
    rig
}

/// The application answers with the outcome of one step.
#[track_caller]
fn step(rig: &mut Rig, outcome: StepOutcome) -> Did {
    let steps = vec![outcome];
    rig.answer(APP, super::inputs::answered(steps))
}

#[track_caller]
fn refuse(rig: &mut Rig, refusal: StepRefusal) -> Did {
    step(rig, StepOutcome::Refused(refusal))
}

/// Ends a wait.
type End = fn(&mut Rig) -> Did;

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
const UNANSWERED: [(Fails, End, Said); 14] = [
    (
        Fails::Request(Unanswered::NotThere),
        |rig| rig.answer(APP, Outcome::NotThere),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::NotThere),
        |rig| step(rig, StepOutcome::NotThere(Missing::Object)),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::NotResponding),
        |rig| rig.answer(APP, Outcome::NotResponding),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::NotResponding),
        |rig| rig.pass(HANDLING_DEADLINE),
        WITHDRAWN,
    ),
    (
        Fails::Step(StepFailed::Failed(TIMED_OUT)),
        |rig| step(rig, StepOutcome::Failed(TIMED_OUT)),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::Left),
        |rig| {
            rig.goes_to(&[3]);
            rig.pass(CHECK * 2)
        },
        WITHDRAWN,
    ),
    (
        Fails::Request(Unanswered::Malformed),
        |rig| rig.answer(APP, Outcome::Refused),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::Unsupported)),
        |rig| refuse(rig, StepRefusal::Unsupported),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::NoText)),
        |rig| refuse(rig, StepRefusal::NoText),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::NoSuchUnit)),
        |rig| refuse(rig, StepRefusal::NoSuchUnit),
        NEXT,
    ),
    (
        Fails::Step(StepFailed::Refused(StepRefusal::OutsideText)),
        |rig| refuse(rig, StepRefusal::OutsideText),
        NEXT,
    ),
    (
        Fails::Request(Unanswered::Malformed),
        |rig| {
            let steps = Vec::new();
            rig.answer(APP, super::inputs::answered(steps))
        },
        NEXT,
    ),
    (
        Fails::Request(Unanswered::ReaderEnded),
        |rig| {
            let mut ended = rig.step(Input::PipeEnded(rig.generation(APP)));
            assert_eq!(ended.lines.remove(0), "close gone");
            ended
        },
        // The ended outpost's replacement is asked for at the next wake.
        &["say next", "open 40", "launch Outpost"],
    ),
    (
        // A request whose work failed in its reader.
        Fails::Request(Unanswered::ReaderEnded),
        |rig| rig.answer(APP, Outcome::Ended),
        NEXT,
    ),
];

/// The other ways a caret watch does, while it is out.
const WATCH_ENDS: [(KeyEffect, End, Said); 1] = [(
    KeyEffect::Withdrawn,
    |rig| unheld(rig, says("command")),
    &["say command", "cancel 40 Withdrawn", "say next"],
)];

/// And the ways it does unasked, from the read before it, whose key is
/// released by the ending.
const NEVER_ASKED: [(KeyEffect, End, Said); 3] = [
    (
        KeyEffect::Withdrawn,
        |rig| unheld(rig, says("command")).and(rig.answer(APP, caret_read())),
        &["keys held 1", "say command", "say next"],
    ),
    (
        KeyEffect::KeySent,
        |rig| rig.pass(RELEASE_AFTER).and(rig.answer(APP, caret_read())),
        &["keys held 1", "say next"],
    ),
    // The switch away that dropped the key runs at the next pump.
    (
        KeyEffect::NeverSent,
        |rig| {
            let dropped = super::keys::switch_away(rig).and(rig.answer(APP, caret_read()));
            let pumped = dropped.and(rig.pass(crate::machinery::pump::PUMP_MAX_DELAY));
            pumped.and(super::drain::accepts(rig, &[9]))
        },
        &[
            "work Acceptance([WindowHandle(9)])",
            "stop all speech",
            "say SecureDesktop",
            "say next",
        ],
    ),
];

/// How blocking work ended with no answer.
#[derive(Clone, Copy)]
enum WorkEnd {
    Failed(WorkFailed),
    Left,
}

/// Each way blocking work ends with no answer.
const WORK_ENDS: [(WorkEnd, End, Said); 3] = [
    (
        WorkEnd::Failed(WorkFailed::Failed),
        |rig| worked(rig, Err(WorkFailed::Failed)),
        NEXT,
    ),
    (
        WorkEnd::Failed(WorkFailed::Malformed),
        |rig| worked(rig, super::work::ANOTHERS),
        NEXT,
    ),
    (
        WorkEnd::Left,
        |rig| {
            rig.goes_to(&[3]);
            rig.pass(HANDLING_DEADLINE + CHECK)
        },
        NEXT,
    ),
];

#[track_caller]
fn worked(rig: &mut Rig, done: Result<WorkDone, WorkFailed>) -> Did {
    let work = rig.work.expect("work began");
    rig.step(Input::worked(work, done))
}

/// The focus job that ended the caret watch reads the focus's element,
/// which is gone, and gives up.
#[track_caller]
fn focus_gone(rig: &mut Rig) -> Did {
    rig.answer(Peer::Listener, Outcome::NotThere)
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
    let work = WORK_ENDS.map(|(why, end, did)| match why {
        WorkEnd::Failed(why) => (GaveUp::from(why), end, did),
        WorkEnd::Left => (GaveUp::from(WorkLeft), end, did),
    });
    // A wait refused at once waited at the call after the read that led to it.
    [
        (On::Question, On::Question, asked.to_vec()),
        (On::Watch, On::Watch, after_key.to_vec()),
        (On::Watch, On::Watch, effects(&WATCH_ENDS)),
        (On::Baseline, On::Watch, effects(&NEVER_ASKED)),
        (On::Work, On::Work, work.to_vec()),
    ]
}

/// What an ending logs before and after its job gives up, by the place of
/// its group in `endings` and its place in the group: a request the user
/// left, answered malformed or whose reader ended, and a caret pass a
/// command aborted.
fn logged(group: usize, place: usize) -> (&'static [&'static str], &'static [&'static str]) {
    const READER_ENDED: &[&str] = &[
        "ended 40.1",
        "watch by request 2 of 40.1 ended Unanswered(ReaderEnded)",
    ];
    const EXITED: &[&str] = &["exited 40.1 Deliberate(PipeClosed)"];
    match (group, place) {
        (0, 5) => (&["left request 3 of 40.1"], &[]),
        (1, 5) => (&["left request 5 of 40.1"], &[]),
        (4, 2) => (&["left work 1"], &[]),
        (0 | 1, 6) => (&["malformed 40.1 Some(Kind)"], &[]),
        (0 | 1, 11) => (&["malformed 40.1 Some(StepCount)"], &[]),
        (0 | 1, 12) => (READER_ENDED, EXITED),
        (2, 0) => (&["aborted request 5 of 40.1"], &[]),
        (3, 0) => (
            &["aborted a request never sent, after request 4 of 40.1"],
            &[],
        ),
        _ => (&[], &[]),
    }
}

/// A question's job releases its key as it gives up; the others sent it
/// before their wait, or their ending releases it.
#[test]
fn a_job_that_gives_up_at_any_wait_sends_its_key_once_and_says_nothing() {
    for (group, (from, at, endings)) in endings().into_iter().enumerate() {
        let at = waiting(at).reducer.dump().front();
        for (place, (why, end, did)) in endings.iter().enumerate() {
            let label = format!("{from:?}, ending {place}, {why:?}");
            let mut rig = waiting(from);
            let ended = end(&mut rig);
            let next = ended.and(rig.step(Input::Probe(says("next"))));
            let gave_up = rig.lines(&[Decision::GaveUp("probe", at, *why)]);
            let (before, after) = logged(group, place);
            let logged = [before, &[gave_up[0].as_str()], after].concat();
            // The outpost whose reader ended is logged as ended once it exits.
            let exited = after == ["exited 40.1 Deliberate(PipeClosed)"];
            let ended: &[&str] = if exited {
                &["40 Deliberate(PipeClosed)"]
            } else {
                &[]
            };
            assert_eq!(rig.decided(), logged, "{label}");
            assert_eq!(rig.ended(), ended, "{label}");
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
    let mut rig = waiting(On::Work);
    let worked = worked(&mut rig, super::work::DONE);
    assert_eq!(worked, ["say went on"]);
    assert_eq!(rig.decided(), [""; 0]);
}

#[test]
fn a_job_that_never_waited_gives_up_at_no_place() {
    let mut rig = Rig::new();
    let failed = GaveUp::from(StepFailed::Failed(TIMED_OUT));
    rig.probe(move |_cx| async move { Err(failed) }).nothing();
    assert_eq!(
        rig.decided(),
        rig.lines(&[Decision::GaveUp("probe", None, failed)])
    );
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
        Key::Dropped => super::keys::switch_away(rig),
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
        let mut rig = Rig::listening_with(&[APP, OTHER]);
        assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
        pressed(&mut rig, key, sends).nothing();
        let late: &[&str] = match key {
            Key::Late => &["keys held 1"],
            Key::Held | Key::NeverHeld | Key::Dropped => &[],
        };
        assert_eq!(becomes(&mut rig, key), late, "{key:?}");
        let did: &[&str] = match key {
            Key::Held => &["say Ok(None)", "keys held 1", "ask 40 Activate"],
            Key::Late | Key::NeverHeld => &["say Ok(None)", "ask 40 Activate"],
            Key::Dropped => &["say Ok(None)", "work Acceptance([WindowHandle(9)])"],
        };
        assert_eq!(rig.answer(OTHER, activated()), did, "{key:?}");
        if key == Key::Dropped {
            // The switch away that dropped it runs first.
            let switched = super::drain::accepts(&mut rig, &[9]);
            assert_eq!(switched, super::drain::SWITCHED);
            let why = GaveUp::from(crate::NeverSent);
            assert_eq!(
                rig.decided(),
                rig.lines(&[Decision::GaveUp("probe", None, why)])
            );
        } else {
            assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"], "{key:?}");
            assert_eq!(rig.decided(), [""; 0]);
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
            let mut rig = Rig::listening_with(&[APP]);
            rig.focus_app();
            assert_eq!(pressed(&mut rig, key, watches), ["ask 40 Caret"]);
            if focus {
                rig.tell(EventKind::UiaFocus, 1).nothing();
            }
            if command {
                unheld(&mut rig, says("command")).nothing();
            }
            let late: &[&str] = match key {
                Key::Late => &["keys held 1"],
                Key::Held | Key::NeverHeld | Key::Dropped => &[],
            };
            assert_eq!(becomes(&mut rig, key), late, "{label}");
            let mut took = rig.answer(APP, caret_read());
            let mut did = match (key, command, focus) {
                (Key::Held, false, false) => vec!["keys held 1", "ask 40 Caret"],
                (Key::Held, true, _) => vec!["keys held 1", "say Withdrawn"],
                // A focus waits for the pass's answer.
                (Key::Held, false, true) => vec!["keys held 1", "ask 40 Caret", "say Ok(())"],
                (Key::Late | Key::NeverHeld, ..) => vec!["say KeySent"],
                (Key::Dropped, ..) => vec!["say NeverSent"],
            };
            if (key, command, focus) == (Key::Held, false, true) {
                took.push(rig.answer(APP, caret_read()));
            }
            // The switch away that dropped the key joined the front, so it
            // runs before what waits.
            if key == Key::Dropped && (command || focus) {
                did.push("work Acceptance([WindowHandle(9)])");
                did.extend(super::drain::SWITCHED);
                took.push(super::drain::accepts(&mut rig, &[9]));
            }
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
            // A held key's pass is aborted by a command, which is taken
            // before the queued focus job; that job gives up on the gone
            // element.
            let aborted = match (key, command, focus) {
                (Key::Held, true, _) => {
                    Some("aborted a request never sent, after request 3 of 40.1")
                }
                _ => None,
            };
            let gave_up =
                focus.then_some("gave up focus after waiting: GaveUp(Unanswered(NotThere))");
            let logged: Vec<_> = aborted.into_iter().chain(gave_up).collect();
            assert_eq!(rig.decided(), logged, "{label}");
        }
    }
}
