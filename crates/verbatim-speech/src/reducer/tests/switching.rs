//! Another synthesizer than the one that runs, asked for first in the list. The
//! one before is next in it, so that it is started again if the new one fails.

use super::changing::{answer, answers, at_seventy, begins, given, loses_two_hosts_at, set};
use super::*;

/// Core's request `number`: `OneCore` with a pitch of 60, or else eSpeak NG at
/// the file's rate.
fn switch(bench: &mut Bench, number: u64) -> Vec<Effect> {
    let list = vec![
        wanted("onecore", &[("pitch", 60)]),
        wanted("espeak", &[("rate", 70)]),
    ];
    bench.ask(number, list, true)
}

fn switch_back(bench: &mut Bench, number: u64, rate: i32) -> Vec<Effect> {
    let list = vec![
        wanted("espeak", &[("rate", rate)]),
        wanted("onecore", &[("pitch", 60)]),
    ];
    bench.ask(number, list, true)
}

fn closed(host: u64) -> ToHosts {
    ToHosts::ClosePipe(HostNumber(host))
}

/// The place in `effects` of the first that `is` says.
fn place(effects: &[Effect], is: impl Fn(&Effect) -> bool) -> usize {
    effects.iter().position(is).expect("one")
}

fn launch_fails(bench: &mut Bench, host: u64) -> Vec<Effect> {
    let (host, why) = (HostNumber(host), "none".to_owned());
    bench.item(ToSpeech::LaunchFailed { host, why })
}

/// What plays and what waits end, then the old host's pipe is closed, and then
/// the new one is launched. It starts with its own settings, and what is said
/// meanwhile waits for it.
#[test]
fn a_switch_ends_speech_and_the_old_host_before_it_starts_the_new() {
    let mut bench = at_seventy();
    bench.say(1, "plays");
    bench.say(2, "waits");
    let effects = switch(&mut bench, 2);
    assert_eq!(bench.ends(), [(1, false), (2, false)]);
    assert_eq!(to_hosts(&effects), [closed(1), launch(2, "onecore")]);
    let ended = |effect: &Effect| matches!(effect, Effect::Plane(ToPlane::Ended { .. }));
    let host = |effect: &Effect| matches!(effect, Effect::Hosts(_));
    let last = effects.iter().rposition(ended).expect("one ended");
    assert!(last < place(&effects, host));
    assert_eq!(words(&bench.say(3, "after")), []);
    let effects = begins(&mut bench, 2);
    assert_eq!(given(&effects), [set(2, "pitch", 60)]);
    let runs = [("rate", 50), ("pitch", 60)];
    let effects = bench.read(2, vec![applied(&runs)]);
    assert_eq!(answers(&effects), answer(2, &runs));
    let told = Effect::Plane(ToPlane::Synthesizer(SynthId::new("onecore")));
    assert!(effects.contains(&told));
    assert_eq!(words(&effects), said(1, "after"));
}

/// The new one does not start: the one before does again, with its settings,
/// and the answer names it.
#[test]
fn a_switch_that_fails_starts_the_one_before_again() {
    let mut bench = at_seventy();
    switch(&mut bench, 2);
    bench.say(1, "words");
    let effects = launch_fails(&mut bench, 2);
    assert_eq!(to_hosts(&effects), [launch(3, "espeak")]);
    // It is the last left, with the last one's time.
    let due = Some(Time(bench.now.0 + 7 * SECOND));
    let exits = Some(Time(bench.now.0 + SECOND));
    assert_eq!(bench.reducer.wake(), exits, "the old host's exit");
    bench.item(ToSpeech::Exited {
        host: HostNumber(1),
        code: Some(0),
    });
    assert_eq!(bench.reducer.wake(), due);
    let effects = begins(&mut bench, 3);
    assert_eq!(given(&effects), [set(3, "rate", 70)]);
    let runs = [("rate", 70), ("pitch", 50)];
    let effects = bench.read(3, vec![applied(&runs)]);
    let answered = to_core(&effects).into_iter().find_map(|to| match to {
        FromSpeech::Answer(SpeechAnswer::SpeechApplied { running, .. }) => {
            Some(running.synthesizer.0)
        }
        _ => None,
    });
    assert_eq!(answered.as_deref(), Some("espeak"));
    assert_eq!(answers(&effects), answer(2, &runs));
    assert_eq!(words(&effects), said(0, "words"));
}

