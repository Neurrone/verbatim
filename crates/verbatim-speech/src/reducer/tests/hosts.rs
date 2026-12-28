//! The synthesizer's hosts: their starts, their ends and what they owed.

use super::*;

fn end_child(effects: &[Effect]) -> Vec<u64> {
    let ended = to_hosts(effects).into_iter().filter_map(|to| match to {
        ToHosts::EndChild { host, .. } => Some(host.0),
        ToHosts::Launch { .. } | ToHosts::ClosePipe(_) => None,
    });
    ended.collect()
}

fn running(effects: &[Effect]) -> Option<(String, Values)> {
    to_core(effects).into_iter().find_map(|to| match to {
        FromSpeech::Answer(SpeechAnswer::SpeechApplied { running, .. }) => {
            Some((running.synthesizer.0, values_of(&running.settings)))
        }
        FromSpeech::Answer(SpeechAnswer::Spoke(_)) | FromSpeech::NoSpeech(_) => None,
    })
}

fn tried(effects: &[Effect]) -> Option<Vec<(String, String)>> {
    to_core(effects).into_iter().find_map(|to| match to {
        FromSpeech::NoSpeech(tried) => {
            let tried = tried.into_iter();
            Some(tried.map(|one| (one.synthesizer.0, one.step)).collect())
        }
        FromSpeech::Answer(_) => None,
    })
}

/// The settings a host is given in `effects`.
fn given(effects: &[Effect]) -> Values {
    let given = effects.iter().filter_map(|effect| match effect {
        Effect::Host(_, ToHost::SetSetting { id, value }) => Some((id.clone(), value.clone())),
        _ => None,
    });
    given.collect()
}

/// The step of each start the plane is told failed, with its synthesizer.
fn unstarted(effects: &[Effect]) -> Vec<(String, String)> {
    let told = effects.iter().filter_map(|effect| match effect {
        Effect::Plane(ToPlane::Unstarted(one)) => {
            Some((one.synthesizer.0.clone(), one.step.clone()))
        }
        _ => None,
    });
    told.collect()
}

/// Each saved setting is given in the host's order before the first part; a
/// value refused, by its range or by the host, is told and the host's own
/// kept, and what moves with a value is taken from its answer.
#[test]
fn a_start_gives_the_saved_settings_and_answers_with_what_runs() {
    let bench = Bench::speaking();
    assert_eq!(
        running(&bench.all),
        Some(("espeak".to_owned(), values(&[("rate", 50), ("pitch", 50)])))
    );

    let mut bench = Bench::new();
    bench.say(1, "early");
    let settings = [("pitch", 400), ("rate", 70), ("gone", 1)];
    assert_eq!(
        to_hosts(&bench.apply(vec![wanted("espeak", &settings)])),
        [launch(1, "espeak")]
    );
    bench.item(ToSpeech::Launched(HostNumber(1)));
    let (effects, lines) = verbatim_test_log::logged(|| bench.read(1, vec![ready()]));
    // A refusal is logged with the value that runs.
    let runs = |lines: &[verbatim_test_log::Line]| {
        let fields = lines.iter().flat_map(|line| line.fields.clone());
        let runs = fields.filter(|(name, _)| *name == "runs");
        runs.map(|(_, value)| value).collect::<Vec<_>>()
    };
    assert_eq!(runs(&lines), ["Some(Number(50))"]);
    let refused = |effects: &[Effect]| {
        let refused = effects.iter().filter_map(|effect| match effect {
            Effect::Plane(ToPlane::SettingRefused { setting, .. }) => Some(setting.0.clone()),
            _ => None,
        });
        refused.collect::<Vec<_>>()
    };
    assert_eq!(refused(&effects), ["pitch"]);
    let set = effects.iter().filter_map(|effect| match effect {
        Effect::Host(_, ToHost::SetSetting { id, .. }) => Some(id.0.as_str()),
        _ => None,
    });
    assert_eq!(set.collect::<Vec<_>>(), ["rate"]);
    assert_eq!(running(&effects), None);
    let answer = FromHost::SettingApplied {
        refused: Some("no".to_owned()),
        values: values(&[("rate", 55), ("pitch", 45)]),
    };
    let (effects, lines) = verbatim_test_log::logged(|| bench.read(1, vec![answer]));
    assert_eq!(runs(&lines), ["Some(Number(55))"]);
    assert_eq!(refused(&effects), ["rate"]);
    let runs = values(&[("rate", 55), ("pitch", 45)]);
    assert_eq!(running(&effects), Some(("espeak".to_owned(), runs)));
    // Whoever hears from Core that speech is ready can ask the plane which
    // synthesizer runs.
    let named = Effect::Plane(ToPlane::Synthesizer(SynthId::new("espeak")));
    let named = effects.iter().position(|effect| *effect == named);
    let core = |effect: &Effect| {
        matches!(
            effect,
            Effect::Core(FromSpeech::Answer(SpeechAnswer::SpeechApplied { .. }))
        )
    };
    let core = effects.iter().position(core);
    assert!(named.is_some() && named < core, "{effects:?}");
    assert_eq!(words(&effects), said(0, "early"));
}

