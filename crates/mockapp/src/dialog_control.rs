//! The real Win32 controls of a dialog for the MSAA backend, each made from a
//! fixture node by its `native`: `check_box` (of three
//! states, the third its node's `mixed`), `push_button`, `radio_buttons` (a group whose
//! children are the buttons), `combo_box` (a drop-down list whose children are
//! its choices), `list_box` (whose children are its items, several of which can
//! be selected, a range by Shift with an arrow key), `slider` and
//! `progress_bar`. Each is at its node's `location`, in the host
//! window's client coordinates, and starts as its states and value say, but
//! only the buttons take `disabled`. A
//! client changes one as its user would, by the control's own messages, which
//! any process may send. A combo box or a slider with a name has a label of
//! that name made before it, as a dialog template gives one.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{
    BST_CHECKED, BST_INDETERMINATE, ICC_BAR_CLASSES, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX,
    INITCOMMONCONTROLSEX_ICC, InitCommonControlsEx, PBM_SETPOS, PROGRESS_CLASSW, TRACKBAR_CLASSW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_SETCHECK, BS_AUTO3STATE, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_PUSHBUTTON, CB_ADDSTRING,
    CB_SETCURSEL, CBS_DROPDOWNLIST, CreateWindowExW, HMENU, LB_ADDSTRING, LBS_EXTENDEDSEL,
    SendMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_USER, WS_CHILD, WS_DISABLED, WS_GROUP,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

use verbatim_model::State;

use crate::fixture::FixtureNode;

/// `TBM_SETPOS`, which the `windows` crate has not. A slider's range is its
/// class's own, 0 to 100.
const TBM_SETPOS: u32 = WM_USER + 5;

/// The class of a check box and of a radio button.
const BUTTON: PCWSTR = w!("BUTTON");

/// Creates the check box `node` describes inside `parent`.
///
/// # Errors
///
/// The window creation's error.
pub(crate) fn check_box(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    let kind = if node.states.contains(State::Mixed) {
        BS_AUTO3STATE
    } else {
        BS_AUTOCHECKBOX
    };
    let style = WS_TABSTOP.0 | WS_GROUP.0 | kind.cast_unsigned();
    button(parent, node, style)
}

/// Creates the push button `node` describes inside `parent`.
///
/// # Errors
///
/// The window creation's error.
pub(crate) fn push_button(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    let style = WS_TABSTOP.0 | WS_GROUP.0 | BS_PUSHBUTTON.cast_unsigned();
    button(parent, node, style)
}

/// Creates a radio button for each child of `node` inside `parent`, one group,
/// so that choosing one clears another.
///
/// # Errors
///
/// A window creation's error.
pub(crate) fn radio_buttons(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    for (index, child) in node.children.iter().enumerate() {
        let first = if index == 0 {
            WS_GROUP.0 | WS_TABSTOP.0
        } else {
            0
        };
        button(parent, child, first | BS_AUTORADIOBUTTON.cast_unsigned())?;
    }
    Ok(())
}

/// Creates the combo box `node` describes inside `parent`, its children the
/// choices, the one with the state `selected` chosen.
///
/// # Errors
///
/// A window creation's error.
pub(crate) fn combo_box(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    label(parent, node)?;
    let style = WS_TABSTOP.0 | WS_GROUP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST.cast_unsigned();
    let combo = window(parent, w!("COMBOBOX"), PCWSTR::null(), style, node.location)?;
    for (index, choice) in node.children.iter().enumerate() {
        let text = to_wide(choice.name.as_deref().unwrap_or_default());
        send(combo, CB_ADDSTRING, 0, text.as_ptr() as isize);
        if choice.states.contains(State::Selected) {
            send(combo, CB_SETCURSEL, index, 0);
        }
    }
    Ok(())
}

/// Creates the list box `node` describes inside `parent`, its children the
/// items, none selected.
///
/// # Errors
///
/// The window creation's error.
pub(crate) fn list_box(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    let style = WS_TABSTOP.0 | WS_GROUP.0 | LBS_EXTENDEDSEL.cast_unsigned();
    let list = window(parent, w!("LISTBOX"), PCWSTR::null(), style, node.location)?;
    for item in &node.children {
        let text = to_wide(item.name.as_deref().unwrap_or_default());
        send(list, LB_ADDSTRING, 0, text.as_ptr() as isize);
    }
    Ok(())
}

