//! A screen cleared, printed again, or covered by the alternate one.

use verbatim_term_sim::Flavor;

use super::{GONE, NEW, Watch, kept, moved};
use crate::terminal_rows::{Anchor, Lost, NewRow, OldRow, Switch, hash};

#[test]
fn a_clear_and_a_reprint_keep_the_last_reads_rows() {
    // Pi's regular mode after a change above the screen: the screen and
    // the history cleared and everything printed again in one frame, a
    // line above the screen taken out. The document shrank below the
    // read's start, which is refused, so the read starts a screen above the
    // screen, and the last read's rows are found by their text, all kept
    // and silent ("The read", "Positions").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("h1\r\nh2\r\nh3\r\nh4\r\nh5\r\nh6\r\nh7\r\nh8\r\nh9");
    let outcome = watch.write("\x1b[H\x1b[2J\x1b[3Jh1\r\nh3\r\nh4\r\nh5\r\nh6\r\nh7\r\nh8\r\nh9");
    assert_eq!(watch.taken, 1, "one read");
    assert_eq!(watch.texts(), ["h4", "h5", "h6", "h7", "h8", "h9"]);
    assert_eq!(
        outcome.rows,
        [kept(3), kept(4), kept(5), kept(6), kept(7), kept(8)]
    );
}
#[test]
fn output_repeated_after_cls_is_not_a_reprint() {
    // The console host's erase of the display (`ESC[2J`) pushes the
    // screen into the history, so the output printed again is below the
    // old screen, and new.
    let mut watch = Watch::console(10, 3, 20);
    watch.write("ls1\r\nls2\r\n");
    watch.write("\x1b[H\x1b[2J");
    let outcome = watch.write("ls1\r\nls2\r\n");
    assert_eq!(watch.texts(), ["ls1", "ls2", "ls1", "ls2", ""]);
    assert_eq!(outcome.rows, [kept(0), kept(1), NEW, NEW, NEW]);
}

#[test]
fn the_alternate_screen_opened_and_closed_is_a_new_screen_each_way() {
    // A full-screen program draws the alternate screen: nothing of the
    // shell's screen survives, so it is a new screen. Closing it brings the
    // main screen back, which keeps nothing of the program's screen: a new
    // screen too, its visible rows new and the row above them history,
    // unspoken ("Screens").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("m1\r\nm2\r\nm3\r\nm4");
    let opened = watch.write("\x1b[?1049h\x1b[Hvim\x1b[3;1H\"f\" 4L\x1b[1;1H");
    assert_eq!(opened.switch, Switch::New);
    assert_eq!(watch.texts(), ["vim", "", "\"f\" 4L"]);
    assert_eq!(opened.rows, [NEW, NEW, NEW]);
    let closed = watch.write("\x1b[?1049l");
    assert_eq!(closed.switch, Switch::New);
    assert_eq!(watch.texts(), ["m1", "m2", "m3", "m4"]);
    assert_eq!(closed.rows, [NewRow::Shown, NEW, NEW, NEW]);
}

#[test]
fn a_history_erase_keeps_the_screens_rows() {
    // Erasing the history refuses the read's start, so the read starts at
    // the document's start, and it keeps the screen's rows: no screen changed, and the
    // output after it is new ("Screens").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("m1\r\nm2\r\nm3\r\nm4");
    let erased = watch.write("\x1b[3J");
    assert_eq!(erased.switch, Switch::None);
    assert_eq!(watch.texts(), ["m2", "m3", "m4"]);
    assert_eq!(erased.rows, [kept(1), kept(2), kept(3)]);
    let scrolled = watch.write("\r\nn1");
    assert_eq!(scrolled.switch, Switch::None);
    assert_eq!(watch.texts(), ["m2", "m3", "m4", "n1"]);
    assert_eq!(scrolled.rows, [kept(0), kept(1), kept(2), NEW]);
}

