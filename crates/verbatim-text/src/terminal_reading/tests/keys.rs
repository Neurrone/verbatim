//! Keys and their window, and the rows the keys own.

use super::{Term, answer, caret, changed, echo, growth, line, quiet, says, step, withheld};
use crate::terminal_reading::{ColourRun, KeyKind, Reason, Speech, Unit};

// "Keys and their window": keys.

#[test]
fn typing_the_terminal_shows_is_echoed() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    assert_eq!(term.write("l", 250), says(vec![echo(0, "l")]));
}

#[test]
fn typing_shown_after_300_milliseconds_is_output_not_echo() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    assert_eq!(
        term.write("l", 600),
        step(
            Vec::new(),
            vec![withheld(0, Reason::UnfinishedWord)],
            Some(1600)
        )
    );
    assert_eq!(term.reader.timer(1600), says(vec![growth(0, " l")]));
}

#[test]
fn typing_the_terminal_never_shows_is_never_spoken() {
    let mut term = Term::new(20, 3, 10);
    term.write("Password: ", 100);
    term.typed("s", 200);
    assert_eq!(term.read(250), quiet(None));
    term.key(KeyKind::Forget, 300);
    assert_eq!(term.write("\r\nok\r\n", 350), says(vec![line(1, "ok")]));
}

#[test]
fn a_line_changed_other_than_by_the_typing_speaks_what_it_shows() {
    let mut term = Term::new(20, 3, 10);
    term.write("Password: ", 100);
    term.typed("s", 200);
    assert_eq!(
        term.write("*", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "*".to_owned()
        }])
    );
}

/// Where a key moves the caret says what it lands on: the word at a word
/// start, the character after a one-character move or at the line start, and
/// the unit of a caret key Verbatim knows.
#[test]
fn a_key_says_what_the_caret_lands_on() {
    for (key, moved, unit, said) in [
        (KeyKind::Other, "\x1b[8G", Unit::Word, "hello"),
        (KeyKind::Other, "\x1b[D", Unit::Character, "o"),
        (KeyKind::Other, "\r", Unit::Character, "$"),
        (KeyKind::Caret(Unit::Word), "\x1b[5D", Unit::Word, "hello"),
    ] {
        let mut term = Term::new(20, 3, 10);
        term.write("$ echo hello", 100);
        term.key(key, 200);
        assert_eq!(
            term.write(moved, 250),
            says(vec![caret(0, unit, said)]),
            "{moved:?}"
        );
    }
}

#[test]
fn text_the_caret_line_gained_that_was_not_typed_is_spoken() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ec", 100);
    term.key(KeyKind::Forget, 200);
    assert_eq!(
        term.write("ho ", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "ho".to_owned()
        }])
    );
}

#[test]
fn text_the_caret_line_lost_next_to_the_caret_is_spoken() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(
        term.write("\x1b[5D\x1b[K", 250),
        says(vec![Speech::Lost {
            row: 0,
            text: "hello".to_owned()
        }])
    );
}

#[test]
fn delete_speaks_what_it_leaves_at_the_caret() {
    // Delete removes the character at the caret: what is said is the
    // character it leaves there, not what it removed ("The caret's line").
    let mut term = Term::new(20, 3, 10);
    term.write("ok\r\n$ echo hello\x1b[2;8H", 100);
    term.key(KeyKind::Delete, 200);
    assert_eq!(
        term.write("\x1b[P", 250),
        says(vec![caret(1, Unit::Character, "e")])
    );
}

#[test]
fn up_arrow_and_a_character_at_once_speak_the_recalled_line_with_it_once() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.key(KeyKind::Caret(Unit::Line), 200);
    term.typed("x", 210);
    // "Keys and their window": the recalled line's change, with the character in it,
    // once, and no echo of the character.
    assert_eq!(
        term.write("echo onex", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "echo onex".to_owned()
        }])
    );
}

