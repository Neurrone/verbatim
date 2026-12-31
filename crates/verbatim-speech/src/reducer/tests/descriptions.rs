//! A character's delayed description: an utterance behind the character's own
//! that begins with a break. A key or other speech that comes while it is silent
//! does what it does to any speech, which the tests of `queue` hold.

use super::device::pushed;
use super::*;

/// What a description is said as.
fn described(description: &str) -> Vec<SpeechItem> {
    let milliseconds = 1_000;
    vec![SpeechItem::Break { milliseconds }, text(description)]
}

/// Only a break before every word, as a description has, keeps the silence before
/// it: one after a word, or none, leaves it out.
#[test]
fn a_break_after_a_word_keeps_no_silence_before_it() {
    let pause = || SpeechItem::Break { milliseconds: 100 };
    let raised = vec![SpeechItem::Pitch(30), pause(), text("Bravo")];
    let mut bench = Bench::speaking();
    for (items, kept) in [
        (described("Bravo"), true),
        (raised, true),
        (vec![text("b"), pause(), text("Bravo")], false),
        (vec![SpeechItem::Character('b'), pause()], false),
    ] {
        let named = format!("{items:?}");
        let part = bench.reducer.state.next.0;
        bench.say_items(u64::from(part) + 1, None, items);
        let heard = match kept {
            true => vec![(0, 0), (1, 0), (2, 0)],
            false => vec![(1, 440), (2, 0)],
        };
        assert_eq!(pushed(&mut bench, 1, part), heard, "{named}");
    }
}
