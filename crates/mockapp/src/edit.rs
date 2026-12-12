//! A real Win32 edit control for the MSAA backend (milestone M4): the
//! first fixture node with `text` becomes an `EDIT` child window ([`EditKind`])
//! of the host window, holding that text, so a client reads it through the
//! edit control's own window messages, as Verbatim reads the edit fields of
//! applications it otherwise reads through MSAA. MSAA has no text
//! interface, so the scripted `IAccessible` tree cannot serve text itself.
//!
//! Line breaks in the fixture's text become the control's carriage return
//! and line feed pairs.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, ES_AUTOVSCROLL, ES_MULTILINE, FindWindowExW, HMENU, SendMessageW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_GETTEXTLENGTH, WS_CHILD, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

/// The edit control's window class.
const EDIT_CLASS: PCWSTR = w!("EDIT");

/// Which edit control holds a fixture's text on the MSAA backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    /// The classic multi-line edit control.
    Classic,
    /// Common Controls version 6's multi-line edit control, as a Windows
    /// Forms text box is. Both are of the class `Edit` and answer the same
    /// messages, but not always alike: past the last line, `EM_LINEINDEX`
    /// answers -1 from the classic control sign-extended into the result
    /// and from version 6's zero-extended.
    Version6,
    /// The stand-in for the read-only Location field of a file's
    /// Properties (`read_only_field_typing`): the classic
    /// single-line edit control with that field's style, `ES_READONLY` and
    /// `ES_AUTOHSCROLL` with no `WS_TABSTOP`, so that the system's MSAA
    /// proxy answers it as editable text (role 42) with the read-only
    /// state. With `label`, a static text control holding it comes just
    /// before the field, and the proxy names the field by it, as the
    /// dialog's "Location:" label names its field.
    ReadOnly {
        /// The label's text.
        label: Option<String>,
    },
}

/// The read-only field's style, the Location field's: `WS_CHILD`,
/// `WS_VISIBLE`, `ES_READONLY` and `ES_AUTOHSCROLL`.
const READ_ONLY_STYLE: u32 = 0x5000_0880;

/// The width of a read-only field's label, which the field follows.
const LABEL_WIDTH: i32 = 100;

/// Creates the edit control `kind` inside `parent`, holding `text`
/// (UTF-16, with bare line feeds), with its label before it when it has
/// one.
///
/// # Errors
///
/// The window creation's error, or the activation context's.
pub(crate) fn create(parent: HWND, text: &[u16], kind: &EditKind) -> windows::core::Result<HWND> {
    let _common_controls = if *kind == EditKind::Version6 {
        Some(crate::common_controls::CommonControls6::activate()?)
    } else {
        None
    };
    let contents = contents(text);
    let (style, x, height) = match kind {
        EditKind::Classic | EditKind::Version6 => (
            WINDOW_STYLE(
                WS_CHILD.0
                    | WS_VISIBLE.0
                    | WS_VSCROLL.0
                    | ES_MULTILINE.cast_unsigned()
                    | ES_AUTOVSCROLL.cast_unsigned(),
            ),
            0,
            200,
        ),
        EditKind::ReadOnly { label: None } => (WINDOW_STYLE(READ_ONLY_STYLE), 0, 24),
        EditKind::ReadOnly { label: Some(label) } => {
            create_label(parent, label)?;
            (WINDOW_STYLE(READ_ONLY_STYLE), LABEL_WIDTH, 24)
        }
    };
    // SAFETY: `EDIT` is a system class; `contents` is a live, NUL-terminated
    // buffer for the duration of the call; `parent` is the host window,
    // created on this thread.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            EDIT_CLASS,
            PCWSTR(contents.as_ptr()),
            style,
            x,
            0,
            400,
            height,
            Some(parent),
            None::<HMENU>,
            None,
            None,
        )
    }
}

/// Creates a static text control holding `label` inside `parent`, which
/// the edit control created next follows.
fn create_label(parent: HWND, label: &str) -> windows::core::Result<HWND> {
    let text: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `STATIC` is a system class; `text` is a live, NUL-terminated
    // buffer for the duration of the call; `parent` is the host window,
    // created on this thread.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            PCWSTR(text.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0),
            0,
            0,
            LABEL_WIDTH,
            24,
            Some(parent),
            None::<HMENU>,
            None,
            None,
        )
    }
}

/// `text` (UTF-16, with bare line feeds) as the control holds it, each line
/// feed after a carriage return, NUL-terminated.
fn contents(text: &[u16]) -> Vec<u16> {
    let mut contents = Vec::with_capacity(text.len() + 1);
    for &unit in text {
        if unit == u16::from(b'\n') {
            contents.push(u16::from(b'\r'));
        }
        contents.push(unit);
    }
    contents.push(0);
    contents
}

/// The edit control inside `parent`, if one was created.
pub(crate) fn find(parent: HWND) -> Option<HWND> {
    // SAFETY: a local search of `parent`'s children by class.
    unsafe { FindWindowExW(Some(parent), None, EDIT_CLASS, PCWSTR::null()) }.ok()
}

/// The number of UTF-16 code units the edit control holds, each line
/// break two (`WM_GETTEXTLENGTH`), or the answer when it is no length.
pub(crate) fn length(edit: HWND) -> Result<usize, String> {
    // SAFETY: WM_GETTEXTLENGTH takes no parameters; `edit` is this
    // thread's own control.
    let length = unsafe { SendMessageW(edit, WM_GETTEXTLENGTH, None, None) }.0;
    usize::try_from(length).map_err(|_| format!("the edit control answered a length of {length}"))
}

/// Selects from `start` to `end` in the edit control (`EM_SETSEL`), on the
/// thread that owns it.
pub(crate) fn select(edit: HWND, start: usize, end: usize) {
    // SAFETY: EM_SETSEL takes two integers; `edit` is this thread's own
    // control.
    unsafe {
        SendMessageW(
            edit,
            EM_SETSEL,
            Some(WPARAM(start)),
            Some(LPARAM(isize::try_from(end).unwrap_or(isize::MAX))),
        );
    }
}