/// `OneCore` is too slow: eSpeak NG speaks what waited, and `OneCore`'s host
/// finishes starting, is let go of, and nothing changes over.
#[test]
fn a_synthesizer_too_slow_at_the_start_is_given_up_for_the_next() {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("onecore", &[]), wanted("espeak", &[])]);
    bench.item(ToSpeech::Launched(HostNumber(1)));
    bench.say(1, "what waited");
    let began = bench.now;
    let effects = bench.timer();
    assert_eq!(bench.now, Time(began.0 + 5 * SECOND));
    assert_eq!(to_hosts(&effects), [launch(2, "espeak")]);
    // The last has a limit of its own, from when it is tried.
    assert_eq!(bench.reducer.wake(), Some(Time(bench.now.0 + 7 * SECOND)));
    assert_eq!(words(&bench.up(2)), said(0, "what waited"));
    assert_eq!(
        running(&bench.all).map(|(synth, _)| synth),
        Some("espeak".to_owned())
    );
    bench.read(1, vec![]);
    let effects = bench.read(1, vec![ready()]);
    assert_eq!(effects, [Effect::Hosts(ToHosts::ClosePipe(HostNumber(1)))]);
    // It does not exit, so it is ended, once.
    assert_eq!(end_child(&bench.timer()), [1]);
    let exited = |host| ToSpeech::Exited {
        host: HostNumber(host),
        code: Some(0),
    };
    assert_eq!(bench.item(exited(1)), []);
    assert!(bench.reducer.state.ending.is_empty());
}

/// Each has its own time to start, from when it is tried: what the first took
/// costs the second nothing.
#[test]
fn a_synthesizers_time_to_start_does_not_count_the_one_before() {
    let mut bench = Bench::new();
    bench.apply(vec![
        wanted("one", &[]),
        wanted("onecore", &[]),
        wanted("espeak", &[]),
    ]);
    bench.later(4 * SECOND);
    let (host, why) = (HostNumber(1), "none".to_owned());
    let effects = bench.item(ToSpeech::LaunchFailed { host, why });
    assert_eq!(to_hosts(&effects), [launch(2, "onecore")]);
    assert_eq!(bench.reducer.wake(), Some(Time(bench.now.0 + 5 * SECOND)));
}

/// One given up before it was even launched is read once it is, and ended if
/// it never starts.
#[test]
fn a_host_given_up_that_never_starts_is_ended() {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("onecore", &[]), wanted("espeak", &[])]);
    bench.timer();
    bench.up(2);
    let effects = bench.item(ToSpeech::Launched(HostNumber(1)));
    assert_eq!(effects, [Effect::ReadOn(HostNumber(1))]);
    let effects = bench.timer();
    assert_eq!(bench.now, Time(SECOND + 65 * SECOND));
    let closed = ToHosts::ClosePipe(HostNumber(1));
    assert_eq!(to_hosts(&effects)[0], closed);
    assert_eq!(end_child(&effects), [1]);
    assert_eq!(bench.lost(1), []);
}

