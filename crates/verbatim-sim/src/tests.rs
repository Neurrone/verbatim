/// What becomes of slow calls, in runs whose every step is given.
mod slow;

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};
use verbatim_core_rewrite::commands::Pressed;

use verbatim_core_rewrite::probe::Job;
use verbatim_core_rewrite::{Core, Cx, KeyState, Peer};
use verbatim_model::peer::batch::{Sealed, Subject};
use verbatim_model::peer::{StepFailed, Unanswered, step};
use verbatim_model::{KeySeq, Pid};

use crate::jobs::{Read, Then};
use crate::{
    Choices, Fault, PressJob, Profile, Reports, Rule, Wrong, jobs, replayed, seeded, shrunk,
};

const PLAIN: Profile = Profile {
    acts: 40,
    faults: false,
    wrong: None,
    press: None,
};
const FAULTS: Profile = Profile {
    faults: true,
    ..PLAIN
};
const LONG: Profile = Profile {
    acts: 2_000,
    ..FAULTS
};

/// The applications a run starts with.
const APPS: [Pid; 2] = [Pid(40), Pid(50)];

/// The choices that once broke a rule, each with its profile.
const fn fixed() -> &'static [(Profile, &'static str)] {
    &[
        (
            FAULTS,
            "order 0 1, script 0 0 2 12 1, shell 0 7, starts 4 5 3 6 0 0 0 0 0 0 0 6",
        ),
        (FAULTS, "ends 2 0 2, starts 1"),
    ]
}

/// Runs each seed, and fails with the shrunk choices of the first that
/// breaks a rule, as a line of [`fixed`].
fn run(test: &str, name: &str, profile: Profile, seeds: Range<u64>) -> BTreeSet<Fault> {
    let mut reached = BTreeSet::new();
    for seed in seeds {
        let ran = seeded(seed, profile);
        if let Some(broken) = &ran.broken {
            panic!(
                "seed {seed} broke {broken}\n\
                 add to fixed():\n({name}, \"{}\"),\n\
                 then run: cargo test -p verbatim-sim fixed_choices_keep_the_rules\n\
                 and: cargo test -p verbatim-sim {test}",
                shrunk(&ran, profile)
            );
        }
        reached.extend(ran.reached);
    }
    reached
}

#[test]
fn fixed_choices_keep_the_rules() {
    for (profile, choices) in fixed() {
        let choices: Choices = choices.parse().expect("a line a failure printed");
        assert_eq!(replayed(&choices, *profile).broken, None, "{choices}");
    }
}

#[test]
fn plain_runs_keep_the_rules() {
    run("plain_runs_keep_the_rules", "PLAIN", PLAIN, 0..150);
}

#[test]
fn faults_keep_the_rules_and_every_kind_is_reached() {
    let test = "faults_keep_the_rules_and_every_kind_is_reached";
    let reached = run(test, "FAULTS", FAULTS, 0..300);
    let every = [
        Fault::EndedUnready,
        Fault::EndedAsked,
        Fault::Frozen,
        Fault::Exited,
        Fault::Reused,
        Fault::Refused,
        Fault::Hung,
        Fault::Late,
        Fault::Abandoned,
        Fault::Stopped,
        Fault::Left,
        Fault::Gone,
        Fault::Together,
        Fault::Between,
        Fault::KeyDropped,
    ];
    assert_eq!(reached, BTreeSet::from(every));
}

#[test]
fn a_long_run_keeps_the_rules() {
    run("a_long_run_keeps_the_rules", "LONG", LONG, 0..3);
}

/// Whether a seed's run breaks `rule` first.
fn breaks(rule: Rule, profile: Profile) -> bool {
    let mut broken = (0..100).filter_map(|seed| seeded(seed, profile).broken);
    broken.any(|broken| broken.rule == rule)
}