/// The one before, started again as the last left, is lost at its saved rate:
/// it runs without it, and later requests that name the rate do not give it.
#[test]
fn the_one_before_lost_at_a_saved_setting_runs_without_it() {
    let mut bench = at_seventy();
    switch(&mut bench, 2);
    launch_fails(&mut bench, 2);
    begins(&mut bench, 3);
    let effects = bench.lost(3);
    assert_eq!(to_hosts(&effects), [closed(3), launch(4, "espeak")]);
    let effects = begins(&mut bench, 4);
    assert_eq!(given(&effects), []);
    let own = [("rate", 50), ("pitch", 50)];
    assert_eq!(answers(&effects), answer(2, &own));
    let effects = switch_back(&mut bench, 3, 70);
    assert_eq!(given(&effects), []);
    assert_eq!(answers(&effects), answer(3, &own));
}

/// A value left out stays so through a switch away and back, where Core still
/// names it; and so it does where the value started with is another, since no
/// one has chosen one.
#[test]
fn a_value_left_out_stays_so_through_a_switch_away_and_back() {
    for (names, given_then) in [(75, vec![]), (70, vec![set(5, "rate", 70)])] {
        let mut bench = at_seventy();
        loses_two_hosts_at(&mut bench, 75);
        bench.say(2, "words");
        bench.up(3);
        switch(&mut bench, 3);
        bench.up(4);
        switch_back(&mut bench, 4, names);
        let effects = begins(&mut bench, 5);
        assert_eq!(given(&effects), given_then);
        for _ in given_then {
            bench.read(5, vec![applied(&[("rate", 70), ("pitch", 50)])]);
        }
        assert_eq!(given(&switch_back(&mut bench, 5, 75)), []);
    }
}

/// A switch while the host that ran is starting again: one still being launched
/// has no pipe, so it is closed once it has started, and any other is closed
/// at once.
#[test]
fn a_switch_while_the_host_starts_again_lets_it_go() {
    let mut bench = at_seventy();
    bench.lost(1);
    bench.say(1, "words");
    assert_eq!(to_hosts(&switch(&mut bench, 2)), [launch(3, "onecore")]);
    assert_eq!(bench.ends(), [(1, false)]);
    let effects = bench.item(ToSpeech::Launched(HostNumber(2)));
    assert_eq!(effects, [Effect::ReadOn(HostNumber(2))]);
    assert_eq!(to_hosts(&bench.read(2, vec![ready()])), [closed(2)]);

    for told in [false, true] {
        let mut bench = at_seventy();
        bench.lost(1);
        bench.say(1, "words");
        bench.item(ToSpeech::Launched(HostNumber(2)));
        if told {
            bench.read(2, vec![ready()]);
        }
        let effects = switch(&mut bench, 2);
        assert_eq!(to_hosts(&effects), [closed(2), launch(3, "onecore")]);
    }
    // With no host, there is none to let go of.
    let mut bench = at_seventy();
    bench.lost(1);
    assert_eq!(to_hosts(&switch(&mut bench, 2)), [launch(2, "onecore")]);
}

/// All in the list fail: Core is told of each, as at a start.
#[test]
fn a_switch_in_which_all_fail_is_no_speech() {
    let mut bench = at_seventy();
    switch(&mut bench, 2);
    launch_fails(&mut bench, 2);
    let effects = launch_fails(&mut bench, 3);
    let [FromSpeech::NoSpeech(tried)] = &to_core(&effects)[..] else {
        panic!("{effects:?}");
    };
    let tried: Vec<_> = tried.iter().map(|one| one.synthesizer.0.as_str()).collect();
    assert_eq!(tried, ["onecore", "espeak"]);
}
