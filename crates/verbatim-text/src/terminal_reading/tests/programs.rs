//! What real programs draw, read as each was seen to draw it.

use verbatim_term_sim::{Flavor, Query};

use super::screens::screen_read;
use super::{Term, caret, changed, echo, line, quiet, says, step, withheld};
use crate::terminal_reading::{
    ColourRun, Key, KeyKind, KeyTag, Reason, Settings, Speech, Step, TerminalReader, Unit,
};
use crate::terminal_rows::{Anchor, Lost, Read, ReadText, hash};

// "Evidence": programs.

#[test]
fn pi_streaming_above_its_status_row_speaks_the_streamed_line_only() {
    let mut term = Term::new(20, 6, 10);
    term.write(
        "transcript\r\n\u{280b} Working...\r\n> editor\r\nfooter",
        100,
    );
    assert_eq!(
        term.write(
            "\x1b[2;1H\x1b[Jstreamed\r\n\u{2819} Working...\r\n> editor\r\nfooter",
            200
        ),
        step(
            vec![line(1, "streamed")],
            vec![withheld(2, Reason::Spinner)],
            None
        )
    );
}

#[test]
fn an_ink_region_drawn_again_speaks_only_its_changed_cost() {
    let mut term = Term::new(20, 6, 10);
    term.write("------\r\n> input\r\ncost $1\r\n", 100);
    assert_eq!(
        term.write("\x1b[3A\x1b[J------\r\n> input\r\ncost $2\r\n", 5000),
        says(vec![changed(2, "2")])
    );
}

#[test]
fn several_progress_lines_are_each_heard_when_they_settle() {
    // docker pull's shape: progress rows below the command that started
    // them, which is kept, so the rows beside it pair as rewritten ("The
    // alignment").
    let mut term = Term::new(20, 4, 10);
    term.write("$ pull\r\na: 10%\r\nb: 10%", 100);
    term.write("\x1b[2;1Ha: 20%\x1b[3;1Hb: 20%", 1100);
    assert_eq!(
        term.write("\x1b[2;1Ha: 30%\x1b[3;1Hb: 30%", 2100),
        step(
            Vec::new(),
            vec![withheld(1, Reason::Volatile), withheld(2, Reason::Volatile)],
            Some(3600)
        )
    );
    assert_eq!(
        term.reader.timer(3600),
        says(vec![changed(1, "30%"), changed(2, "30%")])
    );
}

#[test]
fn with_output_unreported_the_review_position_stays_on_a_kept_row_through_a_flood() {
    // A flood under a footer, with "report new output" off, starts the
    // memory again from the read; the review position on the footer is
    // found again by its line, the read's last row ("Starting again").
    // Review following is off, so the output leaves it there.
    let settings = Settings {
        report_new_output: false,
        review_follows_caret: false,
    };
    let mut term = Term::with(10, 3, 6, settings);
    term.write(
        "\x1b[3;1Hfooter\x1b[1;2r\x1b[1;1Ha\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng\r\nh",
        100,
    );
    let footer = term.reader.memory().rows().len() - 1;
    term.put_review(footer, 2);
    term.write(
        "\r\nn\r\no\r\np\r\nq\r\nr\r\ns\r\nt\r\nu\r\nv\r\nw\r\nx\r\ny",
        200,
    );
    assert_eq!(footer, 8);
    let place = term.review.expect("a place");
    assert_eq!(
        term.reader.memory().place(place),
        Some(Anchor {
            row: 5,
            column: 2,
            line_hash: hash("footer")
        })
    );
}

