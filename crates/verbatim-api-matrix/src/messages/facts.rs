//! How real edit controls answer each message the edit source sends, one
//! call at a time through Verbatim's Windows `Platform`: mockapp's classic
//! edit control and its Common Controls version 6 one, and the end-to-end
//! suite's Windows Forms text box, which is version 6's. These are the
//! facts the edit source's unit tests script.

use std::sync::mpsc;
use std::time::Duration;

use verbatim_model::{EditSelection, WindowHandle};
use verbatim_reader_rules::answers::windows::Readability;
use verbatim_reader_rules::platform::{
    LineCount, LineStart, PlainFacts, PlainRead, WindowNow, Windows as _,
};
use verbatim_win32::window::{
    ghost_of, hung_window_from_ghost, input_desktop_opens, thread_and_process, window_class_name,
    window_text,
};
use verbatim_windows_calls::api::Ancestor;
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::utf16::Utf16;

use crate::common::{
    Api, MockApp, OwnWindow, TextBox, WAIT, bring_to_front, on_platform, readability,
    until_ghosted, until_hung, until_readable,
};

/// Which real edit control a fact is pinned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    /// mockapp's classic multi-line edit control.
    Classic,
    /// mockapp's Common Controls version 6 one.
    Version6,
    /// The Windows Forms text box, version 6's.
    TextBox,
}

/// Runs `fact` on each control in turn, holding `text`: mockapp's two
/// edit controls, then the text box.
fn each_control(text: &str, fact: impl Fn(Control, WindowHandle)) {
    each_mockapp_edit(text, |control, _, edit| fact(control, edit));
    let form = TextBox::start(text);
    fact(Control::TextBox, form.edit());
}

/// Runs `fact` on each of mockapp's edit controls in turn, holding `text`
/// exactly, with mockapp to change it.
fn each_mockapp_edit(text: &str, fact: impl Fn(Control, &mut MockApp, WindowHandle)) {
    for control in [Control::Classic, Control::Version6] {
        let mut app = if control == Control::Classic {
            MockApp::start(Api::Msaa)
        } else {
            MockApp::start_edit_version_6()
        };
        let edit = app.native("Edit");
        set_text(&mut app, text);
        fact(control, &mut app, edit);
    }
}

/// Sets mockapp's edit control's text, exactly.
fn set_text(app: &mut MockApp, text: &str) {
    let text = serde_json::to_string(text).expect("a JSON string");
    app.apply(&format!("edit-text {text}"));
}

/// `EM_LINEFROMCHAR` puts a line break's `\r` and `\n` on the line they
/// end, and the next offset on the next line.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_line_break_is_on_the_line_it_ends() {
    each_control("First\r\nSecond", |control, edit| {
        let lines = on_platform(move |platform| {
            [5, 6, 7].map(|offset| platform.edit_line_of(edit, offset))
        });
        assert_eq!(lines, [Ok(0), Ok(0), Ok(1)], "{control:?}");
    });
}

/// `EM_LINEINDEX` past the last line answers -1: sign-extended into the
/// result by the classic control, zero-extended by version 6's, and no
/// such line from both once parsed.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn past_the_last_line_no_line_starts() {
    each_control("First\r\nSecond", |control, edit| {
        let (raw, start, last) = on_platform(move |platform| {
            (
                platform.message(edit, IntegerMessage::LineIndex, 2, 0),
                platform.edit_line_start(edit, 2),
                platform.edit_line_start(edit, 1),
            )
        });
        let extended = if control == Control::Classic {
            -1
        } else {
            0xFFFF_FFFF
        };
        assert_eq!(raw, Ok(extended), "{control:?}");
        assert_eq!(start, Ok(LineStart::NoSuchLine), "{control:?}");
        assert_eq!(last, Ok(LineStart::At(7)), "{control:?}");
    });
}

/// `EM_LINELENGTH` takes an offset, not a line: the length of the line that
/// holds it, its line break not counted.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_lines_length_is_asked_by_an_offset() {
    each_control("First\r\nSecond", |control, edit| {
        let lengths = on_platform(move |platform| {
            [1, 8].map(|offset| platform.edit_line_length(edit, offset))
        });
        assert_eq!(lengths, [Ok(5), Ok(6)], "{control:?}");
    });
}

