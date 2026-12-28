//! What waits and what is handed on: keys, stale speech, pauses, ends.

use super::*;

#[test]
fn each_utterance_is_handed_on_once_and_completes_once_played() {
    let mut bench = Bench::speaking();
    assert_eq!(words(&bench.say(1, "one")), said(0, "one"));
    assert_eq!(words(&bench.say(2, "two")), [], "the host owes a part");
    assert_eq!(words(&bench.synthesized(1, 0)), said(1, "two"));
    bench.synthesized(1, 1);
    let started = bench.started(0);
    assert!(started.contains(&Effect::Plane(ToPlane::Started {
        utterance: UtteranceId(1),
        trace: TRACE,
        at: bench.now,
    })));
    assert_eq!(to_core(&bench.finished(0)), [ended(1)]);
    assert_eq!(bench.finished(0), [], "a late one of a part no longer held");
    assert_eq!(bench.marked(0, 0), []);
    bench.finished(1);
    assert_eq!(bench.ends(), [(1, true), (2, true)]);
}

/// The control plane is told an end before Core, and an utterance that is
/// not Core's is told to who waits to quit.
#[test]
fn an_end_is_told_to_the_plane_then_to_who_said_it() {
    let mut bench = Bench::speaking();
    let own = UtteranceId::PIPELINE_FIRST;
    bench.say(1, "one");
    bench.say(own.0, "exiting");
    let effects = bench.asked(SpeechAsk::StopAllSpeech);
    let ends: Vec<_> = effects
        .iter()
        .filter(|effect| {
            matches!(
                effect,
                Effect::Plane(ToPlane::Ended { .. }) | Effect::Core(_) | Effect::Told(_)
            )
        })
        .collect();
    assert!(
        matches!(ends[..], [
            Effect::Plane(ToPlane::Ended { .. }),
            Effect::Core(FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Ended { .. }))),
            Effect::Plane(ToPlane::Ended { .. }),
            Effect::Told(told),
        ] if *told == own),
        "{ends:?}"
    );
    let sound = UtteranceId(own.0 + 1);
    assert_eq!(bench.item(ToSpeech::Quitting), []);
    assert_eq!(
        bench.played(Played::SoundEnded(sound)),
        [Effect::Told(sound)]
    );
}

/// Core is told no mark and no end of an utterance that is not its own.
#[test]
fn what_speech_reached_of_an_utterance_not_cores_is_not_told_to_core() {
    for (id, told) in [(UtteranceId::PIPELINE_FIRST.0, 0), (1, 3)] {
        let mut bench = Bench::speaking();
        let items = vec![text("one"), mark(3), text("two"), mark(4)];
        bench.say_items(id, None, items);
        bench.synthesized(1, 0);
        bench.started(0);
        bench.marked(0, 3);
        // The last mark is told with the end.
        bench.finished(0);
        assert_eq!(bench.ends(), [(id, true)]);
        let core = |effect: &&Effect| {
            matches!(
                effect,
                Effect::Core(FromSpeech::Answer(SpeechAnswer::Spoke(_)))
            )
        };
        assert_eq!(
            bench.all.iter().filter(core).count(),
            told,
            "{:?}",
            bench.all
        );
    }
}

/// A stop ends everything once, has the host stop at once, though it has
/// given nothing yet, and asks the next right behind.
#[test]
fn a_key_stops_everything_in_its_step() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    bench.synthesized(1, 0);
    bench.say(2, "two");
    bench.say(3, "three");
    let effects = bench.key(1);
    assert_eq!(controls(&effects), [lowest(2)]);
    assert!(effects.contains(&Effect::Host(HostNumber(1), ToHost::Cancel(part(1)))));
    assert_eq!(bench.ends(), [(1, false), (2, false), (3, false)]);
    assert_eq!(words(&bench.say(4, "four")), said(2, "four"));
    // The host's last frames of the cut part are dropped.
    let effects = bench.read(1, vec![pcm(1, 100, 0), done(1), pcm(2, 100, 0)]);
    let frames = effects.iter().filter_map(|effect| match effect {
        Effect::Lane(Record::Frames {
            generation,
            message,
            ..
        }) => Some((generation.0, *message)),
        _ => None,
    });
    assert_eq!(frames.collect::<Vec<_>>(), [(2, 2)]);
}

