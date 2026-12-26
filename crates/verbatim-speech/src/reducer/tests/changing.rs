//! Settings changed while the synthesizer runs.

use super::*;

/// Speech is asked, as Core's request `number`, for `settings` of eSpeak NG.
fn ask(bench: &mut Bench, number: u64, settings: &[(&str, i32)]) -> Vec<Effect> {
    bench.item(ToSpeech::ApplySpeech {
        request: request(number),
        asked: SynthRequest::Change(wanted("espeak", settings)),
    })
}

fn request(number: u64) -> RequestNumber {
    RequestNumber(NonZeroU64::new(number).expect("a number"))
}

/// The settings hosts are given in `effects`, each with its host.
fn given(effects: &[Effect]) -> Vec<(u64, String, SettingValue)> {
    let given = effects.iter().filter_map(|effect| match effect {
        Effect::Host(host, ToHost::SetSetting { id, value }) => {
            Some((host.0, id.0.clone(), value.clone()))
        }
        _ => None,
    });
    given.collect()
}

fn set(host: u64, id: &str, value: i32) -> (u64, String, SettingValue) {
    (host, id.to_owned(), SettingValue::Number(value))
}

/// Each request answered in `effects`, with the values that run.
fn answers(effects: &[Effect]) -> Vec<(RequestNumber, Values)> {
    let answers = to_core(effects).into_iter().filter_map(|to| match to {
        ToCore::SpeechApplied { request, running } => Some((request, running.values)),
        ToCore::Mark { .. } | ToCore::Ended(_) | ToCore::NoSpeech(_) => None,
    });
    answers.collect()
}

fn answer(number: u64, settings: &[(&str, i32)]) -> Vec<(RequestNumber, Values)> {
    vec![(request(number), values(settings))]
}

/// The host is launched, and starts.
fn begins(bench: &mut Bench, host: u64) -> Vec<Effect> {
    bench.item(ToSpeech::Launched(HostNumber(host)));
    bench.read(host, vec![ready()])
}

/// The start of `host` runs out of time, after the exits of hosts before it,
/// which ends the utterance it was for as failed.
fn too_slow(bench: &mut Bench, host: u64) {
    for _ in 0..3 {
        bench.timer();
        if let [(_, spoken)] = bench.ends()[..] {
            assert!(!spoken);
            bench.reading.remove(&HostNumber(host));
            return;
        }
    }
    panic!("the start of host {host} is never late");
}

/// The value goes to the host before the words that follow it, and is answered
/// with everything that runs and can be set. A setting not named keeps its
/// value.
#[test]
fn a_value_is_given_before_the_next_words_and_answered_once_it_runs() {
    let mut bench = Bench::speaking();
    let effects = ask(&mut bench, 2, &[("rate", 55)]);
    assert_eq!(given(&effects), [set(1, "rate", 55)]);
    assert_eq!(to_core(&effects), []);
    assert_eq!(words(&bench.say(1, "Rate 55")), said(0, "Rate 55"));
    let runs = [("rate", 55), ("pitch", 50)];
    let effects = bench.read(1, vec![applied(&runs)]);
    let [
        ToCore::SpeechApplied {
            request: of,
            running,
        },
    ] = &to_core(&effects)[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!(*of, request(2));
    assert_eq!(running.synthesizer, SynthId::new("espeak"));
    assert_eq!(running.settings.len(), 2);
    assert_eq!(running.values, values(&runs));
    let told = |effect: &Effect| matches!(effect, Effect::Plane(ToPlane::Synthesizer(_)));
    assert!(!effects.iter().any(told), "the plane knows which runs");
    bench.synthesized(1, 0);
    bench.started(0);
    bench.finished(0);
    assert_eq!(bench.ends(), [(1, true)]);
    // The next host is given what ran.
    bench.lost(1);
    bench.say(2, "two");
    let effects = begins(&mut bench, 2);
    assert_eq!(given(&effects), [set(2, "rate", 55), set(2, "pitch", 50)]);
}

/// Several quick changes: each differing value is sent, and the newest request
/// alone is answered, once every value is.
#[test]
fn of_several_requests_the_newest_is_answered_once_nothing_is_owed() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    assert_eq!(
        given(&ask(&mut bench, 3, &[("rate", 60)])),
        [set(1, "rate", 60)]
    );
    let effects = ask(&mut bench, 4, &[("pitch", 45)]);
    assert_eq!(given(&effects), [set(1, "pitch", 45)]);
    let first = bench.read(1, vec![applied(&[("rate", 55), ("pitch", 50)])]);
    assert_eq!(answers(&first), []);
    // An answer with others owed does not stand for what was asked since.
    assert_eq!(given(&ask(&mut bench, 5, &[("pitch", 45)])), []);
    let second = bench.read(1, vec![applied(&[("rate", 60), ("pitch", 50)])]);
    assert_eq!(answers(&second), []);
    let runs = [("rate", 60), ("pitch", 45)];
    let last = bench.read(1, vec![applied(&runs)]);
    assert_eq!(answers(&last), answer(5, &runs));
}