#[test]
fn a_character_typed_after_up_arrow_and_shown_after_the_recalled_line_is_output() {
    // "Limits": the recalled line, a change other than the typing, drops
    // the held "x" ("Typing echo"), so the read that shows it speaks it as
    // text gained.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.key(KeyKind::Caret(Unit::Line), 200);
    term.typed("x", 210);
    assert_eq!(
        term.write("echo one", 220),
        says(vec![Speech::Gained {
            row: 0,
            text: "echo one".to_owned()
        }])
    );
    assert_eq!(
        term.write("x", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "x".to_owned()
        }])
    );
}

#[test]
fn up_arrow_alone_speaks_the_recalled_line_whole() {
    // A command typed and entered just before, inside the Up Arrow's
    // window, is not a character typed after it.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 120);
    term.key(KeyKind::Forget, 150);
    term.key(KeyKind::Caret(Unit::Line), 200);
    assert_eq!(
        term.write("echo one", 250),
        says(vec![caret(0, Unit::Line, "$ echo one")])
    );
}

#[test]
fn a_read_at_the_end_of_the_keys_window_is_theirs() {
    // "Keys and their window": a read taken 300 milliseconds after the key
    // is the key's; a millisecond later the caret move is the program's,
    // and never spoken.
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(
        term.write("\x1b[D", 500),
        says(vec![caret(0, Unit::Character, "o")])
    );
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(term.write("\x1b[D", 501), quiet(None));
}

#[test]
fn a_key_after_the_window_ended_opens_its_own() {
    // The line key's window ended: a character typed later is its own
    // window's, echoed, and not a character typed after the line key.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.key(KeyKind::Caret(Unit::Line), 200);
    assert_eq!(
        term.write("echo one", 250),
        says(vec![caret(0, Unit::Line, "$ echo one")])
    );
    term.typed("x", 1000);
    assert_eq!(term.write("x", 1050), says(vec![echo(0, "x")]));
}

