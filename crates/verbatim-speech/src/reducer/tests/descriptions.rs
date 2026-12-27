//! A character's delayed description: an utterance behind the character's own
//! that begins with a break, by each thing that can come while it is silent.

use super::device::pushed;
use super::*;

/// What a description is said as.
fn described(description: &str) -> Vec<SpeechItem> {
    let milliseconds = 1_000;
    vec![SpeechItem::Break { milliseconds }, text(description)]
}

/// "b" and its description are said as `key` came, and the host has given "b",
/// as the part 0, and nothing yet of the description, the part 1.
fn silent() -> Bench {
    let mut bench = Bench::speaking();
    bench.key(1);
    assert_eq!(
        spoken(&bench.say_items(1, Some(1), vec![SpeechItem::Character('b')])),
        [(0, vec![SpeechItem::Character('b')])]
    );
    assert_eq!(bench.say_items(2, Some(1), described("Bravo")), []);
    let next = bench.synthesized(1, 0);
    assert_eq!(spoken(&next), [(1, described("Bravo"))]);
    bench.started(0);
    bench.finished(0);
    assert_eq!(bench.ends(), [(1, true)]);
    bench
}

/// The silence of the break is played, though the character's own is not.
#[test]
fn a_descriptions_pause_is_played() {
    let mut bench = Bench::speaking();
    bench.say_items(1, None, vec![SpeechItem::Character('b')]);
    bench.say_items(2, None, described("Bravo"));
    assert_eq!(pushed(&mut bench, 1, 0), [(1, 440), (2, 0)]);
    assert_eq!(pushed(&mut bench, 1, 1), [(0, 0), (1, 0), (2, 0)]);
}

/// Only a break before every word has the silence before it kept: one after a
/// word, or none, leaves it out.
#[test]
fn a_break_after_a_word_keeps_no_silence_before_it() {
    let pause = || SpeechItem::Break { milliseconds: 100 };
    let raised = vec![SpeechItem::Pitch(30), pause(), text("Bravo")];
    let mut bench = Bench::speaking();
    for (items, kept) in [
        (raised, true),
        (vec![text("b"), pause(), text("Bravo")], false),
        (vec![SpeechItem::Character('b'), pause()], false),
    ] {
        let named = format!("{items:?}");
        let part = bench.reducer.state.next.0;
        bench.say_items(u64::from(part) + 1, None, items);
        let first = pushed(&mut bench, 1, part).first().copied();
        assert_eq!(first, Some(if kept { (0, 0) } else { (1, 440) }), "{named}");
    }
}

/// The next key during the pause ends the description unheard, and what that
/// key has said is asked for at once.
#[test]
fn a_key_during_the_pause_ends_the_description() {
    let mut bench = silent();
    bench.read(1, vec![pcm(1, 100, 100)]);
    bench.started(1);
    assert_eq!(controls(&bench.key(2)), [lowest(2)]);
    assert_eq!(bench.ends(), [(2, false)]);
    let next = bench.say_items(3, Some(2), vec![SpeechItem::Character('c')]);
    assert_eq!(spoken(&next), [(2, vec![SpeechItem::Character('c')])]);
}

/// Shift during the pause holds it where it is, and the second Shift goes on
/// from there: nothing is asked of the host again.
#[test]
fn a_pause_of_speech_holds_the_descriptions_pause() {
    let mut bench = silent();
    bench.read(1, vec![pcm(1, 100, 100)]);
    bench.started(1);
    let held = bench.item(ToSpeech::TogglePause);
    assert_eq!(controls(&held), [Control::Pause(true)]);
    bench.later(SECOND);
    let resumed = bench.item(ToSpeech::TogglePause);
    assert_eq!(controls(&resumed), [Control::Pause(false)]);
    let rest = bench.read(1, vec![pcm(1, 300, 0), done(1)]);
    assert_eq!((spoken(&held), spoken(&resumed)), (vec![], vec![]));
    assert_eq!(spoken(&rest), []);
    bench.finished(1);
    assert_eq!(bench.ends(), [(2, true)]);
}

/// What is said during the pause with no key, as a focus change is, waits until
/// the description is said (`speak`, `nvda/source/speech/manager.py`).
#[test]
fn speech_that_no_key_caused_waits_behind_the_description() {
    let mut bench = silent();
    bench.read(1, vec![pcm(1, 100, 100)]);
    assert_eq!(bench.say(3, "OK button"), []);
    let next = bench.read(1, vec![pcm(1, 300, 0), done(1)]);
    assert_eq!(words(&next), said(2, "OK button"));
    assert_eq!(controls(&next), []);
}

/// A host lost during the pause: the description is said again from its start,
/// its pause included, once.
#[test]
fn a_description_whose_host_is_lost_in_its_pause_is_said_again_once() {
    let mut bench = silent();
    bench.read(1, vec![pcm(1, 100, 100)]);
    bench.lost(1);
    let again = bench.up(2);
    assert_eq!(spoken(&again), [(2, described("Bravo"))]);
    assert_eq!(pushed(&mut bench, 2, 2), [(0, 0), (1, 0), (2, 0)]);
}