#[test]
fn with_no_synthesizer_left_core_is_told_what_was_tried() {
    let mut bench = Bench::new();
    bench.say(1, "unheard");
    bench.apply(vec![wanted("onecore", &[]), wanted("espeak", &[])]);
    let why = "no such file".to_owned();
    bench.item(ToSpeech::LaunchFailed {
        host: HostNumber(1),
        why,
    });
    bench.item(ToSpeech::Launched(HostNumber(2)));
    let effects = bench.read(2, vec![FromHost::Unavailable("no data".to_owned())]);
    let starting = |synth: &str| (synth.to_owned(), "starting".to_owned());
    assert_eq!(
        tried(&effects),
        Some(vec![starting("onecore"), starting("espeak")])
    );
    assert_eq!(
        bench.reducer.wake(),
        Some(Time(bench.now.0 + SECOND)),
        "its exit's"
    );
}

/// The last synthesizer left, lost at a setting, is started again without
/// that one and those after it.
#[test]
fn the_last_synthesizer_is_started_again_without_the_setting_it_was_lost_at() {
    let mut bench = Bench::new();
    let settings = [("rate", 70), ("pitch", 40)];
    bench.apply(vec![
        wanted("onecore", &settings),
        wanted("espeak", &settings),
    ]);
    bench.item(ToSpeech::Launched(HostNumber(1)));
    bench.read(1, vec![ready()]);
    assert_eq!(to_hosts(&bench.lost(1))[1], launch(2, "espeak"));
    bench.item(ToSpeech::Launched(HostNumber(2)));
    bench.read(2, vec![ready()]);
    bench.read(2, vec![applied(&[("rate", 70), ("pitch", 50)])]);
    let effects = bench.lost(2);
    assert_eq!(to_hosts(&effects)[1], launch(3, "espeak"));
    bench.item(ToSpeech::Launched(HostNumber(3)));
    let effects = bench.read(3, vec![ready()]);
    let set = |effect: &&Effect| matches!(effect, Effect::Host(_, ToHost::SetSetting { .. }));
    assert_eq!(effects.iter().filter(set).count(), 1, "the rate alone");
    let effects = bench.read(3, vec![applied(&[("rate", 70), ("pitch", 50)])]);
    assert!(running(&effects).is_some());
}

/// A crash as "Line 3" is synthesized, while speech is paused: nothing is cut,
/// the pause is kept, and the new host gets the values that ran and what is
/// said next.
#[test]
fn a_host_that_ends_is_replaced_for_what_is_said_next() {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("espeak", &[("rate", 70)])]);
    bench.up(1);
    bench.say(1, "Line 2");
    let long = format!("{}. Line 3", "a".repeat(997));
    bench.say(2, &long);
    bench.say(3, "Line 4");
    bench.synthesized(1, 0);
    bench.synthesized(1, 1);
    bench.read(1, vec![pcm(2, 100, 0)]);
    bench.started(0);
    let paused = bench.item(ToSpeech::TogglePause);
    assert_eq!(controls(&paused), [Control::Pause(true)]);
    let effects = bench.lost(1);
    assert_eq!(controls(&effects), []);
    let closed = ToHosts::ClosePipe(HostNumber(1));
    assert_eq!(to_hosts(&effects), [closed, launch(2, "espeak")]);
    bench.item(ToSpeech::Launched(HostNumber(2)));
    let ran = values(&[("rate", 70), ("pitch", 50)]);
    assert_eq!(given(&bench.read(2, vec![ready()])), ran);
    bench.read(2, vec![applied(&[("rate", 70), ("pitch", 50)])]);
    let effects = bench.read(2, vec![applied(&[("rate", 70), ("pitch", 50)])]);
    assert_eq!(running(&effects), None, "it answers no request");
    assert_eq!(words(&effects), said(3, "Line 4"));
    bench.synthesized(2, 3);
    assert_eq!(bench.ends(), []);
    for part in 0..4 {
        bench.finished(part);
    }
    assert_eq!(bench.ends(), [(1, true), (2, false), (3, true)]);
}