/// Up and back down before any answer: the second is sent too.
#[test]
fn a_value_put_back_before_its_answer_is_sent() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    let effects = ask(&mut bench, 3, &[("rate", 50)]);
    assert_eq!(given(&effects), [set(1, "rate", 50)]);
    let up = applied(&[("rate", 55), ("pitch", 50)]);
    let down = [("rate", 50), ("pitch", 50)];
    let effects = bench.read(1, vec![up, applied(&down)]);
    assert_eq!(answers(&effects), answer(3, &down));
}

/// A request equal to what runs sends nothing and is answered at once, though
/// the host speaks.
#[test]
fn a_request_for_what_runs_is_answered_at_once() {
    let mut bench = Bench::speaking();
    bench.say(1, "words");
    let effects = ask(&mut bench, 2, &[("rate", 50)]);
    assert_eq!(given(&effects), []);
    assert_eq!(answers(&effects), answer(2, &[("rate", 50), ("pitch", 50)]));
}

/// A change with speech under way: the part ends first, on the old value.
#[test]
fn a_change_behind_a_part_is_answered_after_it() {
    let mut bench = Bench::speaking();
    bench.say(1, "words");
    let effects = ask(&mut bench, 2, &[("rate", 55)]);
    assert_eq!(given(&effects), [set(1, "rate", 55)]);
    assert_eq!(answers(&bench.synthesized(1, 0)), []);
    let runs = [("rate", 55), ("pitch", 50)];
    let effects = bench.read(1, vec![applied(&runs)]);
    assert_eq!(answers(&effects), answer(2, &runs));
}

/// With no host, or one starting again, the value waits: none is started for
/// it alone, and the request is answered once the host has started.
#[test]
fn a_change_with_no_host_waits_for_the_words_that_start_one() {
    let mut bench = Bench::speaking();
    bench.lost(1);
    let effects = ask(&mut bench, 2, &[("rate", 55)]);
    assert_eq!((to_hosts(&effects), to_core(&effects)), (vec![], vec![]));
    // Equal to what is held, it still waits: nothing runs.
    let effects = ask(&mut bench, 3, &[("rate", 55)]);
    assert_eq!(to_core(&effects), []);
    let effects = bench.say(1, "Rate 55");
    assert_eq!(to_hosts(&effects), [launch(2, "espeak")]);
    // Being launched, then owing its `Ready`: still held.
    assert_eq!(given(&ask(&mut bench, 4, &[("rate", 60)])), []);
    bench.item(ToSpeech::Launched(HostNumber(2)));
    let effects = ask(&mut bench, 5, &[("rate", 65)]);
    assert_eq!((given(&effects), to_core(&effects)), (vec![], vec![]));
    let effects = bench.read(2, vec![ready()]);
    assert_eq!(given(&effects), [set(2, "rate", 65), set(2, "pitch", 50)]);
    // It has told its settings: it is given the next at once, and speaks once
    // it has answered all.
    let effects = ask(&mut bench, 6, &[("rate", 70)]);
    assert_eq!(given(&effects), [set(2, "rate", 70)]);
    let rate = |rate| applied(&[("rate", rate), ("pitch", 50)]);
    let effects = bench.read(2, vec![rate(65), rate(65)]);
    assert_eq!((words(&effects), answers(&effects)), (vec![], vec![]));
    let effects = bench.read(2, vec![rate(70)]);
    assert_eq!(answers(&effects), answer(6, &[("rate", 70), ("pitch", 50)]));
    assert_eq!(words(&effects), said(0, "Rate 55"));
}

/// The host crashes at the new value: its next is given it again, and answers
/// where it runs.
#[test]
fn a_host_that_crashes_once_at_a_new_value_is_followed_by_one_with_it() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    bench.say(1, "Rate 55");
    let effects = bench.lost(1);
    assert_eq!(to_hosts(&effects)[1], launch(2, "espeak"));
    assert_eq!(to_core(&effects), []);
    let effects = begins(&mut bench, 2);
    assert_eq!(given(&effects), [set(2, "rate", 55), set(2, "pitch", 50)]);
    let runs = [("rate", 55), ("pitch", 50)];
    let effects = bench.read(2, vec![applied(&runs), applied(&runs)]);
    assert_eq!(answers(&effects), answer(2, &runs));
    assert_eq!(words(&effects), said(1, "Rate 55"));
}