#[test]
fn with_output_unreported_the_review_position_is_found_by_its_line_when_a_clear_refuses_the_start()
{
    // Windows Terminal's clear moves the screen into the history, so the
    // read's start is refused; with "report new output" off the memory
    // starts again from the read, and the review position is found again
    // by its line, which the read still shows ("Starting again"). Review
    // following is off, so the output leaves it there.
    let settings = Settings {
        report_new_output: false,
        review_follows_caret: false,
    };

    let mut term = Term::of(Flavor::WindowsTerminal, 10, 3, 20, settings);
    let lines = (1..=22)
        .map(|number| format!("line {number}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    term.write(&lines, 100);
    let screen_row = term.reader.memory().rows().len() - 2;
    term.put_review(screen_row, 2);
    assert_eq!(term.write("\x1b[H\x1b[2Jx", 200), quiet(None));
    let place = term.review.expect("a place");
    assert_eq!(
        term.reader.memory().place(place),
        Some(Anchor {
            row: 3,
            column: 2,
            line_hash: hash("line 21")
        })
    );
}

#[test]
fn a_volatile_rows_last_value_is_heard_once_it_settles_after_the_line_ends() {
    // "Volatile rows" and "Every time limit": steps under 2 seconds apart make the row
    // volatile; its last step, written with the line's end and the prompt
    // in one read, still waits for the quiet period and is then heard.
    let mut term = Term::new(30, 5, 10);
    term.write("Downloading 10%", 100);
    assert_eq!(
        term.write("\rDownloading 20%", 600),
        says(vec![changed(0, "20%")])
    );
    assert_eq!(
        term.write("\rDownloading 30%", 1100),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(2100))
    );
    assert_eq!(term.reader.timer(2100), says(vec![changed(0, "30%")]));
    assert_eq!(
        term.write("\rDownloading 100%", 2600),
        step(Vec::new(), vec![withheld(0, Reason::Volatile)], Some(4850))
    );
    // The prompt, in the next read, is new output and is spoken at once;
    // the row still waits for its quiet period, 1.5 times the 1.5 seconds
    // between its last two changes.
    assert_eq!(
        term.write("\r\nready>", 2610),
        step(vec![line(1, "ready>")], Vec::new(), Some(4850))
    );
    assert_eq!(term.reader.timer(4850), says(vec![changed(0, "100%")]));
}

#[test]
fn a_cursor_the_program_moves_while_it_draws_and_parks_back_says_nothing() {
    // "Keys and their window": a key the program reads unshown scrolls rows down a
    // line; the program's cursor goes to the top as it resets the scroll
    // region, to the end of the row it writes, and back to where the key
    // found it. Read at each of those, only the new row is spoken. The
    // review cursor follows the caret to each place a read finds it, as it
    // follows any caret that moved, and so ends where the caret parked.
    let mut term = Term::new(20, 5, 10);
    term.write(
        "row 1\r\nrow 2\r\nrow 3\r\n\r\nstatus: ready\x1b[5;14H",
        100,
    );
    term.typed("n", 1000);
    assert_eq!(term.write("\x1b[1;4r\x1b[1T\x1b[r", 1010), quiet(None));
    assert_eq!((term.review(), term.followed), (Some(0), true));
    assert_eq!(term.write("row 0", 1020), says(vec![line(0, "row 0")]));
    assert_eq!(term.write("\x1b[5;14H", 1030), quiet(None));
    assert_eq!((term.review(), term.followed), (Some(4), true));
}

#[test]
fn typing_onto_a_second_row_and_escape_on_it() {
    // "Keys and their window": typing that wraps past the right margin is echoed as
    // typed, and Escape erasing the whole input says all it removed.
    let mut term = Term::new(20, 5, 10);
    term.write("$ ", 100);
    let mut at = 1000;
    for c in "echo aaaaaaaaaaaaa".chars() {
        term.typed(&c.to_string(), at);
        assert_eq!(
            term.write(&c.to_string(), at + 10),
            says(vec![echo(0, &c.to_string())]),
            "{c} at {at}"
        );
        at += 80;
    }
    for c in ["x", "y", "z"] {
        term.typed(c, at);
        assert_eq!(term.write(c, at + 10), says(vec![echo(0, c)]), "{c}");
        at += 80;
    }
    term.key(KeyKind::Forget, at);
    assert_eq!(
        term.write(&format!("\x1b[1;3H{}\x1b[1;3H", " ".repeat(21)), at + 10),
        says(vec![Speech::Lost {
            row: 0,
            text: "echo aaaaaaaaaaaaaxyz".to_owned()
        }])
    );
}

#[test]
fn a_caret_read_past_typing_its_line_does_not_show_yet_waits_for_the_line() {
    // "Typing echo": the caret and its line are read after the screen's
    // text, and the terminal wrote the character between: the read finds
    // the caret past it with the line as it was. The character is echoed
    // at the read that shows it (conhost_line_key_flood).
    let mut term = Term::new(20, 3, 10);
    term.write("ready> ", 100);
    term.typed(".", 1000);
    assert_eq!(term.write(".", 1002), says(vec![echo(0, ".")]));
    term.typed("\\", 1094);
    term.caret_ahead = 1;
    assert_eq!(term.read(1094), quiet(None));
    assert_eq!(term.write("\\", 1096), says(vec![echo(0, "\\")]));
}

#[test]
fn typing_past_the_right_margin_after_a_pause_is_echoed() {
    // "Typing echo": the caret held on the margin's last cell, its wrap
    // pending, is where the next character goes, kept with the last read's
    // caret, so a character typed after the keys' window closed is echoed
    // too.
    let mut term = Term::new(20, 5, 10);
    term.write("$ ", 100);
    let mut at = 1000;
    for c in "echo aaaaaaaaaaaaa".chars() {
        term.typed(&c.to_string(), at);
        assert_eq!(
            term.write(&c.to_string(), at + 10),
            says(vec![echo(0, &c.to_string())]),
            "{c} at {at}"
        );
        at += 80;
    }
    term.typed("x", at + 1000);
    assert_eq!(term.write("x", at + 1010), says(vec![echo(0, "x")]));
}

#[test]
fn a_typed_lines_wrap_shown_over_two_reads_says_nothing_for_the_empty_row() {
    // "The caret's line": the console host's provider shows the wrap in two
    // reads, the caret on the empty next row in both: the first's text
    // holds only the typed row, the second's the empty row too, which is
    // not new output (conhost_typing). The next character goes on that row.
    let typed_row = format!("$ {}", "a".repeat(18));
    let read = |document: &str, column: usize, at_ms: u64| Read {
        text: ReadText::unpadded(document),
        screen: format!("{document:40}\r\n{:20}", ""),
        first_row: typed_row.clone(),
        caret_rows_to_end: 1,
        caret_line: format!("{:20}", ""),
        ..screen_read(&[""], 20, 0, column, at_ms)
    };
    let colours = vec![
        vec![ColourRun {
            column: 0,
            length: 20,
            foreground: 0x00C0_C0C0,
            background: 0,
        }];
        3
    ];
    let take = |reader: &mut TerminalReader, read: &Read| Step {
        outcome: None,
        followed: false,
        ..reader.read(read, false, Some(&colours))
    };
    let mut reader = TerminalReader::new(Settings::default());
    let start = screen_read(&[&typed_row[..19], "", ""], 20, 0, 19, 100);
    assert_eq!(take(&mut reader, &start), quiet(None));
    let key = |text: &str, at_ms| Key {
        kind: KeyKind::Typed(text.to_owned()),
        at_ms,
        tag: KeyTag::default(),
    };
    reader.key(key("a", 1000));
    assert_eq!(
        take(&mut reader, &read(&typed_row, 0, 1002)),
        says(vec![Speech::Gained {
            row: 0,
            text: "a".to_owned()
        }])
    );
    let shown = format!("{typed_row:40}");
    assert_eq!(take(&mut reader, &read(&shown, 0, 1015)), quiet(None));
    reader.key(key("x", 1100));
    let typed = format!("{typed_row}x{:19}", "");
    assert_eq!(
        take(&mut reader, &read(&typed, 1, 1102)),
        says(vec![echo(0, "x")])
    );
}

#[test]
fn a_row_added_between_a_reads_text_and_its_caret_puts_the_caret_one_row_short() {
    // The limit "a read's text and its caret's count of rows to the
    // document's end are two calls" (terminal-model.md, "Limits"): a program
    // writes a line break between them, so the caret's rows are counted from
    // a document end one row lower than the text's. The caret lands on
    // "status: done", one row short of "footer gone", and that older row is
    // spoken as the caret's line before the new one (conhost_status_bar,
    // GitHub run 48433468310).
    let screen = |rows: &[&str], caret: usize, column: usize, at_ms: u64| Read {
        text: ReadText::unpadded(&rows.join("\r\n")),
        screen: rows
            .iter()
            .chain(std::iter::repeat(&""))
            .take(3)
            .map(|row| format!("{row:20}"))
            .collect::<Vec<_>>()
            .join("\r\n"),
        ..screen_read(rows, 20, caret, column, at_ms)
    };
    let mut reader = TerminalReader::new(Settings::default());
    reader.read(&screen(&["output", "status: done"], 0, 6, 100), false, None);
    reader.key(Key {
        kind: KeyKind::Typed("n".to_owned()),
        at_ms: 1000,
        tag: KeyTag::default(),
    });
    let torn = Read {
        caret_rows_to_end: 2,
        ..screen(&["output", "status: done", "footer gone"], 2, 11, 1002)
    };
    let step = reader.read(&torn, false, None);
    assert_eq!(
        step.outcome.as_ref().and_then(|outcome| outcome.caret),
        Some(1)
    );
    assert_eq!(
        Step {
            outcome: None,
            ..step
        },
        Step {
            followed: true,
            ..says(vec![
                caret(1, Unit::Line, "status: done"),
                line(2, "footer gone"),
            ])
        }
    );
}

#[test]
fn a_read_inside_a_programs_redraw_speaks_the_line_its_cursor_passes() {
    // A key the program reads unshown rewrites row 2, and a read lands
    // before the program parks its cursor back on the status row: within
    // the key's window the caret ended on another line that was already
    // there, which is spoken whatever changed on it; the cursor parked back
    // where the key found it did not move ("The caret's line").
    let mut term = Term::new(20, 4, 10);
    term.write("row 1\r\nrow 2\r\n\r\nstatus: ready\x1b[4;14H", 100);
    term.typed("n", 5000);
    assert_eq!(
        term.write("\x1b[2;1H\x1b[2Krow 2 changed", 5010),
        says(vec![caret(1, Unit::Line, "row 2 changed")])
    );
    assert_eq!(term.write("\x1b[4;14H", 5020), quiet(None));
}

#[test]
fn a_character_typed_during_a_redraw_leaves_the_park_back_silent() {
    // A second key the program reads unshown, typed while the first's
    // redraw has the cursor on row 2: a typed character keeps where the
    // keys started, so the cursor parked back there says nothing, as NVDA
    // says no caret line for a typed character ("The caret's line").
    let mut term = Term::new(20, 4, 10);
    term.write("row 1\r\nrow 2\r\n\r\nstatus: ready\x1b[4;14H", 100);
    term.typed("n", 5000);
    assert_eq!(
        term.write("\x1b[2;1H\x1b[2Krow 2 changed", 5010),
        says(vec![caret(1, Unit::Line, "row 2 changed")])
    );
    term.typed("n", 5015);
    assert_eq!(term.write("\x1b[4;14H", 5020), quiet(None));
}

#[test]
fn a_character_key_after_an_answered_character_key_in_its_window_says_its_own() {
    // "Keys and their window": Right 200 milliseconds after Left, inside
    // its window, both answered by reads of their own: each says the
    // character it lands on, as NVDA reads after each caret key.
    let mut term = Term::new(20, 3, 10);
    term.write("$ abc", 100);
    term.key(KeyKind::Caret(Unit::Character), 1000);
    assert_eq!(
        term.write("\x1b[D", 1010),
        says(vec![caret(0, Unit::Character, "c")])
    );
    term.key(KeyKind::Caret(Unit::Character), 1200);
    assert_eq!(
        term.write("\x1b[C", 1210),
        says(vec![caret(0, Unit::Character, "")])
    );
}

#[test]
fn a_word_key_after_an_answered_word_key_in_its_window_says_its_own() {
    // Control+Left then Control+Right inside one window, each answered by a
    // read of its own.
    let mut term = Term::new(20, 3, 10);
    term.write("$ echo hello", 100);
    term.key(KeyKind::Caret(Unit::Word), 1000);
    assert_eq!(
        term.write("\x1b[5D", 1010),
        says(vec![caret(0, Unit::Word, "hello")])
    );
    term.key(KeyKind::Caret(Unit::Word), 1200);
    assert_eq!(
        term.write("\x1b[5C", 1210),
        says(vec![caret(0, Unit::Word, "")])
    );
}

#[test]
fn a_line_key_after_an_answered_line_key_in_its_window_says_its_own_line() {
    // "Keys and their window": Up 156 milliseconds after the second Down,
    // inside its window, both answered by reads of their own: each says
    // the line it lands on, the marker following the caret, as NVDA does
    // (`windows_terminal_marker_list`, run 2 of 2026-11-27).
    let mut term = Term::new(20, 8, 10);
    term.write(
        "Pick a fruit:\r\n> apple\r\n  banana\r\n  cherry\x1b[2;3H",
        100,
    );
    term.key(KeyKind::Caret(Unit::Line), 1000);
    assert_eq!(
        term.write("\x1b[2;1H  apple\x1b[3;1H> banana\x1b[3;3H", 1010),
        step(
            vec![caret(2, Unit::Line, "> banana")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
    term.key(KeyKind::Caret(Unit::Line), 1305);
    assert_eq!(
        term.write("\x1b[3;1H  banana\x1b[4;1H> cherry\x1b[4;3H", 1310),
        step(
            vec![caret(3, Unit::Line, "> cherry")],
            vec![withheld(2, Reason::LostText)],
            None
        )
    );
    term.key(KeyKind::Caret(Unit::Line), 1461);
    assert_eq!(
        term.write("\x1b[4;1H  cherry\x1b[3;1H> banana\x1b[3;3H", 1476),
        step(
            vec![caret(2, Unit::Line, "> banana")],
            vec![withheld(3, Reason::LostText)],
            None
        )
    );
}

#[test]
fn line_keys_repeated_with_no_read_between_say_the_line_they_end_on() {
    // A held key repeating faster than the terminal is read: the one read
    // after both says the line the caret ended on, once.
    let mut term = Term::new(20, 8, 10);
    term.write(
        "Pick a fruit:\r\n> apple\r\n  banana\r\n  cherry\x1b[2;3H",
        100,
    );
    term.key(KeyKind::Caret(Unit::Line), 1000);
    term.key(KeyKind::Caret(Unit::Line), 1050);
    assert_eq!(
        term.write("\x1b[2;1H  apple\x1b[4;1H> cherry\x1b[4;3H", 1060),
        step(
            vec![caret(3, Unit::Line, "> cherry")],
            vec![withheld(1, Reason::LostText)],
            None
        )
    );
}

#[test]
fn a_scroll_up_in_a_region_with_the_cursor_parked_back_says_only_the_new_row() {
    // "Keys and their window": as the cursor parked back on the status row after the
    // program scrolled the rows above it up a line and wrote the new last
    // one, as conhost_full_screen's last key does.
    let mut term = Term::new(20, 5, 10);
    term.write(
        "row 1\r\nrow 2\r\nrow 3\r\nrow 4\r\nstatus: ready\x1b[5;14H",
        100,
    );
    // The key before, 270 milliseconds earlier and so in the same window,
    // scrolled them down a line and wrote the new first one.
    term.typed("n", 4730);
    assert_eq!(
        term.write("\x1b[1;4r\x1b[1T\x1b[r\x1b[1;1H\x1b[2Krow 0", 4740),
        says(vec![line(0, "row 0")])
    );
    assert_eq!(term.write("\x1b[5;14H", 4750), quiet(None));
    term.typed("n", 5000);
    assert_eq!(
        term.write("\x1b[1;4r\x1b[1S\x1b[r\x1b[4;1H\x1b[2Krow 5", 5010),
        says(vec![line(3, "row 5")])
    );
    assert_eq!(term.write("\x1b[5;14H", 5020), quiet(None));
}

#[test]
fn a_lost_read_taken_as_the_focus_arrives_says_nothing() {
    // Output written while the focus was elsewhere moves a full history
    // further than a read covers, so the focus's read is lost and read
    // whole; it speaks nothing, not even the lost read's mark ("The
    // focus"), and the reads after it find nothing new.
    let mut term = Term::new(20, 5, 10);
    let first = (1..=30)
        .map(|line| format!("f{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let _ = term.write(&first, 100);
    let _ = term.reader.blur();
    let away = (31..=300)
        .map(|line| format!("f{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    term.terminal.write(away.as_bytes());
    let _ = term.reader.focus();
    assert_eq!(term.read(5100), quiet(None));
    assert_eq!(term.read(5200), quiet(None));
}

#[test]
fn the_rows_above_a_first_reads_screen_are_history_at_the_next_read() {
    // A terminal first read with output already in its history is read
    // again with the screen above its screen, its history block; the next
    // read starts a screen above it, finds those rows as they were, and
    // they are history, not output ("The read", "Positions").
    let mut term = Term::new(20, 5, 100);
    let lines = (1..=40)
        .map(|line| format!("line {line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    term.terminal.write(lines.as_bytes());
    term.reader = TerminalReader::new(Settings::default());
    term.query = Query::default();
    assert_eq!(term.read(1000), quiet(None));
    assert_eq!(term.read(1100), quiet(None));
}

#[test]
fn a_flood_past_a_first_reads_screen_and_its_history_is_a_lost_read() {
    // A first read of a terminal whose history is full, as when the focus
    // returns to a Windows Terminal tab while a build streams, holds the
    // screen above its screen. More than two screens of output before the
    // next read move the buffer under those rows, so positions are not
    // trusted and nothing of the first read is found: a lost read, whose
    // rows went by past a full history, the first of them above the read
    // ("A lost read").
    let mut term = Term::of(Flavor::WindowsTerminal, 12, 5, 6, Settings::default());
    let lines = (1..=20)
        .map(|line| format!("p{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    term.terminal.write(lines.as_bytes());
    term.reader = TerminalReader::new(Settings::default());
    term.query = Query::default();
    assert_eq!(term.read(1000), quiet(None));
    let mut flood = (1..=22)
        .map(|line| format!("n{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    flood.push_str("PS C:> ");
    let mut expected = vec![Speech::LostRead(Lost::MoreThan)];
    expected.extend((14..=22).map(|number| line(number - 14, &format!("n{number}"))));
    expected.push(line(9, "PS C:>"));
    assert_eq!(term.write(&flood, 2000), says(expected));
}

#[test]
fn a_flood_larger_than_the_buffer_from_a_fresh_screen_says_more_than_went_by() {
    // A fresh console host, then one write of more lines than its buffer
    // holds before the next read: nothing of the screen is kept and no
    // screen is aside, so the read is lost, and every line of the whole
    // document is new after the lost read's mark, more than went by ("A
    // lost read", "Screens").
    let mut term = Term::new(20, 5, 10);
    assert_eq!(term.write("$ run\r\n", 100), says(vec![line(0, "$ run")]));
    let flood = (1..=20)
        .map(|line| format!("n{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let mut expected = vec![Speech::LostRead(Lost::MoreThan)];
    expected.extend((7..=20).map(|number| line(number - 7, &format!("n{number}"))));
    expected.push(line(14, "$"));
    assert_eq!(term.write(&(flood + "$ "), 200), says(expected));
}

#[test]
fn a_pager_closing_over_its_history_speaks_the_shells_visible_screen() {
    // The pager's reads keep its rows as it scrolls, so the shell's screen
    // stays aside; closing it finds that screen back at its places, a new
    // screen, so only its visible rows are spoken, with no skip ("The
    // aside screen", "Screens"; NVDA speaks the shell's screen when a
    // pager closes, `nv-con-pager.txt`).
    let mut term = Term::new(20, 3, 20);
    let history = (1..=8)
        .map(|line| format!("h{line}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let _ = term.write(&(history + "$ "), 100);
    assert_eq!(
        term.write("\x1b[?1049h\x1b[Hp1\r\np2\r\n:", 200),
        says(vec![line(0, "p1"), line(1, "p2"), line(2, ":")])
    );
    assert_eq!(
        term.write("\r\x1b[Kp3\r\n:", 300),
        says(vec![line(1, "p3")])
    );
    assert_eq!(
        term.write("\x1b[?1049l", 400),
        says(vec![line(6, "h7"), line(7, "h8"), line(8, "$")])
    );
}

#[test]
fn enter_onto_a_line_already_there_says_nothing_so_a_clear_homing_the_caret_first_is_silent() {
    // "The caret's line": Enter's answer is only new output, never the
    // caret's line, as NVDA turns off its new-line announcement in
    // terminals. Windows Terminal's `cls` from Windows
    // PowerShell homes the caret onto the screen's first row in one write
    // and erases in the next: a read between them finds the caret on a line
    // that was already there, with no text changed, and says nothing. The
    // erase then leaves the prompt on that row, which only lost text while
    // the caret moved forward over the prompt both reads show: it is not
    // that line, so the read keeps nothing, a new screen, and the prompt is
    // said ("The alignment").
    let mut term = Term::of(Flavor::WindowsTerminal, 30, 5, 20, Settings::default());
    assert_eq!(
        term.write("ready> .\\secret.ps1\r\nsecret\r\nready> cls", 100),
        says(vec![
            line(0, "ready> .\\secret.ps1"),
            line(1, "secret"),
            line(2, "ready> cls")
        ])
    );
    term.key(KeyKind::Enter, 1000);
    assert_eq!(term.write("\x1b[H", 1010), quiet(None));
    assert_eq!(
        term.write("\x1b[2J\x1b[3Jready> ", 1020),
        says(vec![line(0, "ready>")])
    );
}

#[test]
fn escape_restoring_a_menu_completed_word_says_what_it_removed() {
    // PSReadLine's MenuComplete: Control+Space after "Get-Ch" completes the
    // word and draws a menu below; Escape restores "Get-Ch" and erases the
    // menu. The caret moved back, so the line is that line, and what it
    // lost is said ("The caret's line").
    let mut term = Term::new(40, 5, 10);
    term.write("PS> Get-Ch", 100);
    term.key(KeyKind::Other, 1000);
    let _ = term.write_coloured("ildItem\r\nGet-ChildItem  Get-Choice\x1b[1;18H", 1050);
    term.key(KeyKind::Forget, 3000);
    assert_eq!(
        term.write_coloured("\x1b[2;1H\x1b[K\x1b[1;11H\x1b[K", 3050),
        says(vec![Speech::Lost {
            row: 0,
            text: "ildItem".to_owned()
        }])
    );
}