/// However a synthesis fails, what it gave plays to its end, the rest is given
/// to no host, and the utterance ends there, its last mark told as one that
/// playback skipped.
#[test]
fn a_synthesis_that_fails_plays_what_it_gave_and_is_not_tried_again() {
    type Fails = fn(&mut Bench) -> Vec<Effect>;
    let failures: [(&str, Fails); 3] = [
        ("an error", |bench| {
            bench.read(1, vec![FromHost::Failed(part(0), "no voice".to_owned())])
        }),
        ("a crash", |bench| bench.lost(1)),
        ("a hang", Bench::timer),
    ];
    for (failure, fails) in failures {
        let mut bench = Bench::speaking();
        let items = vec![mark(0), text("one "), mark(1), text("two"), mark(2)];
        bench.say_items(1, None, items);
        bench.say(2, "after");
        let first = FromHost::Mark(part(0), IndexMark::Speech(SpeechMark(0)));
        bench.read(1, vec![first, pcm(0, 100, 0)]);
        let mut effects = fails(&mut bench);
        assert_eq!(controls(&effects), [], "{failure}");
        let finish = Effect::Lane(Record::Finish {
            generation: part(0),
        });
        assert!(effects.contains(&finish), "{failure}");
        if !to_hosts(&effects).is_empty() {
            effects = bench.up(2);
        }
        assert_eq!(words(&effects), said(1, "after"), "{failure}");
        assert_eq!(to_core(&bench.marked(0, 0)), [reached(1, 0, bench.now)]);
        assert_eq!(bench.ends(), [], "{failure}");
        let ends = [reached(1, 2, bench.now), ended(1)];
        assert_eq!(to_core(&bench.finished(0)), ends, "{failure}");
        bench.finished(1);
        assert_eq!(bench.ends(), [(1, false), (2, true)], "{failure}");
    }
}

/// Words a host was given and had not come to are no failure of theirs: those
/// behind a part it hangs at, cut by a key, and those behind a setting it dies
/// at, are said by the next host.
#[test]
fn words_a_host_had_not_come_to_are_said_by_the_next() {
    let mut bench = Bench::speaking();
    bench.say(1, "hangs");
    bench.key(1);
    assert_eq!(words(&bench.say(2, "next")), said(1, "next"));
    let effects = bench.timer();
    assert_eq!(to_hosts(&effects)[1], launch(2, "espeak"));
    assert_eq!(words(&bench.up(2)), said(2, "next"));

    let mut bench = Bench::speaking();
    bench.ask(2, vec![wanted("espeak", &[("rate", 75)])], true);
    assert_eq!(words(&bench.say(1, "Rate 75")), said(0, "Rate 75"));
    bench.lost(1);
    assert_eq!(words(&bench.up(2)), said(1, "Rate 75"));
}

/// An engine that dies at a setting the start left out ends one utterance,
/// not each: the next start goes without it, and the one kept is given.
#[test]
fn a_host_lost_at_a_setting_as_it_starts_again_is_not_given_it_twice() {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("espeak", &[("rate", 70), ("pitch", 40)])]);
    let rate = || vec![applied(&[("rate", 70), ("pitch", 50)])];
    for host in [1, 2] {
        bench.item(ToSpeech::Launched(HostNumber(host)));
        bench.read(host, vec![ready()]);
        bench.read(host, rate());
        if host == 1 {
            bench.lost(1);
        }
    }
    bench.lost(2);
    bench.say(1, "one");
    bench.say(2, "two");
    bench.item(ToSpeech::Launched(HostNumber(3)));
    bench.read(3, vec![ready()]);
    bench.read(3, rate());
    let effects = bench.lost(3);
    assert_eq!(bench.ends(), [(1, false)]);
    assert_eq!(to_hosts(&effects)[1], launch(4, "espeak"));
    bench.item(ToSpeech::Launched(HostNumber(4)));
    let effects = bench.read(4, vec![ready()]);
    let set = effects.iter().filter_map(|effect| match effect {
        Effect::Host(_, ToHost::SetSetting { id, .. }) => Some(id.0.as_str()),
        _ => None,
    });
    assert_eq!(set.collect::<Vec<_>>(), ["rate"]);
    assert_eq!(words(&bench.read(4, rate())), said(0, "two"));
}