/// It crashes at it again as it starts: the next goes without it, and the
/// answer gives the synthesizer's own value. Asked for later, it is sent anew.
#[test]
fn a_new_value_a_host_is_lost_at_twice_is_left_out_and_answered_so() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    bench.say(1, "Rate 55");
    bench.lost(1);
    begins(&mut bench, 2);
    assert_eq!(answers(&bench.lost(2)), []);
    assert_eq!(bench.ends(), [(1, false)]);
    bench.say(2, "two");
    let effects = begins(&mut bench, 3);
    assert_eq!(given(&effects), [set(3, "pitch", 50)]);
    let runs = [("rate", 50), ("pitch", 50)];
    let effects = bench.read(3, vec![applied(&runs)]);
    assert_eq!(answers(&effects), answer(2, &runs));
    let effects = ask(&mut bench, 3, &[("rate", 55)]);
    assert_eq!(given(&effects), [set(3, "rate", 55)]);
}

/// A host starting again is lost at one value with another asked since: the
/// newer one has not been tried, so the next is given it.
#[test]
fn a_value_asked_since_is_not_left_out_for_the_one_a_host_was_lost_at() {
    let mut bench = Bench::speaking();
    bench.lost(1);
    ask(&mut bench, 2, &[("rate", 55)]);
    bench.say(1, "Rate 55");
    begins(&mut bench, 2);
    ask(&mut bench, 3, &[("rate", 60)]);
    bench.lost(2);
    bench.say(2, "Rate 60");
    let effects = begins(&mut bench, 3);
    assert_eq!(given(&effects), [set(3, "rate", 60), set(3, "pitch", 50)]);
}

/// A value refused is told, and the answer gives what runs: one out of its
/// range and one of no setting are not sent, one the host refuses comes back
/// so.
#[test]
fn a_refused_change_is_answered_with_the_drivers_value() {
    let refused = |effects: &[Effect]| {
        let refused = effects.iter().filter_map(|effect| match effect {
            Effect::Plane(ToPlane::SettingRefused { setting, .. }) => Some(setting.0.clone()),
            _ => None,
        });
        refused.collect::<Vec<_>>()
    };
    let mut bench = Bench::speaking();
    let runs = [("rate", 50), ("pitch", 50)];
    let effects = ask(&mut bench, 2, &[("rate", 400), ("gone", 1)]);
    assert_eq!(refused(&effects), ["rate", "gone"]);
    assert_eq!(given(&effects), []);
    assert_eq!(answers(&effects), answer(2, &runs));
    ask(&mut bench, 3, &[("rate", 55)]);
    let no = FromHost::SettingApplied {
        refused: Some("no".to_owned()),
        values: values(&runs),
    };
    let effects = bench.read(1, vec![no]);
    assert_eq!(refused(&effects), ["rate"]);
    assert_eq!(answers(&effects), answer(3, &runs));
}

/// A host that sends nothing with a setting owed is hung: the next is given
/// the value.
#[test]
fn a_host_hung_at_a_new_value_is_replaced() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    let closed = ToHosts::ClosePipe(HostNumber(1));
    assert_eq!(to_hosts(&bench.timer()), [closed]);
    bench.reading.remove(&HostNumber(1));
    assert_eq!(to_hosts(&bench.say(1, "Rate 55")), [launch(2, "espeak")]);
    let effects = begins(&mut bench, 2);
    assert_eq!(given(&effects)[0], set(2, "rate", 55));
}

/// The same again: no host has answered for the value, so it is left out as one
/// a host died at is, and what is said next is heard.
#[test]
fn a_new_value_hosts_hang_at_twice_is_left_out() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    bench.timer();
    bench.reading.remove(&HostNumber(1));
    bench.say(1, "Rate 55");
    begins(&mut bench, 2);
    too_slow(&mut bench, 2);
    assert_eq!(to_hosts(&bench.say(2, "two")), [launch(3, "espeak")]);
    let effects = begins(&mut bench, 3);
    assert_eq!(given(&effects), [set(3, "pitch", 50)]);
    let runs = [("rate", 50), ("pitch", 50)];
    let effects = bench.read(3, vec![applied(&runs)]);
    assert_eq!(answers(&effects), answer(2, &runs));
    assert_eq!(words(&effects), said(0, "two"));
}

/// A value first given to a host that is starting has failed once when that is
/// lost, so the next is given it too, and the one after goes without.
#[test]
fn a_new_value_first_given_to_a_starting_host_has_two_tries() {
    let mut bench = Bench::speaking();
    bench.lost(1);
    ask(&mut bench, 2, &[("rate", 55)]);
    for host in [2, 3] {
        bench.say(host, "words");
        let effects = begins(&mut bench, host);
        assert_eq!(given(&effects)[0], set(host, "rate", 55));
        bench.lost(host);
    }
    bench.say(4, "words");
    assert_eq!(given(&begins(&mut bench, 4)), [set(4, "pitch", 50)]);
}