/// "Apples", which press 5 caused, comes after press 6's cut.
#[test]
fn speech_of_an_earlier_key_ends_unspoken_after_a_later_keys_cut() {
    let mut bench = Bench::speaking();
    bench.key(6);
    assert_eq!(
        words(&bench.say_items(1, Some(5), vec![text("Apples")])),
        []
    );
    assert_eq!(bench.ends(), [(1, false)]);
    let effects = bench.say_items(2, Some(6), vec![text("Bananas")]);
    assert_eq!(words(&effects), said(0, "Bananas"));
    // What no key caused is not judged, nor does an older key's cut, which
    // no hook posts, bring back what a newer one cut.
    bench.key(5);
    assert_eq!(bench.ends(), [(2, false)]);
    bench.say_items(3, Some(5), vec![text("Cherries")]);
    assert_eq!(bench.ends(), [(3, false)]);
    assert_eq!(words(&bench.say(4, "a focus")), said(1, "a focus"));
}

/// "Name edit" plays as the focus moves on.
#[test]
fn stale_speech_alone_is_cut() {
    let mut bench = Bench::speaking();
    bench.say(1, "Name edit");
    bench.synthesized(1, 0);
    bench.started(0);
    let effects = bench.stale(&[1, 99]);
    assert_eq!(controls(&effects), [lowest(1)]);
    assert_eq!(bench.ends(), [(1, false)]);
    assert_eq!(
        words(&bench.say(2, "Password edit")),
        said(1, "Password edit")
    );
}

/// The title plays with "File name edit" behind it, which becomes stale: the
/// title is not touched. A second stale one behind a valid one, the title
/// still playing, widens the range over the valid one, which has not begun
/// and is handed on again.
#[test]
fn stale_speech_behind_what_plays_does_not_cut_it() {
    let mut bench = Bench::speaking();
    for (part, words) in [(0, "Save As dialog"), (1, "File name edit"), (2, "valid")] {
        bench.say(u64::from(part) + 1, words);
        bench.synthesized(1, part);
    }
    bench.started(0);
    let effects = bench.stale(&[2]);
    assert_eq!(controls(&effects), [dropped(1..3)]);
    assert_eq!(words(&effects), said(3, "valid"));
    assert_eq!(bench.ends(), [(2, false)]);

    bench.synthesized(1, 3);
    bench.say(4, "stale too");
    bench.synthesized(1, 4);
    let effects = bench.stale(&[4]);
    assert_eq!(controls(&effects), [dropped(1..5)]);
    assert_eq!(words(&effects), said(5, "valid"));
    bench.synthesized(1, 5);
    assert_eq!(words(&bench.say(5, "newest")), said(6, "newest"));
    bench.synthesized(1, 6);
    for part in [0, 5, 6] {
        bench.finished(part);
    }
    assert_eq!(bench.ends(), [(4, false), (1, true), (3, true), (5, true)]);
}

/// The range in force lies below the first part held: the lowest live
/// generation covers it, before the range is replaced.
#[test]
fn a_range_below_what_is_held_is_covered_before_it_is_replaced() {
    let mut bench = Bench::speaking();
    for (id, words) in [(1, "title"), (2, "stale"), (3, "valid"), (4, "stale")] {
        bench.say(id, words);
    }
    for part in 0..4 {
        bench.synthesized(1, part);
    }
    bench.stale(&[2]);
    for part in [4, 5] {
        bench.synthesized(1, part);
    }
    bench.finished(0);
    let effects = bench.stale(&[4]);
    assert_eq!(controls(&effects), [lowest(4), dropped(5..6)]);
}

/// "Saved" is stale and plays, "Chapter two" is valid behind it.
#[test]
fn valid_speech_behind_stale_speech_is_said_once_and_whole() {
    let mut bench = Bench::speaking();
    bench.say(1, "Saved");
    bench.say(2, "Chapter two");
    bench.synthesized(1, 0);
    bench.read(1, vec![pcm(1, 100, 0)]);
    let effects = bench.stale(&[1]);
    assert_eq!(controls(&effects), [lowest(2)]);
    assert_eq!(words(&effects), said(2, "Chapter two"));
    bench.read(1, vec![done(1), pcm(2, 100, 0), done(2)]);
    bench.finished(2);
    assert_eq!(bench.ends(), [(1, false), (2, true)]);
}

#[test]
fn stale_speech_that_waits_ends_unspoken_and_what_follows_is_kept() {
    let mut bench = Bench::speaking();
    for (id, words) in [(1, "playing"), (2, "stale"), (3, "kept")] {
        bench.say(id, words);
    }
    assert_eq!(controls(&bench.stale(&[2])), []);
    assert_eq!(bench.ends(), [(2, false)]);
    assert_eq!(words(&bench.synthesized(1, 0)), said(1, "kept"));
}