/// Creates the slider `node` describes inside `parent`, at the position its
/// `value` is, 0 with none.
///
/// # Errors
///
/// A window creation's error.
pub(crate) fn slider(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    let style = WS_TABSTOP.0 | WS_GROUP.0;
    let made = bar(parent, node, (ICC_BAR_CLASSES, TRACKBAR_CLASSW), style)?;
    send(made, TBM_SETPOS, 1, position(node));
    Ok(())
}

/// Creates the progress bar `node` describes inside `parent`, at the position
/// its `value` is, 0 with none, of its class's own range, 0 to 100.
///
/// # Errors
///
/// A window creation's error.
pub(crate) fn progress_bar(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    let made = bar(parent, node, (ICC_PROGRESS_CLASS, PROGRESS_CLASSW), 0)?;
    send(made, PBM_SETPOS, position(node).cast_unsigned(), 0);
    Ok(())
}

/// The number `node`'s value is, 0 with none.
fn position(node: &FixtureNode) -> isize {
    let value = node.value.as_deref();
    value.and_then(|value| value.parse().ok()).unwrap_or(0)
}

/// Creates a control of comctl32's `class`, which `classes` registers, with
/// its label.
fn bar(
    parent: HWND,
    node: &FixtureNode,
    (classes, class): (INITCOMMONCONTROLSEX_ICC, PCWSTR),
    style: u32,
) -> windows::core::Result<HWND> {
    label(parent, node)?;
    let _context = crate::common_controls::CommonControls6::activate()?;
    let controls = INITCOMMONCONTROLSEX {
        dwSize: u32::try_from(size_of::<INITCOMMONCONTROLSEX>()).unwrap_or(0),
        dwICC: classes,
    };
    // SAFETY: `controls` is fully initialized and outlives the call.
    let _ = unsafe { InitCommonControlsEx(&raw const controls) };
    window(parent, class, PCWSTR::null(), style, node.location)
}

/// Creates a button of the style `style`, checked as its node's states say.
fn button(parent: HWND, node: &FixtureNode, style: u32) -> windows::core::Result<()> {
    let name = to_wide(node.name.as_deref().unwrap_or_default());
    let name = PCWSTR(name.as_ptr());
    let disabled = if node.states.contains(State::Disabled) {
        WS_DISABLED.0
    } else {
        0
    };
    let made = window(parent, BUTTON, name, style | disabled, node.location)?;
    for (state, check) in [
        (State::Checked, BST_CHECKED),
        (State::Mixed, BST_INDETERMINATE),
    ] {
        if node.states.contains(state) {
            send(made, BM_SETCHECK, check.0 as usize, 0);
        }
    }
    Ok(())
}

/// Creates the label of a control with a name, above its place.
fn label(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    let Some(name) = &node.name else {
        return Ok(());
    };
    let name = to_wide(name);
    let [left, top, width, _] = node.location;
    let above = [left, top.saturating_sub(20), width, 20];
    window(parent, w!("STATIC"), PCWSTR(name.as_ptr()), 0, above)?;
    Ok(())
}

/// Creates a visible child window of `parent`, below those made before it.
fn window(
    parent: HWND,
    class: PCWSTR,
    text: PCWSTR,
    style: u32,
    [left, top, width, height]: [i32; 4],
) -> windows::core::Result<HWND> {
    // SAFETY: a class of the system's or of comctl32, registered before the
    // call; `text` is null or a live, NUL-terminated buffer; `parent` is the
    // host window, created on this thread.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            text,
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | style),
            left,
            top,
            width,
            height,
            Some(parent),
            None::<HMENU>,
            None,
            None,
        )
    }
}

/// Sends `msg` to `control` on this thread.
fn send(control: HWND, msg: u32, wparam: usize, lparam: isize) {
    // SAFETY: `control` is this thread's own; every caller passes parameters
    // the message documents, a pointer to a live text included.
    unsafe { SendMessageW(control, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) };
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
