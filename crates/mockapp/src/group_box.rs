//! A real Win32 group box for the MSAA backend: a fixture node with
//! `"native": "group_box"` becomes a `Button` of the style `BS_GROUPBOX`,
//! and each of its children, whatever its role, a push button made after it
//! in the same window, as a dialog template lists a group box before what is
//! in it. Each has its node's name and is at its node's `location`, in the
//! host window's client coordinates, so a fixture says which the box holds.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_GROUPBOX, BS_PUSHBUTTON, CreateWindowExW, HMENU, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD,
    WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

use crate::fixture::FixtureNode;

/// Creates the group box `node` describes, then its children, inside
/// `parent`.
///
/// # Errors
///
/// A window creation's error.
pub(crate) fn create(parent: HWND, node: &FixtureNode) -> windows::core::Result<()> {
    button(parent, node, BS_GROUPBOX)?;
    for child in &node.children {
        button(parent, child, BS_PUSHBUTTON)?;
    }
    Ok(())
}

/// Creates a button of the kind `kind`, below the buttons made before it.
fn button(parent: HWND, node: &FixtureNode, kind: i32) -> windows::core::Result<()> {
    let name = node.name.as_deref().unwrap_or_default();
    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let style = WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | kind.cast_unsigned());
    let [left, top, width, height] = node.location;
    // SAFETY: the system's button class; `name` is a live, NUL-terminated
    // buffer for the call; `parent` is the host window, created on this
    // thread.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            PCWSTR(name.as_ptr()),
            style,
            left,
            top,
            width,
            height,
            Some(parent),
            None::<HMENU>,
            None,
            None,
        )
    }?;
    Ok(())
}