/// `EM_GETLINE` copies a line into a buffer of the length `EM_LINELENGTH`
/// gives, its line break left out: the units past that length to the next
/// line's start are the break, `\r\n`.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_line_is_copied_without_its_break() {
    each_control("First\r\nSecond", |control, edit| {
        let lines = on_platform(move |platform| {
            [(0, 5), (1, 6)].map(|(line, length)| platform.edit_line_text(edit, line, length))
        });
        assert_eq!(
            lines,
            [Ok(Utf16::from("First")), Ok(Utf16::from("Second"))],
            "{control:?}"
        );
    });
}

/// `EM_GETSEL`'s two `DWORD`s carry a selection past 65,535 whole, where
/// the answer holds 16 bits of each.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_selection_past_65535_is_read_whole() {
    let text = "x".repeat(70_010);
    each_mockapp_edit(&text, |control, app, edit| {
        app.apply("caret notes 70000 70004");
        let (length, selection) = on_platform(move |platform| {
            (platform.text_length(edit), platform.edit_selection(edit))
        });
        assert_eq!(length, Ok(70_010), "{control:?}");
        assert_eq!(
            selection,
            Ok(EditSelection {
                start: 70_000,
                end: 70_004
            }),
            "{control:?}"
        );
    });
}

/// `WM_GETTEXT` after the text grew past the length read copies only that
/// length.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_text_that_grew_is_read_to_the_length_asked() {
    each_mockapp_edit("abc", |control, app, edit| {
        let length = on_platform(move |platform| platform.text_length(edit));
        assert_eq!(length, Ok(3), "{control:?}");
        set_text(app, "abcdef");
        let text = on_platform(move |platform| platform.window_text(edit, 3));
        assert_eq!(text, Ok(Utf16::from("abc")), "{control:?}");
    });
}

/// A bare line feed breaks no line: the control breaks lines at `\r\n`.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_bare_line_feed_breaks_no_line() {
    each_control("First\nThis", |control, edit| {
        let (count, lines) = on_platform(move |platform| {
            (
                platform.edit_line_count(edit),
                [5, 6].map(|offset| platform.edit_line_of(edit, offset)),
            )
        });
        assert_eq!(
            count,
            Ok(LineCount::Lines(std::num::NonZeroU32::MIN)),
            "{control:?}"
        );
        assert_eq!(lines, [Ok(0), Ok(0)], "{control:?}");
    });
}

/// A message to an edit control held by its application, as mockapp's
/// `hold` holds the next one, is answered once released: the send has no
/// time limit of its own.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_held_message_is_answered_once_released() {
    let mut app = MockApp::start(Api::Msaa);
    let edit = app.native("Edit");
    app.apply("caret notes 2 4");
    app.hold();
    let sent =
        std::thread::spawn(move || on_platform(move |platform| platform.edit_selection(edit)));
    assert_eq!(app.held(), "EM_GETSEL");
    assert!(
        !sent.is_finished(),
        "the send waits while its message is held"
    );
    app.release();
    let selection = sent.join().expect("the platform's thread");
    assert_eq!(selection, Ok(EditSelection { start: 2, end: 4 }));
}

