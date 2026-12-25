//! A real Win32 list view for the MSAA backend: a fixture node with
//! `"native": "list_view"` becomes a comctl32 `SysListView32` in the report
//! view, its `columns` (each a header and a width in pixels; a width of 0
//! hides the column) its columns, and its `list_item` children its items:
//! an item's name is its first column's text, and its value, split at each
//! `|`, the texts of the columns after it. It is made in an activation
//! context for Common Controls version 6, as real applications declare it.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{
    ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, LIST_VIEW_ITEM_STATE_FLAGS,
    LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_STATE, LVIF_TEXT, LVIS_FOCUSED,
    LVIS_SELECTED, LVITEMW, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETITEMSTATE, LVM_SETITEMTEXTW,
    LVS_REPORT, WC_LISTVIEWW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, FindWindowExW, HMENU, SendMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD,
    WS_VISIBLE,
};
use windows::core::{PCWSTR, PWSTR};

use verbatim_model::{Role, State};

use crate::fixture::FixtureNode;

/// Creates the list view `node` describes inside `parent`.
///
/// # Errors
///
/// The window creation's error.
pub(crate) fn create(parent: HWND, node: &FixtureNode) -> windows::core::Result<HWND> {
    let context = crate::common_controls::CommonControls6::activate()?;
    let created = create_in_context(parent, node);
    drop(context);
    created
}

/// [`create`], with Common Controls version 6 active.
fn create_in_context(parent: HWND, node: &FixtureNode) -> windows::core::Result<HWND> {
    let controls = INITCOMMONCONTROLSEX {
        dwSize: u32::try_from(size_of::<INITCOMMONCONTROLSEX>()).unwrap_or(0),
        dwICC: ICC_LISTVIEW_CLASSES,
    };
    // SAFETY: `controls` is fully initialized and outlives the call.
    let _ = unsafe { InitCommonControlsEx(&raw const controls) };
    let style = WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | LVS_REPORT);
    // One whose fixture gives no place is 400 pixels by 300.
    let [left, top, width, height] = match node.location {
        [0, 0, 0, 0] => [0, 0, 400, 300],
        place => place,
    };
    // SAFETY: comctl32's list view class; `parent` is the host window,
    // created on this thread.
    let list = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WC_LISTVIEWW,
            PCWSTR::null(),
            style,
            left,
            top,
            width,
            height,
            Some(parent),
            Some(HMENU(std::ptr::without_provenance_mut(usize::from(
                node.control_id,
            )))),
            None,
            None,
        )
    }?;
    for (index, (header, width)) in node.columns.iter().enumerate() {
        let mut text = to_wide(header);
        let column = LVCOLUMNW {
            mask: LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM,
            cx: *width,
            pszText: PWSTR(text.as_mut_ptr()),
            iSubItem: i32::try_from(index).unwrap_or(0),
            ..Default::default()
        };
        send(
            list,
            LVM_INSERTCOLUMNW,
            index,
            std::ptr::from_ref(&column) as isize,
        );
    }
    let items = node
        .children
        .iter()
        .filter(|item| item.role == Role::ListItem);
    for (index, item) in items.enumerate() {
        let mut text = to_wide(item.name.as_deref().unwrap_or_default());
        let row = i32::try_from(index).unwrap_or(0);
        let state = |held, bit| if item.states.contains(held) { bit } else { 0 };
        let first = LVITEMW {
            mask: LVIF_TEXT | LVIF_STATE,
            state: LIST_VIEW_ITEM_STATE_FLAGS(
                state(State::Selected, LVIS_SELECTED.0) | state(State::Focused, LVIS_FOCUSED.0),
            ),
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0),
            iItem: row,
            pszText: PWSTR(text.as_mut_ptr()),
            ..Default::default()
        };
        send(
            list,
            LVM_INSERTITEMW,
            0,
            std::ptr::from_ref(&first) as isize,
        );
        let rest = item.value.as_deref().unwrap_or_default().split('|');
        for (offset, cell) in rest.enumerate() {
            let mut text = to_wide(cell);
            let subitem = LVITEMW {
                iSubItem: i32::try_from(offset + 1).unwrap_or(0),
                pszText: PWSTR(text.as_mut_ptr()),
                ..Default::default()
            };
            send(
                list,
                LVM_SETITEMTEXTW,
                index,
                std::ptr::from_ref(&subitem) as isize,
            );
        }
    }
    Ok(list)
}

/// `focus-item`: moves the focus of `parent`'s first list view to `row`.
///
/// # Errors
///
/// Why it did not move.
pub(crate) fn focus_item(parent: HWND, row: usize) -> Result<(), String> {
    set_state(parent, Some(row), LVIS_FOCUSED, true)
}

/// `select-item`: selects or clears `row` of `parent`'s first list view, or
/// every row for none.
///
/// # Errors
///
/// Why it did not change.
pub(crate) fn select_item(parent: HWND, row: Option<usize>, on: bool) -> Result<(), String> {
    set_state(parent, row, LVIS_SELECTED, on)
}

/// Sets or clears `state` of `row`, or of every row for none
/// (`LVM_SETITEMSTATE`, whose row is then -1).
fn set_state(
    parent: HWND,
    row: Option<usize>,
    state: LIST_VIEW_ITEM_STATE_FLAGS,
    on: bool,
) -> Result<(), String> {
    // SAFETY: looks among the children of this thread's own window.
    let list = unsafe { FindWindowExW(Some(parent), None, WC_LISTVIEWW, PCWSTR::null()) }
        .map_err(|_| "the window hosts no list view".to_owned())?;
    let change = LVITEMW {
        state: if on {
            state
        } else {
            LIST_VIEW_ITEM_STATE_FLAGS(0)
        },
        stateMask: state,
        ..Default::default()
    };
    let changed = send(
        list,
        LVM_SETITEMSTATE,
        row.unwrap_or(usize::MAX),
        std::ptr::from_ref(&change) as isize,
    );
    if changed == 0 {
        return Err(format!("the list view did not change row {row:?}"));
    }
    Ok(())
}

/// Sends `msg` to the list view on this thread.
fn send(list: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: `list` is this thread's own list view; every caller passes
    // parameters the message documents, pointers to live locals included.
    unsafe { SendMessageW(list, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }.0
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
