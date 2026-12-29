//! A row held for another reason: an unfinished word, or a key.

use verbatim_term_sim::oracle::{Heard, Op, Reason, stream};

use crate::oracle::readers::{ClaimsEveryChange, Scripted};
use crate::oracle::rig::{false_reason, growth, holds, line, rewritten, says, violations};

/// A line that grows to "hello wor" in two reads.
fn growing() -> Vec<(Op, bool)> {
    vec![(Op::Write("hel"), true), (Op::Write("lo wor"), true)]
}

#[test]
fn an_unfinished_word_spoken_after_the_quiet_period_is_accepted_and_one_never_spoken_is_caught() {
    let script = |quiet: Heard| {
        Scripted::new(vec![
            Heard::default(),
            says(vec![line(0, "hel")]),
            holds(vec![growth(0, "lo ")], &[(0, Reason::UnfinishedWord)]),
            quiet,
        ])
    };
    assert_eq!(
        violations(
            &stream(&growing()),
            &mut script(says(vec![growth(0, "wor")]))
        ),
        []
    );
    assert_eq!(
        violations(&stream(&growing()), &mut script(Heard::default())),
        [false_reason(2, 0, "hello wor", Reason::UnfinishedWord)]
    );
}

#[test]
fn an_unfinished_word_claimed_for_a_line_that_did_not_grow_is_caught() {
    let mut reader = Scripted::new(vec![
        Heard::default(),
        holds(vec![], &[(0, Reason::UnfinishedWord)]),
    ]);
    assert_eq!(
        violations(&stream(&[(Op::Write("cat"), true)]), &mut reader),
        [false_reason(1, 0, "cat", Reason::UnfinishedWord)]
    );
}

#[test]
fn a_row_held_for_keys_with_no_key_pressed_is_caught() {
    assert_eq!(
        violations(
            &rewritten(&["cat", "dog"]),
            &mut ClaimsEveryChange::new(Reason::HeldForKeys)
        ),
        [false_reason(2, 0, "dog", Reason::HeldForKeys)]
    );
}