/// A new value the host has answered is one that has run, though another is
/// still owed: a host too slow at it later costs it nothing.
#[test]
fn a_value_answered_with_another_owed_has_run() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    ask(&mut bench, 3, &[("pitch", 45)]);
    bench.read(1, vec![applied(&[("rate", 55), ("pitch", 50)])]);
    bench.lost(1);
    for host in [2, 3, 4] {
        bench.say(host, "words");
        let effects = begins(&mut bench, host);
        assert_eq!(given(&effects)[0], set(host, "rate", 55));
        too_slow(&mut bench, host);
    }
}

/// The rate was dropped with nothing left to say, so no request was answered.
/// A step of the pitch, which names the pitch alone, does not bring it back.
#[test]
fn a_value_dropped_with_no_answer_is_not_given_for_another_settings_change() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    bench.say(1, "Rate 55");
    bench.lost(1);
    begins(&mut bench, 2);
    assert_eq!(answers(&bench.lost(2)), []);
    ask(&mut bench, 3, &[("pitch", 45)]);
    bench.say(2, "Pitch 45");
    assert_eq!(given(&begins(&mut bench, 3)), [set(3, "pitch", 45)]);
    let runs = [("rate", 50), ("pitch", 45)];
    let effects = bench.read(3, vec![applied(&runs)]);
    assert_eq!(answers(&effects), answer(3, &runs));
}

/// A restart drops a value that ran, of which Core is not told. Asked for as
/// the value it had, it is given to the host.
#[test]
fn a_value_a_restart_dropped_is_given_when_asked_again() {
    let mut bench = Bench::speaking();
    bench.lost(1);
    bench.say(1, "one");
    begins(&mut bench, 2);
    bench.lost(2);
    bench.say(2, "two");
    assert_eq!(given(&begins(&mut bench, 3)), [set(3, "pitch", 50)]);
    bench.read(3, vec![applied(&[("rate", 30), ("pitch", 50)])]);
    let effects = ask(&mut bench, 2, &[("rate", 50)]);
    assert_eq!(given(&effects), [set(3, "rate", 50)]);
}

/// Words that wait behind a part when a change comes are heard with the new
/// value, given to the host ahead of them.
#[test]
fn words_not_yet_given_to_the_host_are_said_with_the_new_value() {
    let mut bench = Bench::speaking();
    assert_eq!(words(&bench.say(1, "one")), said(0, "one"));
    assert_eq!(words(&bench.say(2, "two")), []);
    let effects = ask(&mut bench, 2, &[("rate", 55)]);
    assert_eq!(given(&effects), [set(1, "rate", 55)]);
    assert_eq!(words(&effects), []);
    assert_eq!(words(&bench.synthesized(1, 0)), said(1, "two"));
}

/// A second start, whatever came of the first, and a change of another
/// synthesizer or while none runs: nothing changes, and the defect is logged.
#[test]
fn a_second_start_or_a_change_of_what_does_not_run_is_a_defect() {
    let refused = |bench: &mut Bench, asked: SynthRequest| {
        let item = ToSpeech::ApplySpeech {
            request: request(2),
            asked,
        };
        let (effects, lines) = verbatim_test_log::logged(|| bench.item(item));
        assert_eq!(to_core(&effects), []);
        assert_eq!(to_hosts(&effects), []);
        assert_eq!(given(&effects), []);
        let told = lines
            .iter()
            .filter(|line| line.message.contains("cannot change to"));
        assert_eq!(told.count(), 1, "{lines:?}");
    };
    let change = |synth| SynthRequest::Change(wanted(synth, &[("rate", 55)]));
    let start = || SynthRequest::Start {
        first: wanted("espeak", &[("rate", 55)]),
        fallbacks: Vec::new(),
        trim_leading_silence: true,
    };
    refused(&mut Bench::new(), change("espeak"));
    refused(&mut Bench::speaking(), change("onecore"));
    let mut starting = Bench::new();
    starting.apply(vec![wanted("espeak", &[])]);
    let mut failed = Bench::new();
    failed.apply(vec![wanted("espeak", &[])]);
    let why = "none".to_owned();
    let host = HostNumber(1);
    let effects = failed.item(ToSpeech::LaunchFailed { host, why });
    assert!(matches!(to_core(&effects)[..], [ToCore::NoSpeech(_)]));
    for bench in [&mut starting, &mut failed] {
        refused(bench, change("espeak"));
        refused(bench, start());
    }
    refused(&mut Bench::speaking(), start());
}