/// The edit source's line at the caret, put at `offset` of `edit`, read by
/// a `ReadText` step as the caret's line is read, and the control's line
/// there: its index, and the units of `text`, the text the control was
/// given, from its `EM_LINEINDEX` to the next line's or to the end.
fn line_read(
    app: &mut MockApp,
    edit: WindowHandle,
    text: &str,
    offset: u32,
) -> (String, u32, String) {
    use verbatim_model::TextUnit;
    use verbatim_protocol::peer::batch::{
        Done, Op, Point, PointOf, ReadText, StepOutcome, StepPlace,
    };

    use super::{client, first};
    use crate::common::{Reader, caret};

    app.apply(&format!("caret notes {offset} {offset}"));
    let mut reader = Reader::new();
    let mut outcomes = reader.keep(vec![
        client(edit),
        caret(first()),
        Op::from(ReadText {
            subject: first(),
            at: Point::Of(StepPlace(1), PointOf::Caret),
            movement: None,
            unit: TextUnit::Line,
            count: 1,
            whole: false,
            trim: false,
            char_offset: false,
        }),
    ]);
    let read = match outcomes.get(2) {
        Some(StepOutcome::Done(Done::ReadText(read))) => read.chunks.first().text().to_owned(),
        other => panic!("{other:?}"),
    };
    reader.release(&mut outcomes);
    let (line, start, next) = on_platform(move |platform| {
        let line = platform.edit_line_of(edit, offset).expect("a line");
        let start = platform.edit_line_start(edit, line);
        let next = platform.edit_line_start(edit, line + 1);
        (line, start, next)
    });
    let units: Vec<u16> = text.encode_utf16().collect();
    let Ok(LineStart::At(start)) = start else {
        panic!("{start:?}");
    };
    let next = match next {
        Ok(LineStart::At(next)) => next,
        Ok(LineStart::NoSuchLine) => u32::try_from(units.len()).expect("a length"),
        Err(error) => panic!("{error:?}"),
    };
    let held = String::from_utf16(&units[start as usize..next as usize]).expect("text");
    (read, line, held)
}

/// `count` words, enough to wrap many times in mockapp's 400-pixel edit
/// control, which wraps at words.
fn paragraph(count: usize) -> String {
    let words = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"];
    let words: Vec<&str> = words.iter().cycle().take(count).copied().collect();
    words.join(" ")
}

/// A wrapped line, the third display line of a paragraph, is read as the
/// control's display line, its offsets NVDA's line rule over the control's
/// lines (`edit.py` 617 to 644): its units from its start to the next
/// line's, the space it wrapped at among them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_wrapped_line_is_read_as_the_controls_display_line() {
    let text = paragraph(80);
    each_mockapp_edit(&text, |control, app, edit| {
        let first_of_third = on_platform(move |platform| platform.edit_line_start(edit, 2));
        let Ok(LineStart::At(at)) = first_of_third else {
            panic!("{control:?}: {first_of_third:?}");
        };
        let (read, line, held) = line_read(app, edit, &text, at + 1);
        assert_eq!(line, 2, "{control:?}");
        assert_eq!(read, held, "{control:?}");
        assert!(held.ends_with(' '), "{control:?}: {held:?}");
    });
}

/// An empty line is its `\r\n`, which Core says as blank.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn an_empty_line_is_its_break() {
    let text = "First\r\n\r\nThird";
    each_mockapp_edit(text, |control, app, edit| {
        let (read, line, held) = line_read(app, edit, text, 7);
        assert_eq!(
            (read.as_str(), line, held.as_str()),
            ("\r\n", 1, "\r\n"),
            "{control:?}"
        );
    });
}

/// A line at offsets past 65,535 is read by the same rule: the control's
/// line indexes and offsets are read whole.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_line_past_65535_is_read_whole() {
    let text = format!("{}\r\nlast", paragraph(11_000));
    each_mockapp_edit(&text, |control, app, edit| {
        let (read, line, held) = line_read(app, edit, &text, 70_000);
        assert!(line > 0, "{control:?}");
        assert_eq!(read, held, "{control:?}");
    });
}

/// Tells `edit` `EM_FMTLINES`, which puts a soft break, `\r\r\n`, at the
/// end of each wrapped line of its text.
fn format_lines(edit: WindowHandle) {
    const EM_FMTLINES: u32 = 0x00C8;
    let hwnd = windows::Win32::Foundation::HWND(isize::from(edit) as *mut _);
    #[expect(unsafe_code, reason = "SendMessageW sends to the control's window")]
    // SAFETY: `EM_FMTLINES` takes a flag and no pointer.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            hwnd,
            EM_FMTLINES,
            Some(windows::Win32::Foundation::WPARAM(1)),
            None,
        );
    }
}

