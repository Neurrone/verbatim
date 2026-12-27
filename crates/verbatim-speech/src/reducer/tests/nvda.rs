//! NVDA's own cases of its speech manager
//! (`nvda/tests/unit/test_speechManager/__init__.py`, Copyright (C)
//! 2020-2025 NV Access Limited, GPL 2 or later), by what is spoken and when.
//!
//! NVDA gives its synthesizer an utterance once the one before has played;
//! Verbatim once the host has given the one before, and what is heard is the
//! same. NVDA finds what is stale as it is about to speak or reaches an
//! index; Core names it.
//!
//! Not here:
//!
//! - `test_validSpeechSpoken`, `test_simpleSpeech`, `test_invalidSpeechNotSpoken`,
//!   `test_validSpeechAfterInvalid` and both `test_invalidated_newSpeech` are
//!   cases of the tests in `queue` and `pieces`.
//! - `test_6_SPRI` to `test_9_SPRI` and both `test_13_SPRI` need priorities,
//!   which wait for the notifications' item.
//! - `test_4_profiles`, `test_5_profiles` and `test_10_SPRI_profiles` to
//!   `test_12_SPRI_profile` switch profiles in a sequence, which Verbatim has
//!   no command for: Core merges the profiles.
//! - `TestSpeechIndexComparison` is of indexes that wrap, and
//!   `TestExpectedClasses` of NVDA's own test tools.
//! - The classes named `_withCancellableSpeechEnabled` run the same cases
//!   again with stale speech dropped: Core alone reads that setting.

use super::*;

/// `test_invalidated_indexHit` (209): speech that becomes stale as it plays
/// tells its end alone, not the mark it had not reached. That it is stopped is
/// `stale_speech_alone_is_cut`'s in `queue`, and that the mark it reached is told
/// `marks_are_told_in_order_and_a_cut_utterance_tells_only_its_end`'s there.
#[test]
fn speech_that_becomes_stale_as_it_plays_tells_only_its_end() {
    let mut bench = Bench::speaking();
    bench.say_items(
        1,
        None,
        vec![text("text 1"), mark(0), text("text 2"), mark(1)],
    );
    bench.synthesized(1, 0);
    bench.marked(0, 0);
    assert_eq!(to_core(&bench.stale(&[1])), [ToCore::Ended(cores(1))]);
}

/// `test_moreSpeechOnIndexReached` (355), `test_standardSayAll` (367),
/// `test_speechNotRepeated` (461): say-all's utterances are each spoken once,
/// in order, though it says another as a mark is reached.
#[test]
fn say_alls_speech_is_not_repeated() {
    let mut bench = Bench::speaking();
    let sequence = |id: u64| vec![mark(0), text(&format!("sequence {id}")), mark(1)];
    let mut heard = Vec::new();
    for id in 1..=3 {
        heard.extend(words(&bench.say_items(id, None, sequence(id))));
    }
    for generation in 0..5 {
        heard.extend(words(&bench.synthesized(1, generation)));
        let id = u64::from(generation) + 1;
        assert_eq!(
            to_core(&bench.marked(generation, 0)),
            [reached(id, 0, bench.now)]
        );
        assert_eq!(
            to_core(&bench.marked(generation, 1)),
            [reached(id, 1, bench.now)]
        );
        if generation < 2 {
            heard.extend(words(&bench.say_items(id + 3, None, sequence(id + 3))));
        }
        bench.finished(generation);
    }
    let whole: Vec<_> = (0..5)
        .map(|at| (at, format!("sequence {}", at + 1)))
        .collect();
    assert_eq!(heard, whole);
    assert_eq!(bench.ends(), [1, 2, 3, 4, 5].map(|id| (id, true)));
}

/// `test_1` (517): text, sounds and a pitch change are one utterance, its
/// sounds at their places.
#[test]
fn sounds_and_a_pitch_change_are_spoken_in_one_utterance() {
    let mut bench = Bench::speaking();
    let items = |sounds: [SpeechItem; 2]| {
        let [first, second] = sounds;
        vec![
            text("This is some speech and then comes a "),
            first,
            text("beep. I'll speak the rest of this in a "),
            SpeechItem::Pitch(50),
            text("higher pitch. And for the finale, let's "),
            second,
            text("play a sound."),
        ]
    };
    let cue = || SpeechItem::Sound(sound());
    let effects = bench.say_items(1, None, items([cue(), cue()]));
    let place = |index| SpeechItem::Mark(IndexMark::Sound(index));
    assert_eq!(spoken(&effects), [(0, items([place(0), place(1)]))]);
}

/// `test2` (557), `test3` (579): an utterance's end inside a sequence. NVDA
/// carries a pitch change over it; Verbatim's sequence is one utterance, cut
/// only where it is long, and the pitch is carried over that.
#[test]
fn a_pitch_change_goes_on_in_the_next_part_of_a_sequence() {
    let mut bench = Bench::speaking();
    let first = format!("{}. ", "a".repeat(997));
    let whole = format!("{first}And this is the second");
    bench.say_items(1, None, vec![SpeechItem::Pitch(50), text(&whole)]);
    let second = vec![SpeechItem::Pitch(50), text("And this is the second")];
    assert_eq!(spoken(&bench.synthesized(1, 0)), [(1, second)]);
}

/// `test_redundantSequenceAfterEndUtterance` (1205): nothing follows a
/// character spoken at a raised pitch.
#[test]
fn nothing_is_spoken_after_a_character() {
    let mut bench = Bench::speaking();
    let items = vec![
        SpeechItem::Pitch(30),
        text("a"),
        SpeechItem::Pitch(0),
        mark(0),
    ];
    bench.say_items(1, None, items);
    assert_eq!(words(&bench.synthesized(1, 0)), []);
    bench.marked(0, 0);
    assert_eq!(words(&bench.finished(0)), []);
    assert_eq!(bench.ends(), [(1, true)]);
}

/// `test_nonSpokenCharacter` (1234): a character with nothing to say does not
/// hold speech up.
#[test]
fn an_utterance_of_empty_text_ends_and_speech_goes_on() {
    let mut bench = Bench::speaking();
    bench.say(1, "");
    assert_eq!(words(&bench.say(2, "next")), said(1, "next"));
    bench.finished(0);
    assert_eq!(bench.ends(), [(1, true)]);
}
