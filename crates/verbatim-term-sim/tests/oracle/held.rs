//! A row held for another reason: covered by the alternate screen, an unfinished
//! word, or a key.

use verbatim_term_sim::conformance::Stream;
use verbatim_term_sim::oracle::{Heard, Op, Reason, stream};

use crate::readers::{ClaimsEveryChange, Scripted, Silent};
use crate::rig::{false_reason, growth, holds, line, missed, redrawn, rewritten, says, violations};

/// "50%", "60%" and "70%" written over each other, then `then`.
fn held_then(then: Op) -> Stream {
    let rewrite = |text| {
        [
            (Op::CarriageReturn, false),
            (Op::EraseLine(2), false),
            (Op::Write(text), true),
        ]
    };
    let mut steps = vec![(Op::Write("50%"), true)];
    steps.extend(rewrite("60%"));
    steps.extend(rewrite("70%"));
    steps.push((then, true));
    stream(&steps)
}

/// The reader for [`held_then`]: "70%" held as volatile, then silent.
fn holding_seventy() -> Scripted {
    Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "50%")]),
        says(vec![redrawn(0, "60%")]),
        holds(vec![], &[(0, Reason::Volatile)]),
        Heard::default(),
        Heard::default(),
    ])
}

#[test]
fn a_held_row_deleted_is_resolved_by_its_text_going() {
    assert_eq!(
        violations(&held_then(Op::DeleteRows(1)), &mut holding_seventy()),
        []
    );
}

#[test]
fn a_held_row_the_alternate_screen_covers_is_resolved() {
    assert_eq!(
        violations(&held_then(Op::EnterAlternate), &mut holding_seventy()),
        []
    );
}

#[test]
fn a_line_the_alternate_screen_showed_is_not_new_on_the_main_screen() {
    // With no history on the main screen no read shows the switch, so a
    // reader cannot tell the screens apart ("Screens").
    let shown_there = |main: &'static str| {
        stream(&[
            (Op::EnterAlternate, true),
            (Op::Write("ab"), true),
            (Op::LeaveAlternate, true),
            (Op::Write(main), true),
        ])
    };
    assert_eq!(violations(&shown_there("ab"), &mut Silent), []);
    assert_eq!(
        violations(&shown_there("cd"), &mut Silent),
        [missed(4, 0, "cd")]
    );
}

#[test]
fn a_line_growing_from_what_the_alternate_screen_showed_is_reported_by_its_growth() {
    // With no history on the main screen no read shows the switch, so the
    // main screen is judged against what the alternate screen showed.
    let stream = stream(&[
        (Op::EnterAlternate, false),
        (Op::Write("ab"), true),
        (Op::LeaveAlternate, false),
        (Op::Write("abc"), true),
    ]);
    let script =
        |grown: Heard| Scripted::new(vec![Heard::default(), says(vec![line(0, "ab")]), grown]);
    assert_eq!(
        violations(&stream, &mut script(says(vec![growth(0, "c")]))),
        []
    );
    assert_eq!(
        violations(&stream, &mut script(Heard::default())),
        [missed(2, 0, "abc")]
    );
}

/// A line that grows to "hello wor" in two reads.
fn growing() -> Vec<(Op, bool)> {
    vec![(Op::Write("hel"), true), (Op::Write("lo wor"), true)]
}

#[test]
fn an_unfinished_word_held_until_the_line_grows_past_it_is_accepted() {
    let mut steps = growing();
    steps.push((Op::Write("ld"), true));
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "hel")]),
        holds(vec![growth(0, "lo ")], &[(0, Reason::UnfinishedWord)]),
        says(vec![growth(0, "world")]),
    ]);
    assert_eq!(violations(&stream(&steps), &mut reader), []);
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
fn an_unfinished_word_claimed_beside_the_unchanged_line_it_extends_is_caught() {
    let stream = stream(&[(Op::Write("ab\r\n"), true), (Op::Write("abc"), true)]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "ab")]),
        holds(vec![], &[(1, Reason::UnfinishedWord)]),
    ]);
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(2, 1, "abc", Reason::UnfinishedWord)]
    );
}

#[test]
fn one_line_that_grew_justifies_one_unfinished_word_only() {
    let stream = stream(&[
        (Op::Write("ab"), true),
        (Op::CarriageReturn, false),
        (Op::Write("abc\r\nabd"), true),
    ]);
    let mut reader = Scripted::new(vec![
        Heard::default(),
        says(vec![line(0, "ab")]),
        holds(
            vec![],
            &[(0, Reason::UnfinishedWord), (1, Reason::UnfinishedWord)],
        ),
        says(vec![line(0, "abc")]),
    ]);
    assert_eq!(
        violations(&stream, &mut reader),
        [false_reason(2, 1, "abd", Reason::UnfinishedWord)]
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