/// `EM_FMTLINES` puts a soft break's `\r\r\n` both into the text
/// `WM_GETTEXT` copies and into the offsets the line messages give: a
/// wrapped line, sliced from the whole text at its offsets as NVDA slices
/// `windowText`, is its display line and its soft break. Its copy is 3
/// units short of that reach, so the reader slices it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn formatted_soft_breaks_are_in_a_lines_offsets() {
    let text = paragraph(80);
    each_mockapp_edit(&text, |control, app, edit| {
        format_lines(edit);
        let whole = on_platform(move |platform| {
            let length = platform.text_length(edit).expect("a length");
            platform.window_text(edit, length)
        });
        let whole = String::from_utf16_lossy(whole.expect("the text").units());
        assert!(whole.contains("\r\r\n"), "{control:?}: {whole:?}");
        let first_of_third = on_platform(move |platform| platform.edit_line_start(edit, 2));
        let Ok(LineStart::At(at)) = first_of_third else {
            panic!("{control:?}: {first_of_third:?}");
        };
        let (read, line, held) = line_read(app, edit, &whole, at + 1);
        assert_eq!(line, 2, "{control:?}");
        assert_eq!(read, held, "{control:?}");
        assert!(read.starts_with("alpha "), "{control:?}: {read:?}");
        assert!(read.ends_with(" \r\r\n"), "{control:?}: {read:?}");
    });
}

/// `EM_GETLINE` copies a wrapped line of a control told `EM_FMTLINES` as
/// its display line, its soft break left out: the units its offsets reach
/// in `WM_GETTEXT`'s text but the last 3, `\r\r\n`.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp` and `cargo build -p verbatim-e2e`"]
fn a_formatted_line_is_copied_without_its_soft_break() {
    let text = paragraph(80);
    each_mockapp_edit(&text, |control, _, edit| {
        format_lines(edit);
        let (whole, start, next) = on_platform(move |platform| {
            let length = platform.text_length(edit).expect("a length");
            let whole = platform.window_text(edit, length).expect("the text");
            let start = platform.edit_line_start(edit, 2);
            let next = platform.edit_line_start(edit, 3);
            (whole, start, next)
        });
        let (Ok(LineStart::At(start)), Ok(LineStart::At(next))) = (start, next) else {
            panic!("{control:?}: {start:?}, {next:?}");
        };
        let held = String::from_utf16(&whole.units()[start as usize..next as usize]).expect("text");
        let reach = u16::try_from(next - start).expect("a short line");
        let copied = on_platform(move |platform| platform.edit_line_text(edit, 2, reach));
        let copied = String::from_utf16(copied.expect("a copy").units()).expect("text");
        assert_eq!(format!("{copied}\r\r\n"), held, "{control:?}");
        assert!(copied.starts_with("alpha "), "{control:?}: {copied:?}");
    });
}

/// How long a read that sends no message may take.
const READ_WITHIN: Duration = Duration::from_secs(1);

/// A window whose thread handles no message, of an application that asked for
/// no ghost window, is called hung by Windows, and Verbatim's plain read and
/// its window facts still give its title, its class and its style, and those of
/// an edit control in it, while the thread handles none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_hung_window_is_read_without_its_application() {
    let mut app = MockApp::start_without_ghosting();
    let windows = [app.window(), app.native("Edit")];
    app.hang();
    for window in windows {
        until_hung(window);
        assert_eq!(readability(window), Readability::Hung);
    }
    assert_eq!(ghost_of(isize::from(windows[0])), None);
    let (reading, started) = mpsc::channel();
    let (answer, answered) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        on_platform(move |platform| {
            reading.send(()).expect("the test waits");
            let read = windows.map(|window| {
                let plain = platform.plain(window).expect("a live call");
                let facts = platform.window(window).expect("a live call");
                (plain, facts.expect("the window is there"))
            });
            // The test may have stopped waiting.
            let _ = answer.send(read);
        });
    });
    started.recv_timeout(WAIT).expect("the platform is made");
    let read = answered.recv_timeout(READ_WITHIN);
    let after = windows.map(readability);
    app.release();
    reader.join().expect("the reads end");
    let [host, edit] = read.expect("the reads return while the application handles no message");
    assert_eq!(after, [Readability::Hung; 2], "hung throughout the reads");
    assert_window(host, "VerbatimMockAppWindow", "Matrix Window", false);
    assert_window(edit, "Edit", "alpha line\r\nbeta line\r\n", true);
}