/// The machine is busy, and a start's time passes with no setting answered:
/// the next start is given every value again.
#[test]
fn a_host_too_slow_to_start_again_costs_no_setting() {
    let mut bench = Bench::new();
    let ran = [("rate", 70), ("pitch", 40)];
    bench.apply(vec![wanted("espeak", &ran)]);
    bench.up(1);
    bench.lost(1);
    bench.say(1, "one");
    bench.item(ToSpeech::Launched(HostNumber(2)));
    assert_eq!(given(&bench.read(2, vec![ready()])), values(&ran));
    let began = bench.now;
    // The first host's exit is overdue before the start is.
    bench.timer();
    let effects = bench.timer();
    assert_eq!(bench.now, Time(began.0 + 7 * SECOND));
    assert_eq!(bench.ends(), [(1, false)]);
    assert_eq!(unstarted(&effects), []);
    assert_eq!(to_hosts(&bench.say(2, "two")), [launch(3, "espeak")]);
    bench.item(ToSpeech::Launched(HostNumber(3)));
    assert_eq!(given(&bench.read(3, vec![ready()])), values(&ran));
}

/// An engine that dies at every setting costs one setting and one utterance a
/// start, each setting named, until it runs with its own values.
#[test]
fn a_host_that_dies_at_every_setting_runs_once_none_is_left() {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("espeak", &[("rate", 70), ("pitch", 40)])]);
    bench.up(1);
    bench.lost(1);
    for (id, words) in [(1, "one"), (2, "two"), (3, "three")] {
        bench.say(id, words);
    }
    let left: [(&str, &[(&str, i32)]); 2] = [
        ("rate", &[("rate", 70), ("pitch", 40)]),
        ("pitch", &[("pitch", 40)]),
    ];
    for (host, (setting, left)) in (2..).zip(left) {
        bench.item(ToSpeech::Launched(HostNumber(host)));
        assert_eq!(given(&bench.read(host, vec![ready()])), values(left));
        let (effects, lines) = verbatim_test_log::logged(|| bench.lost(host));
        assert_eq!(bench.ends(), [(host - 1, false)]);
        let step = format!("applying the setting {setting}");
        assert_eq!(unstarted(&effects), [("espeak".to_owned(), step)]);
        let left_out = lines.iter().find(|line| {
            line.kind == verbatim_log::LineKind::Warning && line.message.contains("goes without")
        });
        let left_out = left_out.expect("what is dropped is logged");
        let mut fields = left_out.fields.iter();
        assert!(
            fields.any(|(_, value)| value.contains(setting)),
            "{left_out:?}"
        );
        assert_eq!(to_hosts(&effects)[1], launch(host + 1, "espeak"));
    }
    bench.item(ToSpeech::Launched(HostNumber(4)));
    let effects = bench.read(4, vec![ready()]);
    assert_eq!(given(&effects), []);
    assert_eq!(words(&effects), said(0, "three"));
}

/// An idle host that dies is started again when there is something for it,
/// and each start that fails ends the utterance it was for.
#[test]
fn a_dead_idle_host_is_started_again_only_for_speech() {
    let mut bench = Bench::speaking();
    let closed = Effect::Hosts(ToHosts::ClosePipe(HostNumber(1)));
    assert_eq!(bench.lost(1), [closed]);
    bench.item(ToSpeech::Exited {
        host: HostNumber(1),
        code: Some(1),
    });
    assert_eq!(bench.reducer.wake(), None);
    assert_eq!(to_hosts(&bench.say(1, "one")), [launch(2, "espeak")]);
    bench.say(2, "two");
    let why = || "no memory".to_owned();
    let failed = |host| ToSpeech::LaunchFailed {
        host: HostNumber(host),
        why: why(),
    };
    assert_eq!(to_hosts(&bench.item(failed(2))), [launch(3, "espeak")]);
    assert_eq!(bench.ends(), [(1, false)]);
    let began = bench.now;
    let effects = bench.timer();
    assert_eq!(bench.now, Time(began.0 + 7 * SECOND));
    assert_eq!(
        (bench.ends(), to_hosts(&effects)),
        (vec![(2, false)], vec![])
    );
    // The utterance a host is started for is cut meanwhile: it is kept.
    bench.say(3, "three");
    bench.key(1);
    bench.up(4);
    assert_eq!(words(&bench.say(4, "four")), said(0, "four"));
}

