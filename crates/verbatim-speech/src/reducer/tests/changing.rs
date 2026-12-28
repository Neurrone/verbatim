//! Settings changed while the synthesizer runs.

use super::*;

/// Speech is asked, as Core's request `number`, for eSpeak NG with `settings`,
/// which are all that Core has for it.
fn ask(bench: &mut Bench, number: u64, settings: &[(&str, i32)]) -> Vec<Effect> {
    bench.ask(number, vec![wanted("espeak", settings)], true)
}

fn request(number: u64) -> RequestNumber {
    RequestNumber(NonZeroU64::new(number).expect("a number"))
}

/// The settings hosts are given in `effects`, each with its host.
pub(super) fn given(effects: &[Effect]) -> Vec<(u64, String, SettingValue)> {
    let given = effects.iter().filter_map(|effect| match effect {
        Effect::Host(host, ToHost::SetSetting { id, value }) => {
            Some((host.0, id.0.clone(), value.clone()))
        }
        _ => None,
    });
    given.collect()
}

pub(super) fn set(host: u64, id: &str, value: i32) -> (u64, String, SettingValue) {
    (host, id.to_owned(), SettingValue::Number(value))
}

/// Each request answered in `effects`, with the values that run.
pub(super) fn answers(effects: &[Effect]) -> Vec<(RequestNumber, Values)> {
    let answers = to_core(effects).into_iter().filter_map(|to| match to {
        FromSpeech::Answer(SpeechAnswer::SpeechApplied { request, running }) => {
            Some((request, values_of(&running.settings)))
        }
        FromSpeech::Answer(SpeechAnswer::Spoke(_)) | FromSpeech::NoSpeech(_) => None,
    });
    answers.collect()
}

pub(super) fn answer(number: u64, settings: &[(&str, i32)]) -> Vec<(RequestNumber, Values)> {
    vec![(request(number), values(settings))]
}

/// One whose eSpeak NG runs at the file's rate, 70, where its own is 50.
pub(super) fn at_seventy() -> Bench {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("espeak", &[("rate", 70)])]);
    bench.up(1);
    bench
}

/// The rate `value` is asked for, as request 2, and two hosts are lost at it.
pub(super) fn loses_two_hosts_at(bench: &mut Bench, value: i32) {
    ask(bench, 2, &[("rate", value)]);
    bench.say(1, "words");
    bench.lost(1);
    assert_eq!(given(&begins(bench, 2))[0], set(2, "rate", value));
    assert_eq!(answers(&bench.lost(2)), []);
}

fn refused(effects: &[Effect]) -> Vec<String> {
    let refused = effects.iter().filter_map(|effect| match effect {
        Effect::Plane(ToPlane::SettingRefused { setting, .. }) => Some(setting.0.clone()),
        _ => None,
    });
    refused.collect()
}

/// The host refuses the value it was given, and runs `settings`.
fn refuses(settings: &[(&str, i32)]) -> FromHost {
    FromHost::SettingApplied {
        refused: Some("no".to_owned()),
        values: values(settings),
    }
}

/// The host is launched, and starts.
pub(super) fn begins(bench: &mut Bench, host: u64) -> Vec<Effect> {
    bench.item(ToSpeech::Launched(HostNumber(host)));
    bench.read(host, vec![ready()])
}

/// The start of `host` runs out of time, after the exits of hosts before it,
/// which ends the utterance it was for as failed.
pub(super) fn too_slow(bench: &mut Bench, host: u64) {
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

/// A setting whose host tells a value it cannot have is left out of what Core is
/// told, and that is logged.
#[test]
fn a_setting_told_at_a_value_it_cannot_have_is_left_out() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    let read = || bench.read(1, vec![applied(&[("rate", 55), ("pitch", 101)])]);
    let (effects, lines) = verbatim_test_log::logged(read);
    assert_eq!(answers(&effects), answer(2, &[("rate", 55)]));
    let defects = verbatim_test_log::kinds(&lines);
    assert_eq!(defects, [verbatim_log::LineKind::Defect]);
}

