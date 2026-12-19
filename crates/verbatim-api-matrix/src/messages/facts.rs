//! How real edit controls answer each message the edit source sends, one
//! call at a time through Verbatim's Windows `Platform`: mockapp's classic
//! edit control and its Common Controls version 6 one, and the end-to-end
//! suite's Windows Forms text box, which is version 6's. These are the
//! facts the edit source's unit tests script.

use verbatim_model::{EditSelection, WindowHandle};
use verbatim_reader_rules_rewrite::platform::{LineCount, LineStart};
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::utf16::Utf16;

use crate::common::{Api, MockApp, TextBox, on_platform};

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