/// The synthesizer fallen back to is given its own settings, and one with none
/// is given none.
#[test]
fn a_synthesizer_is_given_its_own_settings() {
    for own in [&[("rate", 40)][..], &[]] {
        let mut bench = Bench::new();
        bench.apply(vec![
            wanted("onecore", &[("rate", 70), ("pitch", 30)]),
            wanted("espeak", own),
        ]);
        bench.item(ToSpeech::LaunchFailed {
            host: HostNumber(1),
            why: "no such file".to_owned(),
        });
        bench.item(ToSpeech::Launched(HostNumber(2)));
        let effects = bench.read(2, vec![ready()]);
        let given = effects.iter().filter_map(|effect| match effect {
            Effect::Host(host, ToHost::SetSetting { id, value }) => {
                Some((*host, id.clone(), value.clone()))
            }
            _ => None,
        });
        let own = values(own).into_iter();
        let own = own.map(|(id, value)| (HostNumber(2), id, value));
        assert_eq!(given.collect::<Vec<_>>(), own.collect::<Vec<_>>());
    }
}

/// Each start again that fails is logged with why, whether its host could not be
/// launched or was too slow, and the plane is told of no start.
#[test]
fn a_host_that_does_not_start_again_is_logged_with_why() {
    let mut bench = Bench::speaking();
    bench.lost(1);
    bench.item(ToSpeech::Exited {
        host: HostNumber(1),
        code: Some(1),
    });
    let logs = |bench: &mut Bench, input: &mut dyn FnMut(&mut Bench) -> Vec<Effect>, why: &str| {
        let (effects, lines) = verbatim_test_log::logged(|| input(bench));
        assert_eq!(unstarted(&effects), []);
        let of = |line: &&verbatim_test_log::Line| {
            line.kind == verbatim_log::LineKind::Warning
                && line.message.contains("did not start again")
                && line.fields.iter().any(|(_, value)| value.contains(why))
        };
        assert_eq!(lines.iter().filter(of).count(), 1, "{lines:?}");
    };
    bench.say(1, "one");
    let mut refused = |bench: &mut Bench| {
        bench.item(ToSpeech::LaunchFailed {
            host: HostNumber(2),
            why: "no memory".to_owned(),
        })
    };
    logs(&mut bench, &mut refused, "no memory");
    bench.say(2, "two");
    logs(&mut bench, &mut Bench::timer, "in the time its start has");
    assert_eq!(bench.ends(), [(1, false), (2, false)]);
}

/// A synthesis that fails ends its utterance, and is logged with why on the
/// utterance's trace.
#[test]
fn a_failed_synthesis_is_logged_on_its_utterances_trace() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    let failed = FromHost::Failed(part(0), "no voice".to_owned());
    let (_, lines) = verbatim_test_log::logged(|| bench.read(1, vec![failed]));
    let of = |line: &&verbatim_test_log::Line| line.message.contains("synthesis failed");
    let line = lines.iter().find(of).expect("the failure is logged");
    assert_eq!(line.trace, Some(TRACE));
    let mut fields = line.fields.iter();
    assert!(
        fields.any(|(_, value)| value.contains("no voice")),
        "{line:?}"
    );
    bench.finished(0);
    assert_eq!(bench.ends(), [(1, false)]);
}

/// A host dies at a setting given between two pieces of a long text, and the
/// next does not start: the text ends as failed after the piece that plays,
/// and what plays in front of it is untouched.
#[test]
fn a_long_text_ends_where_its_host_does_not_start_again() {
    let mut bench = Bench::speaking();
    bench.say(1, "title");
    bench.synthesized(1, 0);
    bench.say(2, &"a".repeat(2_500));
    dies_at_a_setting_behind(&mut bench, 1);
    too_late(&mut bench);
    assert!(
        !bench
            .all
            .iter()
            .any(|effect| { matches!(effect, Effect::Control(Control::Lowest(_))) })
    );
    bench.finished(0);
    assert_eq!(bench.ends(), [(1, true)]);
    bench.finished(1);
    assert_eq!(bench.ends(), [(2, false)]);
}

/// The host gives the part `generation` whole, and dies at a setting it was
/// given behind it.
pub(super) fn dies_at_a_setting_behind(bench: &mut Bench, generation: u32) {
    bench.ask(2, vec![wanted("espeak", &[("rate", 75)])], true);
    bench.synthesized(1, generation);
    bench.lost(1);
}