/// The value goes to the host before the words that follow it, and is answered
/// with everything that runs and can be set.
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
        FromSpeech::Answer(SpeechAnswer::SpeechApplied {
            request: of,
            running,
        }),
    ] = &to_core(&effects)[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!(*of, request(2));
    assert_eq!(running.synthesizer, SynthId::new("espeak"));
    assert_eq!(values_of(&running.settings), values(&runs));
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
    let effects = ask(&mut bench, 4, &[("rate", 60), ("pitch", 45)]);
    assert_eq!(given(&effects), [set(1, "pitch", 45)]);
    let first = bench.read(1, vec![applied(&[("rate", 55), ("pitch", 50)])]);
    assert_eq!(answers(&first), []);
    // An answer with others owed does not stand for what was asked since.
    assert_eq!(
        given(&ask(&mut bench, 5, &[("rate", 60), ("pitch", 45)])),
        []
    );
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

/// With the file's rate at 70, a step to 75 loses two hosts: the next is given
/// 70 again and the answer says so. A step of the pitch then changes the pitch
/// alone, and 75 chosen again is skipped until another value has been.
#[test]
fn a_new_value_two_hosts_are_lost_at_gives_way_to_the_last_that_ran() {
    let mut bench = at_seventy();
    loses_two_hosts_at(&mut bench, 75);
    assert_eq!(bench.ends(), [(1, false)]);
    bench.say(2, "two");
    let effects = begins(&mut bench, 3);
    assert_eq!(given(&effects), [set(3, "rate", 70), set(3, "pitch", 50)]);
    let runs = [("rate", 70), ("pitch", 50)];
    let effects = bench.read(3, vec![applied(&runs), applied(&runs)]);
    assert_eq!(answers(&effects), answer(2, &runs));
    assert_eq!(words(&effects), said(1, "two"));
    bench.synthesized(3, 1);
    let effects = ask(&mut bench, 3, &[("rate", 70), ("pitch", 45)]);
    assert_eq!(given(&effects), [set(3, "pitch", 45)]);
    let runs = [("rate", 70), ("pitch", 45)];
    bench.read(3, vec![applied(&runs)]);
    let effects = ask(&mut bench, 4, &[("rate", 75), ("pitch", 45)]);
    assert_eq!(given(&effects), []);
    assert_eq!(answers(&effects), answer(4, &runs));
    // Another is chosen, and then 75 is tried again.
    for (number, rate) in [(5, 80), (6, 75)] {
        let effects = ask(&mut bench, number, &[("rate", rate), ("pitch", 45)]);
        assert_eq!(given(&effects), [set(3, "rate", rate)]);
        bench.read(3, vec![applied(&[("rate", rate), ("pitch", 45)])]);
    }
}

/// The last value a host took is what is held again, though a newer one was
/// asked for before its answer; and it is no new one if asked for once more.
#[test]
fn the_last_value_a_host_took_is_the_one_held_again() {
    let mut bench = at_seventy();
    ask(&mut bench, 2, &[("rate", 72)]);
    ask(&mut bench, 3, &[("rate", 75)]);
    bench.read(1, vec![applied(&[("rate", 72), ("pitch", 50)])]);
    bench.say(1, "words");
    bench.lost(1);
    begins(&mut bench, 2);
    bench.lost(2);
    bench.say(2, "two");
    assert_eq!(given(&begins(&mut bench, 3))[0], set(3, "rate", 72));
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
/// range is not sent, one the host refuses comes back so. Named again, neither
/// is given or told of. One of no setting is ignored.
#[test]
fn a_refused_change_is_answered_with_what_runs() {
    let mut bench = Bench::speaking();
    let runs = [("rate", 50), ("pitch", 50)];
    let effects = ask(&mut bench, 2, &[("rate", 400), ("gone", 1)]);
    assert_eq!(refused(&effects), ["rate"]);
    assert_eq!(given(&effects), []);
    assert_eq!(answers(&effects), answer(2, &runs));
    let again = ask(&mut bench, 3, &[("rate", 400)]);
    assert_eq!((given(&again), refused(&again)), (vec![], vec![]));
    ask(&mut bench, 4, &[("rate", 55)]);
    let effects = bench.read(1, vec![refuses(&runs)]);
    assert_eq!(refused(&effects), ["rate"]);
    assert_eq!(answers(&effects), answer(4, &runs));
    let again = ask(&mut bench, 5, &[("rate", 55)]);
    assert_eq!((given(&again), refused(&again)), (vec![], vec![]));
    assert_eq!(answers(&again), answer(5, &runs));
}

/// A host starting again refuses the new value and has its own, 50: it is given
/// the last that ran, and speaks and is answered for once it has that. The same
/// of one that takes another value in its place.
#[test]
fn a_new_value_a_starting_host_does_not_take_gives_way_to_the_last_that_ran() {
    let own = [("rate", 50), ("pitch", 50)];
    for not_taken in [refuses(&own), applied(&own)] {
        let mut bench = at_seventy();
        bench.lost(1);
        ask(&mut bench, 2, &[("rate", 75)]);
        bench.say(1, "words");
        begins(&mut bench, 2);
        let effects = bench.read(2, vec![not_taken, applied(&own)]);
        assert_eq!(given(&effects), [set(2, "rate", 70)]);
        assert_eq!((words(&effects), answers(&effects)), (vec![], vec![]));
        let runs = [("rate", 70), ("pitch", 50)];
        let effects = bench.read(2, vec![applied(&runs)]);
        assert_eq!(answers(&effects), answer(2, &runs));
        assert_eq!(words(&effects), said(0, "words"));
        assert_eq!(given(&ask(&mut bench, 3, &[("rate", 75)])), []);
    }
}

/// A setting no longer named goes back to the synthesizer's own value, as after
/// a dialog's cancel where the file has none.
#[test]
fn a_setting_no_longer_named_goes_back_to_its_own_value() {
    let mut bench = at_seventy();
    ask(&mut bench, 2, &[("rate", 70), ("pitch", 20)]);
    bench.read(1, vec![applied(&[("rate", 70), ("pitch", 20)])]);
    let effects = ask(&mut bench, 3, &[("rate", 70)]);
    assert_eq!(given(&effects), [set(1, "pitch", 50)]);
    let effects = ask(&mut bench, 4, &[]);
    assert_eq!(given(&effects), [set(1, "rate", 50)]);
}

/// Trimming that differs is used from the next part on, and sends the host
/// nothing.
#[test]
fn trimming_changed_is_used_by_the_next_part() {
    let mut bench = Bench::speaking();
    let heard = |bench: &mut Bench, id: u64, generation: u32| {
        bench.say(id, "words");
        let effects = bench.read(1, vec![pcm(generation, 10, 240)]);
        let audio = |effect: &Effect| matches!(effect, Effect::Lane(Record::Frames { .. }));
        let audio = effects.iter().any(audio);
        bench.read(1, vec![done(generation)]);
        audio
    };
    assert!(!heard(&mut bench, 1, 0), "silence is left out");
    let effects = bench.ask(2, vec![wanted("espeak", &[])], false);
    assert_eq!(given(&effects), []);
    assert_eq!(answers(&effects), answer(2, &[("rate", 50), ("pitch", 50)]));
    assert!(heard(&mut bench, 2, 1), "silence is heard");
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
    assert_eq!(given(&effects), [set(3, "rate", 50), set(3, "pitch", 50)]);
    let runs = [("rate", 50), ("pitch", 50)];
    let effects = bench.read(3, vec![applied(&runs), applied(&runs)]);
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
    let effects = begins(&mut bench, 4);
    assert_eq!(given(&effects), [set(4, "rate", 50), set(4, "pitch", 50)]);
}

/// A new value the host has answered is one that has run, though another is
/// still owed: a host too slow at it later costs it nothing.
#[test]
fn a_value_answered_with_another_owed_has_run() {
    let mut bench = Bench::speaking();
    ask(&mut bench, 2, &[("rate", 55)]);
    ask(&mut bench, 3, &[("rate", 55), ("pitch", 45)]);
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
/// A step of the pitch names it again, which does not bring it back.
#[test]
fn a_value_dropped_with_no_answer_is_not_given_for_another_settings_change() {
    let mut bench = at_seventy();
    loses_two_hosts_at(&mut bench, 75);
    ask(&mut bench, 3, &[("rate", 75), ("pitch", 45)]);
    bench.say(2, "Pitch 45");
    let effects = begins(&mut bench, 3);
    assert_eq!(given(&effects), [set(3, "rate", 70), set(3, "pitch", 45)]);
    let runs = [("rate", 70), ("pitch", 45)];
    let effects = bench.read(3, vec![applied(&runs), applied(&runs)]);
    assert_eq!(answers(&effects), answer(3, &runs));
}

/// A restart drops a value that ran, for the synthesizer's own. Core is not
/// told, and names it at every later change: it is skipped until another has
/// been asked for.
#[test]
fn a_value_a_restart_dropped_is_not_given_again() {
    let mut bench = at_seventy();
    bench.lost(1);
    bench.say(1, "one");
    begins(&mut bench, 2);
    bench.lost(2);
    bench.say(2, "two");
    assert_eq!(given(&begins(&mut bench, 3)), [set(3, "pitch", 50)]);
    let own = [("rate", 50), ("pitch", 50)];
    bench.read(3, vec![applied(&own)]);
    let effects = ask(&mut bench, 2, &[("rate", 70)]);
    assert_eq!(given(&effects), []);
    assert_eq!(answers(&effects), answer(2, &own));
    for (number, rate) in [(3, 75), (4, 70)] {
        let effects = ask(&mut bench, number, &[("rate", rate)]);
        assert_eq!(given(&effects), [set(3, "rate", rate)]);
    }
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

/// Core asks nothing while a synthesizer is being started or once none could:
/// nothing changes, and the defect is logged.
#[test]
fn a_request_with_no_synthesizer_running_is_a_defect() {
    let refused = |bench: &mut Bench| {
        let (effects, lines) = verbatim_test_log::logged(|| ask(bench, 2, &[("rate", 55)]));
        assert_eq!(effects, []);
        let told = lines
            .iter()
            .filter(|line| line.message.contains("no synthesizer running"));
        assert_eq!(told.count(), 1, "{lines:?}");
    };
    let mut starting = Bench::new();
    starting.apply(vec![wanted("espeak", &[])]);
    refused(&mut starting);
    let mut failed = Bench::new();
    failed.apply(vec![wanted("espeak", &[])]);
    let why = "none".to_owned();
    let host = HostNumber(1);
    let effects = failed.item(ToSpeech::LaunchFailed { host, why });
    assert!(matches!(to_core(&effects)[..], [FromSpeech::NoSpeech(_)]));
    refused(&mut failed);
}