#[test]
fn a_pagers_first_page_is_a_new_screen_and_closing_it_speaks_the_shell() {
    // The shape of `conhost_pager_history`'s opening step, a pager closed
    // onto a shell screen at the top of the document: the pager's first
    // page keeps no row of the shell's screen, so it is a new screen; its
    // second page keeps its caret's line, the status row, where it was, so
    // that row counts as rewritten and the page is no new screen; and the
    // main screen back leaves the caret's line where the pager's status row
    // was, so that row counts as rewritten and the rest of the shell's
    // screen is new, spoken as NVDA speaks it (`nv-con-pager.txt`; "Screens").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("PS>pager\r\n");
    let opened = watch.write("\x1b[?1049h\x1b[H\x1b[2Jp1\r\np2\r\n:");
    assert_eq!(opened.switch, Switch::New);
    assert_eq!(opened.rows, [NEW, NEW, NEW]);
    let paged = watch.write("\x1b[H\x1b[2Jq1\r\nq2\r\n(END)");
    assert_eq!(paged.switch, Switch::None);
    let rewritten = |from| NewRow::Rewritten {
        from,
        moved: false,
        alone: false,
    };
    assert_eq!(paged.rows, [NEW, NEW, rewritten(2)]);
    let closed = watch.write("\x1b[?1049lclosed\r\nPS>");
    assert_eq!(closed.switch, Switch::None);
    assert_eq!(watch.texts(), ["PS>pager", "closed", "PS>"]);
    assert_eq!(closed.rows, [NEW, NEW, rewritten(2)]);
}

#[test]
fn a_scroll_on_the_alternate_screen_is_no_rotation() {
    // The alternate screen has no history ("Screens"), so a scroll
    // rotates nothing: the rows it moved up are kept, moved, and the row
    // it scrolled off the top is gone. The review position on that row
    // goes to the caret, since no row above it survived ("The review anchor and following").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("\x1b[?1049h\x1b[Ha\r\nb\r\nc");
    let place = watch
        .memory
        .add_place(watch.memory.anchor(0, 0).expect("a kept row"));
    let outcome = watch.write("\r\nd");
    assert_eq!(watch.texts(), ["b", "c", "d"]);
    assert_eq!(outcome.rows, [moved(1), moved(2), NEW]);
    assert_eq!(outcome.old, [GONE, OldRow::Kept(0), OldRow::Kept(1)]);
    assert_eq!(outcome.rotation, 0);
    assert_eq!(
        watch.memory.place(place),
        Some(Anchor {
            row: 2,
            column: 1,
            line_hash: hash("d")
        })
    );
}

#[test]
fn output_repeated_after_a_clear_that_lost_the_old_screen_is_new() {
    // Windows Terminal: `type f.txt`, then `cls` and other output within
    // one read. The clear takes the history too and shrinks the document,
    // refusing the read's start; the read keeps no row of the last read,
    // its screen does not start at the document's start and the aside
    // screen is not in it, so it is lost and read again as a count read,
    // which holds nothing of the last read either and starts at the
    // document's start: every row is new, none above it, counted as about
    // ("Screens", "A lost read").
    let mut watch = Watch::new(Flavor::WindowsTerminal, 10, 3, 20);
    watch.write("alpha\r\nbravo\r\ncharlie\r\ndelta\r\n");
    watch.write("1111\r\n2222\r\n3333\r\n4444");
    let outcome = watch.write("\x1b[H\x1b[2J\x1b[3Jalpha\r\nbravo\r\nzulu\r\n");
    assert_eq!(watch.taken, 2, "a count read");
    assert_eq!(watch.texts(), ["alpha", "bravo", "zulu", ""]);
    assert_eq!(outcome.switch, Switch::None);
    assert_eq!(outcome.lost, Some(Lost::About { above: 0 }));
    assert_eq!(outcome.rows, [NEW; 4]);
}

#[test]
fn output_repeated_after_a_clear_that_erases_rows_of_the_last_read_is_silent() {
    // Windows Terminal: `type f.txt`, more output, then `cls` and `type
    // f.txt` within one read. The rows above the screen repeat the
    // remembered history from the document's first row, and the visible
    // rows are the last read's, so nothing is new: a limit ("Limits").
    let mut watch = Watch::new(Flavor::WindowsTerminal, 10, 3, 20);
    watch.write("alpha\r\nbravo\r\ncharlie\r\ndelta\r\n");
    watch.write("1111\r\n2222\r\n3333\r\n4444");
    let outcome = watch.write("\x1b[H\x1b[2J\x1b[3Jalpha\r\nbravo\r\ncharlie\r\ndelta\r\n");
    assert_eq!(watch.texts(), ["alpha", "bravo", "charlie", "delta", ""]);
    assert_eq!(outcome.switch, Switch::None);
    assert_eq!(
        outcome.rows,
        [NewRow::Shown, NewRow::Shown, kept(2), kept(3), NEW]
    );
}