#[test]
fn a_pause_holds_speech_until_resumed_and_new_speech_ends_it() {
    let mut bench = Bench::speaking();
    assert_eq!(bench.item(ToSpeech::TogglePause), [], "nothing to hold");
    bench.say(1, "held");
    let early = bench.item(ToSpeech::TogglePause);
    assert_eq!(early, [], "words about to begin are said");
    bench.started(0);
    let paused = |effects: &[Effect]| {
        let mut plane = effects.iter().filter_map(|effect| match effect {
            Effect::Plane(ToPlane::Paused { paused, .. }) => Some(*paused),
            _ => None,
        });
        (plane.next(), controls(effects))
    };
    let on = bench.item(ToSpeech::TogglePause);
    assert_eq!(paused(&on), (Some(true), vec![Control::Pause(true)]));
    // Speech is still made and handed on.
    bench.synthesized(1, 0);
    let off = bench.item(ToSpeech::TogglePause);
    assert_eq!(paused(&off), (Some(false), vec![Control::Pause(false)]));
    bench.item(ToSpeech::TogglePause);
    let effects = bench.say(2, "next");
    assert_eq!(controls(&effects), [lowest(1), Control::Pause(false)]);
    assert_eq!(words(&effects), said(1, "next"));
    assert_eq!(bench.ends(), [(1, false)]);
    // A key ends a pause, and so does its last utterance's end.
    bench.started(1);
    bench.item(ToSpeech::TogglePause);
    assert_eq!(controls(&bench.key(1)), [lowest(2), Control::Pause(false)]);
    bench.say(3, "stale");
    bench.started(2);
    bench.item(ToSpeech::TogglePause);
    assert_eq!(
        controls(&bench.stale(&[3])),
        [lowest(3), Control::Pause(false)]
    );
}

/// Shift between two utterances holds the second, also while a host starts
/// again after a line that failed. After a cut, it does nothing until words
/// begin.
#[test]
fn a_pause_between_two_utterances_holds_the_second() {
    for fails in [false, true] {
        let mut bench = Bench::speaking();
        bench.say(1, "first");
        bench.say(2, "second");
        if fails {
            bench.read(1, vec![pcm(0, 100, 0)]);
            bench.lost(1);
        } else {
            bench.synthesized(1, 0);
        }
        bench.started(0);
        bench.finished(0);
        assert_eq!(bench.ends(), [(1, !fails)]);
        let paused = bench.item(ToSpeech::TogglePause);
        assert_eq!(controls(&paused), [Control::Pause(true)], "{fails}");
        if fails {
            let second = bench.up(2);
            assert_eq!(words(&second), said(1, "second"));
            assert_eq!(controls(&second), [], "still paused");
        }
        let resumed = bench.item(ToSpeech::TogglePause);
        assert_eq!(controls(&resumed), [Control::Pause(false)]);
        // A cut, by a key or by the drop of stale speech in front.
        bench.started(1);
        if fails {
            bench.key(1);
            bench.say(3, "third");
        } else {
            bench.say(3, "third");
            bench.stale(&[2]);
        }
        let early = bench.item(ToSpeech::TogglePause);
        assert_eq!(early, [], "words about to begin are said");
        // A start of what was cut, told late, changes nothing.
        bench.started(1);
        assert_eq!(bench.item(ToSpeech::TogglePause), []);
        bench.key(2);
        assert_eq!(bench.item(ToSpeech::TogglePause), [], "nothing to hold");
    }
}

/// Once the last utterance has ended there is nothing to hold.
#[test]
fn a_pause_with_nothing_held_does_nothing() {
    let mut bench = Bench::speaking();
    bench.say(1, "only");
    bench.synthesized(1, 0);
    bench.started(0);
    bench.finished(0);
    assert_eq!(bench.item(ToSpeech::TogglePause), []);
}

/// A pause is kept by what hands speech back: stale speech dropped in front
/// of what is held.
#[test]
fn a_pause_outlives_stale_speech_dropped() {
    let mut bench = Bench::speaking();
    bench.say(1, "stale");
    bench.say(2, "valid");
    bench.started(0);
    let paused = bench.item(ToSpeech::TogglePause);
    assert_eq!(controls(&paused), [Control::Pause(true)]);
    assert_eq!(controls(&bench.stale(&[1])), [lowest(1)]);
}

/// A mark is told with the audio thread's time; the last, where playback
/// skipped it, as its utterance ends.
#[test]
fn marks_are_told_in_order_and_a_cut_utterance_tells_only_its_end() {
    let mut bench = Bench::speaking();
    let items = || vec![text("one "), mark(0), text("two "), mark(1), mark(2)];
    let effects = bench.say_items(1, None, items());
    assert_eq!(spoken(&effects), [(0, items())], "one part, marks and all");
    bench.synthesized(1, 0);
    assert_eq!(to_core(&bench.marked(0, 0)), [reached(1, 0, bench.now)]);
    let ends = [reached(1, 2, bench.now), ended(1)];
    assert_eq!(to_core(&bench.finished(0)), ends);

    bench.say_items(2, None, items());
    bench.synthesized(1, 1);
    bench.marked(1, 2);
    assert_eq!(to_core(&bench.finished(1)), [ended(2)]);

    bench.say_items(3, None, items());
    assert_eq!(to_core(&bench.key(1)), [ended(3)]);
    assert_eq!(to_core(&bench.marked(2, 0)), [], "a mark after its end");
}