/// An application that has asked for nothing gets a ghost as Windows calls its
/// window hung: a window of the class Ghost, of another process, with the hung
/// window's title in its own. Each of the two calls answers the other's window,
/// and none for a window that is not what it asks about. Windows calls the ghost
/// hung too. Once the application handles messages again there is none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_ghost_and_the_hung_window_it_stands_for_name_each_other() {
    let mut app = MockApp::start_shown(Api::Msaa);
    let _own = OwnWindow::show_in_front();
    bring_to_front(app.window());
    let window = isize::from(app.window());
    assert_eq!(
        (ghost_of(window), hung_window_from_ghost(window)),
        (None, None)
    );
    app.hang();
    let ghosted = until_ghosted(app.window());
    let ghost = isize::from(ghosted);
    assert_eq!(hung_window_from_ghost(ghost), Some(window));
    assert_eq!(
        (ghost_of(ghost), hung_window_from_ghost(window)),
        (None, None)
    );
    assert_eq!(window_class_name(ghost), "Ghost");
    let title = window_text(ghost).expect("the ghost has a title");
    assert!(title.starts_with("Matrix Window"), "{title}");
    let (_, process) = thread_and_process(ghost).expect("the ghost has a process");
    assert_ne!(process.get(), app.process());
    assert_eq!(readability(ghosted), Readability::Hung);
    app.release();
    // Answered by the window's thread, which handles messages again.
    app.apply("set-name level Again");
    until_readable(app.window());
    assert_eq!(
        (ghost_of(window), hung_window_from_ghost(ghost)),
        (None, None)
    );
}

/// A dialog, an owned window of `WS_POPUP`, is its own root, and its root owner is
/// the window that owns it, which is its own root owner; a control's of both is
/// the window it is in. An owned window without that style is its own root owner
/// too: Windows walks by `GetParent`, which gives a popup's owner alone. A window
/// of `WS_EX_TOPMOST` alone is topmost.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_dialogs_root_owner_is_its_owner() {
    let app = MockApp::start(Api::Msaa);
    let owner = OwnWindow::show();
    let dialog = OwnWindow::show_owned(&owner, true);
    let overlapped = OwnWindow::show_owned(&owner, false);
    let windows = [
        owner.window(),
        dialog.window(),
        overlapped.window(),
        app.native("Edit"),
    ];
    let read = on_platform(move |platform| {
        windows.map(|window| {
            let mut above = |which| platform.ancestor(window, which).expect("a live call");
            let above = [above(Ancestor::Root), above(Ancestor::RootOwner)];
            let facts = platform.window(window).expect("a live call");
            (above, facts.expect("the window is there").topmost)
        })
    });
    let [owner, dialog, overlapped, _] = windows;
    assert_eq!(
        read,
        [
            ([Some(owner), Some(owner)], false),
            ([Some(dialog), Some(owner)], true),
            ([Some(overlapped), Some(overlapped)], true),
            ([Some(app.window()), Some(app.window())], false),
        ]
    );
}

/// The user's desktop is open to this process, as Verbatim asks after Windows
/// switches desktops. The secure desktop, which is not, takes a lock or an
/// elevation prompt.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn the_users_desktop_opens() {
    assert!(input_desktop_opens());
}

/// Checks what was read of an enabled window whose style is visible.
fn assert_window((plain, facts): (PlainRead, WindowNow), class: &str, text: &str, multiline: bool) {
    let expected = PlainFacts {
        text: text.to_owned(),
        visible: true,
        disabled: false,
        multiline,
    };
    assert_eq!(plain, PlainRead::Found(expected));
    assert_eq!(facts.raw.class.name(), Some(class));
}