/// The host that is starting runs out of time.
fn too_late(bench: &mut Bench) {
    let late = "did not start again";
    for _ in 0..3 {
        let (_, lines) = verbatim_test_log::logged(|| bench.timer());
        if lines.iter().any(|line| line.message.contains(late)) {
            return;
        }
    }
    panic!("the start is never late");
}

/// The next piece, its host still starting as the last one ends, waits in
/// front.
#[test]
fn a_piece_not_yet_made_as_the_one_before_ends_is_said_next() {
    let mut bench = Bench::speaking();
    let line = "a".repeat(1_500);
    bench.say(1, &line);
    bench.say(2, "after");
    dies_at_a_setting_behind(&mut bench, 0);
    assert_eq!(to_core(&bench.finished(0)), []);
    assert_eq!(words(&bench.up(2)), said(2, &line[..500]));
}

/// Ten seconds with a read in flight and something owed is a hang; none is
/// judged while the read is held back, or nothing is owed.
#[test]
fn a_host_is_hung_only_while_a_read_is_in_flight() {
    let mut bench = Bench::speaking();
    assert_eq!(bench.reducer.wake(), None);
    bench.later(60 * SECOND);
    bench.say(1, "one");
    let hung = Some(Time(bench.now.0 + 10 * SECOND));
    assert_eq!(bench.reducer.wake(), hung);
    bench.later(SECOND);
    while bench.reading.contains(&HostNumber(1)) {
        bench.read(1, vec![pcm(0, 60, 0)]);
    }
    bench.started(0);
    bench.item(ToSpeech::TogglePause);
    assert_eq!(bench.reducer.wake(), None, "held back");
    bench.later(60 * SECOND);
    bench.item(ToSpeech::TogglePause);
    bench.all_back();
    assert_eq!(bench.reducer.wake(), Some(Time(bench.now.0 + 10 * SECOND)));
    // A cut does not forgive it: it owes the part's end.
    bench.key(1);
    let effects = bench.timer();
    assert_eq!(to_hosts(&effects), [ToHosts::ClosePipe(HostNumber(1))]);
    assert_eq!(to_hosts(&bench.say(2, "two")), [launch(2, "espeak")]);
}

/// A message no host owes ends it.
#[test]
fn a_host_that_answers_out_of_turn_is_replaced() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    bench.say(2, "two");
    let messages = vec![pcm(0, 100, 0), done(7), done(0)];
    let effects = bench.read(1, messages);
    assert_eq!(to_hosts(&effects)[1], launch(2, "espeak"));
    assert_eq!(words(&bench.up(2)), said(1, "two"));
}

/// The write of a part to a host fails as speech is paused, with all the
/// audio held that may be: the next host's start is no audio, and is read all
/// the same.
#[test]
fn a_host_starts_again_though_no_audio_may_be_read() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    bench.say(2, "two");
    bench.say(3, "three");
    let messages = (0..17).map(|_| pcm(0, 60, 0)).chain([done(0)]);
    assert_eq!(words(&bench.read(1, messages.collect())), said(1, "two"));
    assert!(!bench.reading.contains(&HostNumber(1)), "held back");
    bench.started(0);
    bench.item(ToSpeech::TogglePause);
    assert_eq!(to_hosts(&bench.lost(1))[1], launch(2, "espeak"));
    assert_eq!(words(&bench.up(2)), said(2, "three"));
    assert!(!bench.reading.contains(&HostNumber(2)), "held back");
}

/// What waits as the last synthesizer fails ends as failed, and so does what is
/// said after it, since nothing will ever say either: a quit waits for neither.
#[test]
fn with_no_synthesizer_left_what_is_said_ends_as_failed() {
    let mut bench = Bench::new();
    bench.apply(vec![wanted("espeak", &[])]);
    bench.say(1, "waiting");
    assert_eq!(bench.ends(), [], "a host that starts may say it");
    let why = "no such file".to_owned();
    let host = HostNumber(1);
    let effects = bench.item(ToSpeech::LaunchFailed { host, why });
    assert!(tried(&effects).is_some(), "{effects:?}");
    let failed = |id| {
        (
            id,
            UtteranceEnding::Failed("no synthesizer runs".to_owned()),
        )
    };
    assert_eq!(std::mem::take(&mut bench.ended), [failed(1)]);
    bench.say(2, "later");
    assert_eq!(bench.ended, [failed(2)]);
}