/// What is taken back is given again from where the first of its parts that
/// has not played began.
#[test]
fn what_is_taken_back_is_given_again_from_the_last_place_reached() {
    let line = format!("{}{}", "a".repeat(1_000), "b".repeat(500));
    let mut bench = Bench::speaking();
    bench.say(1, "stale");
    bench.say(2, &line);
    bench.synthesized(1, 0);
    assert_eq!(words(&bench.synthesized(1, 1)), said(2, &line[1_000..]));
    assert_eq!(words(&bench.stale(&[1])), said(3, &line[..1_000]));

    let mut bench = Bench::speaking();
    bench.say(1, &line);
    super::hosts::dies_at_a_setting_behind(&mut bench, 0);
    bench.finished(0);
    assert_eq!(words(&bench.up(2)), said(2, &line[1_000..]));
}

/// The range in force is widened over a valid utterance behind it, which is
/// said once more; one whose synthesis failed is not said again, but ends as
/// failed when what it gave is taken back.
#[test]
fn a_widened_range_takes_back_what_is_valid_and_ends_what_failed() {
    let mut bench = Bench::speaking();
    let all = [
        (1, "title"),
        (2, "stale"),
        (3, "valid"),
        (4, "fails"),
        (5, "stale"),
    ];
    for (id, words) in all {
        bench.say(id, words);
    }
    bench.synthesized(1, 0);
    bench.synthesized(1, 1);
    bench.stale(&[2]);
    bench.read(1, vec![done(2), pcm(3, 100, 0), done(3)]);
    let failed = FromHost::Failed(part(4), "no voice".to_owned());
    bench.read(1, vec![pcm(4, 100, 0), failed]);
    let effects = bench.stale(&[5]);
    assert_eq!(controls(&effects), [dropped(1..6)]);
    let ended = std::mem::take(&mut bench.ended);
    let failed = UtteranceEnding::Failed("no voice".to_owned());
    let cancelled = UtteranceEnding::Cancelled;
    assert_eq!(ended, [(2, cancelled.clone()), (4, failed), (5, cancelled)]);
    bench.read(1, vec![done(5)]);
    let valid = bench.all.iter().rev().find_map(|effect| match effect {
        Effect::Host(_, ToHost::Speak { generation, .. }) => Some(*generation),
        _ => None,
    });
    assert_eq!(valid, Some(part(6)));
    bench.synthesized(1, 6);
    bench.finished(0);
    bench.finished(6);
    assert_eq!(bench.ends(), [(1, true), (3, true)]);
}

/// So is a long text's second piece that failed, behind the range a setting's
/// crash left: the first piece plays on, and the text ends as failed with it.
#[test]
fn a_failed_piece_taken_back_is_not_said_again() {
    let mut bench = Bench::speaking();
    let line = format!("{}{}", "a".repeat(1_000), "b".repeat(500));
    bench.say(1, &line);
    bench.say(2, "stale");
    super::hosts::dies_at_a_setting_behind(&mut bench, 0);
    assert_eq!(words(&bench.up(2)), said(2, &line[1_000..]));
    let failed = FromHost::Failed(part(2), "no voice".to_owned());
    bench.read(2, vec![pcm(2, 100, 0), failed]);
    assert_eq!(controls(&bench.stale(&[2])), [dropped(1..4)]);
    assert_eq!(words(&bench.read(2, vec![done(3)])), []);
    bench.finished(0);
    assert_eq!(bench.ends(), [(2, false), (1, false)]);
}

/// At most 32 parts are handed on.
#[test]
fn no_more_parts_are_handed_on_than_the_mixer_tracks() {
    let mut bench = Bench::speaking();
    for id in 1..=40 {
        bench.say(id, "x");
    }
    for part in 0..32 {
        let handed = words(&bench.read(1, vec![done(part)]));
        assert_eq!(handed.is_empty(), part == 31, "{part}");
    }
    assert_eq!(words(&bench.finished(0)), said(32, "x"));
}

/// An utterance let go of by mistake still ends, once, with a defect.
#[test]
fn an_utterance_dropped_by_mistake_ends_with_a_defect() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    bench.say(2, "two");
    drop(bench.reducer.state.queue.pop_back());
    let (effects, lines) = verbatim_test_log::logged(|| bench.step(Input::Timer));
    assert_eq!(to_core(&effects), [ended(2)]);
    let defects = lines
        .iter()
        .filter(|line| line.kind == verbatim_log::LineKind::Defect);
    assert_eq!(defects.count(), 1);
}