#[test]
fn each_mistake_of_a_peer_or_the_shell_breaks_its_rule() {
    let found = [
        (Wrong::KeepsCancelled, Rule::SameRequests),
        (Wrong::AnswersTwice, Rule::OneEnding),
        (Wrong::LosesUtterances, Rule::Utterances),
        (Wrong::EndsUtterancesTwice, Rule::Utterances),
        (Wrong::SaysAborted, Rule::Defects),
        (Wrong::ReleasesAll, Rule::Protocol),
        (Wrong::ReleasesNothing, Rule::Leaks),
        (Wrong::KeepsUnsent, Rule::Leaks),
        (Wrong::Miscounts, Rule::Windows),
        (Wrong::Malformed, Rule::Defects),
        (Wrong::PingsItsWorker, Rule::Processes),
        (Wrong::WakesEarly, Rule::Wakes),
        (Wrong::NeverWakes, Rule::Wakes),
        (Wrong::WakesLate, Rule::DueTimes),
        (Wrong::LosesWork, Rule::Drains),
        (Wrong::StaleFront, Rule::Left),
    ];
    for (wrong, rule) in found {
        // Only a hung call is still awaited at its due time, and holds its
        // worker for long.
        let faults = matches!(wrong, Wrong::WakesLate | Wrong::PingsItsWorker);
        let wrong = Some(wrong);
        let profile = Profile {
            faults,
            wrong,
            ..PLAIN
        };
        assert!(breaks(rule, profile), "{wrong:?} never breaks {rule:?}");
    }
}

/// Acts after a slow read on what had become of `key` before it.
fn carries_across_ask(_key: KeySeq, _found: Reports) -> Job {
    Job::new("carries", |mut cx: Cx| async move {
        let state = cx.read(Core::key_state);
        let subject = Subject::Focus(Sealed::fixture());
        let (asked, _) = jobs::plan(step::Activate { subject });
        let window = jobs::at(Peer::Outpost(jobs::run(APPS[0])), 1);
        let _ = cx.ask(&window, asked).await;
        if state == Some(KeyState::Held) {
            let _ = cx.send_key();
        }
        Ok(())
    })
}

/// Acts after running what is pending on what was told before it.
fn carries_across_pending(_key: KeySeq, _found: Reports) -> Job {
    Job::new("carries", |mut cx: Cx| async move {
        let told = cx.read(|core| core.features.probe.told().len());
        cx.run_pending(&Pressed::fixture()).await;
        cx.say(format!("{told} told"));
        Ok(())
    })
}

/// Asks one application's outpost about a node of another's.
fn asks_another_peer(_key: KeySeq, found: Reports) -> Job {
    Job::new("astray", move |mut cx: Cx| async move {
        let [one, other] = APPS.map(|pid| Peer::Outpost(jobs::run(pid)));
        let read = |peer| Read {
            peer,
            window: 1,
            then: Then::Activate,
        };
        if let Some(node) = jobs::node(&mut cx, read(one), &found).await {
            let subject = (&node.node).into();
            let (asked, step) = jobs::plan(step::Activate { subject });
            let got = cx.ask(&jobs::at(other, 1), asked).await;
            let not_there = match got {
                Ok(mut got) => got.get(step).err() == Some(StepFailed::NotThere),
                Err(why) => why == Unanswered::NotThere,
            };
            if not_there {
                found.broke(Rule::Named, "another peer's node");
            }
        }
        Ok(())
    })
}

/// Says something else in every run.
fn counts_runs(_key: KeySeq, _found: Reports) -> Job {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    Job::new("counts", |mut cx: Cx| async move {
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        cx.say(format!("{run}"));
        Ok(())
    })
}

/// Panics as it runs.
fn panics(_key: KeySeq, _found: Reports) -> Job {
    Job::new("panics", |_cx: Cx| async { panic!("a job panicked") })
}

/// Never ends, and never waits.
fn never_ends(_key: KeySeq, _found: Reports) -> Job {
    Job::new("loops", |mut cx: Cx| async move {
        loop {
            cx.change(|_core| ());
        }
    })
}

#[test]
fn each_mistake_of_a_job_breaks_its_rule() {
    let found: [(PressJob, Rule); 6] = [
        (asks_another_peer, Rule::Named),
        (carries_across_ask, Rule::Carried),
        (carries_across_pending, Rule::Carried),
        (counts_runs, Rule::Determinism),
        (panics, Rule::Panics),
        (never_ends, Rule::Panics),
    ];
    for (press, rule) in found {
        let press = Some(press);
        assert!(breaks(rule, Profile { press, ..PLAIN }), "{rule:?}");
    }
}

#[test]
fn a_failing_run_shrinks_to_choices_that_replay_it() {
    let press: Option<PressJob> = Some(carries_across_ask);
    let profile = Profile { press, ..PLAIN };
    let ran = seeded(5, profile);
    let least = shrunk(&ran, profile).to_string();
    // A key press, and a read that takes as long as a key is held, after the
    // outpost's assignment and first `Ping` cross its pipe at once.
    assert_eq!(least, "script 0 12, outposts 0 0 6");
    let again: Choices = least.parse().expect("its own notation");
    let rule = replayed(&again, profile).broken.map(|broken| broken.rule);
    assert_eq!(rule, Some(Rule::Carried));
}
