//! A real Win32 edit control for the MSAA backend (milestone M4): the
//! first fixture node with `text` becomes an `EDIT` child window ([`EditKind`])
//! of the host window, holding that text, so a client reads it through the
//! edit control's own window messages, as Verbatim reads the edit fields of
//! applications it otherwise reads through MSAA. MSAA has no text
//! interface, so the scripted `IAccessible` tree cannot serve text itself.
//!
//! Line breaks in the fixture's text become the control's carriage return
//! and line feed pairs.
//!
//! Each edit control is subclassed ([`holding_proc`]) so that the `hold`
//! command also holds the next message a client sends it from another
//! thread, inside its window procedure, printing `held <message>`, as a
//! hung application holds a reader's message.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::{
    EM_GETLINECOUNT, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINELENGTH, EM_SETSEL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, ES_AUTOVSCROLL, ES_MULTILINE, FindWindowExW, GWLP_WNDPROC,
    HMENU, InSendMessage, SendMessageW, SetWindowLongPtrW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_GETOBJECT, WM_GETTEXT, WM_GETTEXTLENGTH, WM_SETTEXT, WNDPROC, WS_CHILD, WS_VISIBLE,
    WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

/// The messages a held message is announced by, by number; any other is
/// announced by its number.
const NAMED: [(u32, &str); 8] = [
    (EM_GETSEL, "EM_GETSEL"),
    (EM_LINEFROMCHAR, "EM_LINEFROMCHAR"),
    (EM_LINEINDEX, "EM_LINEINDEX"),
    (EM_LINELENGTH, "EM_LINELENGTH"),
    (EM_GETLINECOUNT, "EM_GETLINECOUNT"),
    (WM_GETTEXT, "WM_GETTEXT"),
    (WM_GETTEXTLENGTH, "WM_GETTEXTLENGTH"),
    (WM_GETOBJECT, "WM_GETOBJECT"),
];

thread_local! {
    /// Each edit control's own window procedure, by window, which
    /// [`holding_proc`] passes every message on to.
    static ORIGINAL: RefCell<HashMap<isize, isize>> = RefCell::new(HashMap::new());
}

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
    let edit = unsafe {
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
    }?;
    // SAFETY: `edit` is this thread's own control, and `holding_proc`
    // passes every message on to the procedure it replaces, which is
    // stored before any message can reach it, on this thread.
    let original =
        unsafe { SetWindowLongPtrW(edit, GWLP_WNDPROC, holding_proc as *const () as isize) };
    ORIGINAL.with_borrow_mut(|known| known.insert(edit.0 as isize, original));
    Ok(edit)
}

/// An edit control's window procedure: holds the message a client sends it
/// from another thread when the `hold` command armed a hold, inside the
/// window procedure, as a hung application holds it, then passes every
/// message on to the control's own procedure.
///
/// # Safety
///
/// Installed only as an edit control's window procedure by [`create`].
unsafe extern "system" fn holding_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: reads whether this thread is answering a message another
    // thread sent.
    let from_another = unsafe { InSendMessage() }.as_bool();
    if from_another && crate::hits::take_hold() {
        let name = NAMED.iter().find(|(number, _)| *number == msg).map_or_else(
            || format!("message {msg:#x}"),
            |(_, name)| (*name).to_owned(),
        );
        crate::hits::held(&name);
    }
    let original = ORIGINAL.with_borrow(|known| known.get(&(hwnd.0 as isize)).copied());
    let original = original.expect("an edit control's own procedure, stored as it was replaced");
    // SAFETY: `original` is the control's own procedure, as
    // `SetWindowLongPtrW` gave it.
    let procedure = unsafe { std::mem::transmute::<isize, WNDPROC>(original) };
    // SAFETY: passes the message on to the procedure this one replaced.
    unsafe { CallWindowProcW(procedure, hwnd, msg, wparam, lparam) }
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

/// Replaces the edit control's text with `text`, exactly
/// (`WM_SETTEXT`), on the thread that owns it.
pub(crate) fn set_text(edit: HWND, text: &str) {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `units` is NUL-terminated and outlives the call; `edit` is
    // this thread's own control.
    unsafe {
        SendMessageW(
            edit,
            WM_SETTEXT,
            None,
            Some(LPARAM(units.as_ptr() as isize)),
        );
    }
}

/// Gives the edit control the keyboard focus, on the thread that owns it.
pub(crate) fn focus(edit: HWND) -> Result<(), String> {
    // `SetFocus` answers the window that had it, none when none had, so
    // its failure is read from who has it after.
    // SAFETY: `edit` is this thread's own control.
    let _had = unsafe { SetFocus(Some(edit)) };
    // SAFETY: GetFocus has no preconditions.
    if unsafe { GetFocus() } == edit {
        Ok(())
    } else {
        Err("the edit control did not take the focus".to_owned())
    }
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