#[test]
fn a_footer_below_a_cleared_screen_pushed_into_the_history_does_not_overflow() {
    // A footer flood in the console host: the console host pushes the
    // cleared screen into the history, a footer is drawn on the last row
    // under a scroll region, and the first line of output above it scrolls
    // the region into the history, its rows staying where they were, and
    // moves the footer down a row. The rows before the clear are kept, so
    // nothing went by unseen ("The read").
    let mut watch = Watch::console(20, 5, 50);
    watch.write("PS> one\r\nout\r\nPS> run\r\n");
    watch.write("\x1b[2J\x1b[1;4r\x1b[5;1Hstatus: busy\x1b[4;1H");
    let outcome = watch.write("\r\nflood line 1");
    assert_eq!(
        watch.texts(),
        [
            "PS> one",
            "out",
            "PS> run",
            "",
            "",
            "",
            "",
            "flood line 1",
            "status: busy"
        ]
    );
    assert_eq!(
        outcome.rows,
        [
            kept(0),
            kept(1),
            kept(2),
            kept(3),
            kept(4),
            kept(5),
            kept(6),
            NEW,
            moved(7)
        ]
    );
    assert_eq!(outcome.rotation, 0);
    assert!(outcome.lost.is_none(), "the history is far from full");
}

#[test]
fn a_screen_cleared_into_the_history_over_repeated_text_keeps_its_rows_in_order() {
    // Windows Terminal clears a screen holding "hello" twice into a full
    // history whose block above the screen is blank rows, which tell no
    // rotation: the old screen's rows, paired in order as well as by text
    // ("The alignment"), give it, and each "hello" is kept as the copy in its
    // own place in the order, none of them new.
    let mut watch = Watch::new(Flavor::WindowsTerminal, 12, 5, 6);
    watch.write("\r\n");
    watch.write("\r\n\r\n\r\nhello\r\n~hello\r\n\r\nhello");
    assert_eq!(
        watch.texts(),
        ["", "", "", "", "hello", "~hello", "", "hello"]
    );
    let outcome = watch.write("\x1b[H\x1b[2Ja b\r\ncat\r\n");
    assert_eq!(
        watch.texts(),
        ["", "", "hello", "~hello", "", "hello", "a b", "cat", ""]
    );
    assert_eq!(outcome.rotation, 2);
    assert_eq!(
        outcome.rows,
        [
            kept(2),
            kept(3),
            kept(4),
            kept(5),
            kept(6),
            kept(7),
            NEW,
            NEW,
            NEW
        ]
    );
}

#[test]
fn windows_terminals_clear_and_a_full_screen_program_are_each_a_new_screen() {
    // The clear refuses the read's start and keeps nothing: a new screen,
    // the prompt new. The full-screen program's screen and the screen after
    // the clear coming back are new screens too ("Screens").
    let mut watch = Watch::new(Flavor::WindowsTerminal, 10, 3, 20);
    watch.write("a\r\nb\r\nc\r\nd\r\ne");
    let cleared = watch.write("\x1b[H\x1b[2J\x1b[3Jp> ");
    assert_eq!(cleared.switch, Switch::New);
    assert_eq!(cleared.rows, [NEW]);
    let opened = watch.write("\x1b[?1049h\x1b[Hvim\r\n~\r\n:q");
    assert_eq!(opened.switch, Switch::New);
    let closed = watch.write("\x1b[?1049l");
    assert_eq!(closed.switch, Switch::New);
    assert_eq!(watch.texts(), ["p>"]);
    assert_eq!(closed.rows, [NEW]);
}

#[test]
fn the_alternate_screen_from_a_shell_as_long_as_it_is_a_new_screen_not_an_overflow() {
    // A fresh shell's document fills the screen, with no history, and the
    // alternate screen is as long, its cursor homed as a full-screen
    // program's is: nothing of the shell's screen survives, so it is a new
    // screen, and the document did not move, so it is no overflow; the
    // shell's screen coming back is a new screen again ("Screens").
    let mut watch = Watch::console(10, 3, 20);
    watch.write("$ ls\r\nfile\r\n$ vim");
    let opened = watch.write("\x1b[?1049h\x1b[Hhello\r\n~\r\n:q\x1b[H");
    assert_eq!(opened.switch, Switch::New);
    assert!(opened.lost.is_none(), "no overflow");
    assert_eq!(opened.rows, [NEW, NEW, NEW]);
    let closed = watch.write("\x1b[?1049l");
    assert_eq!(closed.switch, Switch::New);
    assert_eq!(closed.rows, [NEW, NEW, NEW]);
}