#[test]
fn typing_held_when_the_focus_leaves_is_not_echoed_on_return() {
    // "The focus": the keys and their typing go with the focus, so the
    // character shown after it returns is output, its word held.
    let mut term = Term::new(20, 3, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    term.reader.blur();
    term.reader.focus();
    assert_eq!(term.read(220), quiet(None));
    assert_eq!(
        term.write("l", 250),
        step(
            Vec::new(),
            vec![withheld(0, Reason::UnfinishedWord)],
            Some(1250)
        )
    );
}

#[test]
fn a_command_typed_and_reprinted_below_output_is_not_spoken_again() {
    // "Reprinted input": the shell prints output that arrived while the
    // user typed, then the typed line again at the caret, which is silent.
    let mut term = Term::new(20, 5, 10);
    term.write("$ ", 100);
    term.typed("l", 200);
    assert_eq!(term.write("l", 220), says(vec![echo(0, "l")]));
    term.typed("s", 300);
    assert_eq!(term.write("s", 320), says(vec![echo(0, "s")]));
    assert_eq!(
        term.write("\r\nbuild done\r\n$ ls", 2000),
        says(vec![line(1, "build done")])
    );
}

#[test]
fn a_password_prompts_reply_at_the_caret_is_not_taken_for_typing() {
    // "Typing echo": a character is echoed only when the line shows the
    // typing and nothing else after it. The prompt's reply begins with the
    // character held, which is not its echo: the reply is text gained, and
    // the typing is never spoken.
    let mut term = Term::new(30, 3, 10);
    term.write("Password: ", 100);
    term.typed("S", 200);
    assert_eq!(
        term.write("Sorry, try again", 250),
        says(vec![Speech::Gained {
            row: 0,
            text: "Sorry, try again".to_owned()
        }])
    );
}

#[test]
fn a_change_found_after_the_keys_window_is_output() {
    let mut term = Term::new(20, 3, 10);
    term.write("$ abcdef", 100);
    term.key(KeyKind::Other, 200);
    assert_eq!(
        term.write("\r$ abcxyz", 600),
        says(vec![changed(0, "abcxyz")])
    );
}

// "Rows the keys own": rows away from the caret that keys change.

#[test]
fn the_row_that_gained_the_marker_is_the_keys_answer() {
    let mut term = Term::new(20, 5, 10);
    term.write("> apple\r\n  banana\r\n$ ", 100);
    term.key(KeyKind::Other, 1000);
    assert_eq!(
        term.write("\x1b[1;1H  apple\x1b[2;1H> banana\x1b[3;3H", 1050),
        step(
            vec![answer(1, "> banana")],
            vec![withheld(0, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_key_moving_the_caret_to_another_line_that_also_gained_text_speaks_the_line() {
    // A menu whose cursor follows its marker: a key moves the marker and
    // the caret to the next entry, which gained the marker; the caret's new
    // line is spoken whatever changed on it, and the old entry only lost
    // text ("The caret's line").
    let mut term = Term::new(20, 5, 10);
    term.write("fruits:\r\n> apple\r\n  banana\x1b[2;1H", 100);
    term.key(KeyKind::Other, 1000);
    assert_eq!(
        term.write("\x1b[2;1H  apple\x1b[3;1H> banana\x1b[3;1H", 1050),
        step(
            vec![caret(2, Unit::Line, "> banana")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_row_that_changed_on_its_own_just_before_the_key_is_not_its_answer() {
    let mut term = Term::new(20, 5, 10);
    term.write("cpu 10%\r\n$ ", 100);
    term.write("\x1b[1;1Hcpu 20%\x1b[2;3H", 4000);
    term.key(KeyKind::Other, 4500);
    assert_eq!(
        term.write("\x1b[1;1Hcpu 30%\x1b[2;3H", 4550),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(5550))
    );
}

#[test]
fn two_quick_keys_in_one_window_each_say_the_row_that_gained_the_marker() {
    // "Keys and their window": each read is compared with the last read, so
    // a second key in the first's window says its own selection.
    let mut term = Term::new(20, 5, 10);
    term.write("> apple\r\n  banana\r\n  cherry\r\n$ ", 100);
    term.key(KeyKind::Other, 1000);
    assert_eq!(
        term.write("\x1b[1;1H  apple\x1b[2;1H> banana\x1b[4;3H", 1050),
        step(
            vec![answer(1, "> banana")],
            vec![withheld(0, Reason::LostText)],
            None
        )
    );
    term.key(KeyKind::Other, 1100);
    assert_eq!(
        term.write("\x1b[2;1H  banana\x1b[3;1H> cherry\x1b[4;3H", 1150),
        step(
            vec![answer(2, "> cherry")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_row_that_changed_on_its_own_before_the_first_of_the_keys_is_the_programs() {
    // "Keys and their window": the 2 seconds are counted before the first
    // of keys sharing a window. The meter changed 2.1 seconds before the
    // second key, but 1.9 before the first: its change is the program's.
    let mut term = Term::new(20, 5, 10);
    term.write("cpu 10%\r\n$ ", 100);
    term.write("\x1b[1;1Hcpu 20%\x1b[2;3H", 4000);
    term.key(KeyKind::Other, 5900);
    term.key(KeyKind::Other, 6100);
    assert_eq!(
        term.write("\x1b[1;1Hcpu 30%\x1b[2;3H", 6150),
        says(vec![changed(0, "30%")])
    );
}

#[test]
fn other_rows_a_key_changed_are_spoken_once_the_keys_pause() {
    let mut term = Term::new(20, 5, 10);
    term.write("line one\r\nline two\r\n\r\n1,1 Top\x1b[1;1H", 100);
    term.key(KeyKind::Caret(Unit::Line), 1000);
    assert_eq!(
        term.write("\x1b[4;1H2,1 Top\x1b[2;1H", 1050),
        step(
            vec![caret(1, Unit::Line, "line two")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(2000)
        )
    );
    assert_eq!(term.reader.timer(2000), says(vec![changed(3, "2,1 Top")]));
}

#[test]
fn the_first_key_after_the_focus_returns_waits_the_shortest_quiet_period() {
    // "Rows the keys own": the keys go with the focus, so the first key
    // after it returns has no interval before it, and a row it owns is
    // held for one second, however long ago the key before the focus left
    // was (Claude, 2026-11-27, pending Dickson).
    let mut term = Term::new(20, 5, 10);
    term.write("line one\r\nline two\r\n\r\n1,1 Top\x1b[1;1H", 100);
    term.key(KeyKind::Caret(Unit::Line), 1000);
    term.write("\x1b[4;1H2,1 Top\x1b[2;1H", 1050);
    term.reader.timer(2000);
    term.reader.blur();
    term.reader.focus();
    assert_eq!(term.read(2200), quiet(None));
    term.key(KeyKind::Caret(Unit::Line), 5000);
    assert_eq!(
        term.write("\x1b[4;1H3,1 Top\x1b[1;1H", 5050),
        step(
            vec![caret(0, Unit::Line, "line one")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(6000)
        )
    );
}

#[test]
fn rows_the_keys_own_wait_one_and_a_half_times_a_slow_keys_interval() {
    // "Rows the keys own": held until no key has been pressed for the quiet
    // period, 1.5 times the last two keys' interval when that is longer
    // than a second.
    let mut term = Term::new(20, 5, 10);
    term.write("line one\r\nline two\r\n\r\n1,1 Top\x1b[1;1H", 100);
    term.key(KeyKind::Caret(Unit::Line), 1000);
    term.write("\x1b[4;1H2,1 Top\x1b[2;1H", 1050);
    term.key(KeyKind::Caret(Unit::Line), 2200);
    assert_eq!(
        term.write("\x1b[4;1H1,1 Top\x1b[1;1H", 2250),
        step(
            vec![caret(0, Unit::Line, "line one")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(4000)
        )
    );
}

#[test]
fn filtering_a_list_says_the_echo_then_the_current_entry_and_the_count_when_typing_pauses() {
    let mut term = Term::new(20, 6, 10);
    // "e" keeps apple and cherry: cherry moves up into banana's row, a
    // kept row that moved, silent ("Rows the keys own"), with no history above the
    // screen to rotate.
    term.write("  apple\r\n> banana\r\n  cherry\r\n  3/3\r\n> ", 100);
    term.typed("e", 1000);
    assert_eq!(
        term.write(
            "\x1b[1;1H> apple\x1b[2;1H  cherry\x1b[K\x1b[3;1H\x1b[K\x1b[4;1H  2/3\x1b[5;3He",
            1050
        ),
        step(
            vec![echo(4, "e"), answer(0, "> apple")],
            vec![withheld(3, Reason::HeldForKeys)],
            Some(2000)
        )
    );
    assert_eq!(term.reader.timer(2000), says(vec![changed(3, "2/3")]));
}

#[test]
fn the_row_that_took_the_highlight_is_the_keys_answer() {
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
    // The first key in the list: no earlier colours, so the row whose
    // colours differ from both its neighbours'.
    term.key(KeyKind::Other, 1000);
    let first = vec![
        vec![plain(20)],
        vec![lit(5), plain(15)],
        vec![plain(20)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(1050, false, Some(&first)),
        says(vec![answer(1, "apple")])
    );
    // The highlight moves: the row that took it.
    term.key(KeyKind::Other, 2000);
    let second = vec![
        vec![plain(20)],
        vec![plain(20)],
        vec![lit(6), plain(14)],
        vec![plain(20)],
    ];
    assert_eq!(
        term.take(2050, false, Some(&second)),
        says(vec![answer(2, "banana")])
    );
}

#[test]
fn a_suggestion_is_spoken_when_it_appears_and_not_again_as_typing_follows_it() {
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
    assert_eq!(term.write_coloured("h", 2050), says(vec![echo(0, "h")]));
}

#[test]
fn a_suggestion_followed_by_text_in_the_typings_colours_is_spoken() {
    // A suggestion need not reach the row's end: a clock in the typing's
    // colours after it ends the suggestion ("Suggestions").
    let mut term = Term::new(30, 3, 10);
    term.write("ok\r\n$ e\x1b[2;20H12:00\x1b[2;4H", 100);
    term.typed("c", 1000);
    assert_eq!(
        term.write_coloured("c\x1b[90mho hi\x1b[0m\x1b[2;5H", 1050),
        says(vec![
            echo(1, "c"),
            Speech::Suggestion {
                row: 1,
                text: "ho hi".to_owned()
            }
        ])
    );
}
