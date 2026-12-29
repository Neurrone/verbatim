//! Reads with colours and without, in the keys' window.

use super::{Term, answer, echo, line, quiet, says, step, withheld};
use crate::terminal_reading::{ColourRun, KeyKind, Reason, Speech};

// "Colours": every read in the keys' window has the colours but one the
// outpost took before Core's request for them came, which echoes the
// typing and leaves the suggestion, text after the caret that was not
// typed and the emphasis to the next read with colours.

#[test]
fn a_colourless_read_in_a_keys_window_echoes_and_leaves_the_suggestion_to_the_next_read_with_colours()
 {
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho hi\x1b[0m\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    let colours = term.colours();
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![Speech::Suggestion {
            row: 0,
            text: "ho hi".to_owned()
        }])
    );
}

#[test]
fn text_held_for_colours_is_judged_by_the_colours_of_its_last_place_in_the_line() {
    // The held text also stands earlier in the line, in the typing's
    // colours: the suggestion is the one after the caret.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ho e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho\x1b[0m\x1b[2D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    let colours = term.colours();
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![Speech::Suggestion {
            row: 0,
            text: "ho".to_owned()
        }])
    );
}

#[test]
fn text_after_the_caret_held_for_colours_is_gained_when_the_window_ends_without_them() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"cho hi\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    assert_eq!(
        term.reader.timer(1300),
        says(vec![Speech::Gained {
            row: 0,
            text: "ho hi".to_owned()
        }])
    );
}

#[test]
fn text_held_for_colours_and_gone_at_the_next_read_with_them_is_dropped() {
    // "Colours": the read with colours settles the hold, though the caret's
    // line says nothing; the suggestion it held is no longer shown.
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho hi\x1b[0m\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    assert_eq!(
        term.write_coloured("\x1b[K", 1060),
        step(Vec::new(), vec![withheld(0, Reason::LostText)], None)
    );
    assert_eq!(term.reader.timer(1300), quiet(None));
}

#[test]
fn text_held_for_colours_and_still_shown_in_the_typings_colours_is_gained() {
    // "Colours": Enter leaves the caret's line unanswered, and the read
    // with colours finds the held text in the typing's colours.
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"cho hi\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    term.key(KeyKind::Enter, 1100);
    assert_eq!(
        term.write_coloured("\r\n", 1150),
        says(vec![Speech::Gained {
            row: 0,
            text: "ho hi".to_owned()
        }])
    );
    assert_eq!(term.reader.timer(1400), quiet(None));
}

#[test]
fn text_held_for_colours_and_still_shown_in_other_colours_is_a_suggestion() {
    // "Colours": Enter leaves the caret's line unanswered, and the read
    // with colours finds the held text in other colours, a suggestion
    // ("Suggestions"), spoken as an answer to the keys before the output.
    let mut term = Term::new(20, 4, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    term.terminal.write(b"c\x1b[90mho hi\x1b[0m\x1b[5D");
    assert_eq!(
        term.read_colourless(1050),
        step(vec![echo(0, "c")], Vec::new(), Some(1300))
    );
    term.key(KeyKind::Enter, 1100);
    assert_eq!(
        term.write_coloured("\r\nok\r\n$ ", 1150),
        says(vec![
            Speech::Suggestion {
                row: 0,
                text: "ho hi".to_owned()
            },
            line(1, "ok"),
            line(2, "$")
        ])
    );
    assert_eq!(term.reader.timer(1400), quiet(None));
}

#[test]
fn a_suggestion_typed_along_in_a_colourless_read_is_carried_and_not_spoken_again() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ e", 100);
    term.typed("c", 1000);
    assert_eq!(
        term.write_coloured("c\x1b[90mho hi\x1b[0m\x1b[5D", 1050),
        says(vec![
            echo(0, "c"),
            Speech::Suggestion {
                row: 0,
                text: "ho hi".to_owned()
            }
        ])
    );
    term.typed("h", 2000);
    term.terminal.write(b"h");
    assert_eq!(term.read_colourless(2050), says(vec![echo(0, "h")]));
    let colours = term.colours();
    assert_eq!(term.take(2100, false, Some(&colours)), quiet(None));
}

#[test]
fn a_colourless_read_in_a_keys_window_leaves_the_emphasis_to_the_next_read_with_colours() {
    let mut term = Term::new(20, 5, 10);
    term.write("fruits:\r\napple\r\nbanana\r\n$ ", 100);
    let plain = |length| ColourRun {
        column: 0,
        length,
        foreground: 0x00cc_cccc,
        background: 0,
    };
    let lit = |length| ColourRun {
        column: 0,
        length,
        foreground: 0,
        background: 0x00cc_cccc,
    };
    term.key(KeyKind::Other, 1000);
    assert_eq!(term.read_colourless(1050), quiet(None));
    let colours = vec![
        vec![plain(20)],
        vec![lit(5), plain(15)],
        vec![plain(20)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![answer(1, "apple")])
    );
}

#[test]
fn a_rows_emphasis_drawn_after_the_keys_first_read_with_colours_is_their_answer() {
    let mut term = Term::new(20, 5, 10);
    term.write("fruits:\r\napple\r\nbanana\r\n$ ", 100);
    let plain = |length| ColourRun {
        column: 0,
        length,
        foreground: 0x00cc_cccc,
        background: 0,
    };
    let lit = |length| ColourRun {
        column: 0,
        length,
        foreground: 0,
        background: 0x00cc_cccc,
    };
    let unlit = vec![vec![plain(20)]; 4];
    term.key(KeyKind::Other, 1000);
    // A read with colours before the program drew the key's answer.
    assert_eq!(term.take(1010, false, Some(&unlit)), quiet(None));
    let colours = vec![
        vec![plain(20)],
        vec![lit(5), plain(15)],
        vec![plain(20)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(1100, false, Some(&colours)),
        says(vec![answer(1, "apple")])
    );
}
