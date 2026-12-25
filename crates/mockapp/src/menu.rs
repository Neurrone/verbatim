//! A real popup menu of Windows', opened over the host window
//! (`popup-menu`), so a client reads it through Windows' own menu objects and
//! hears the events Windows raises for it.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, MF_STRING, TPM_NONOTIFY, TrackPopupMenu,
};
use windows::core::PCWSTR;

/// Opens a menu of `items` over `owner`, acknowledges the command once it is
/// made, and returns when it has closed: until then Windows runs the thread's
/// messages from the menu's own loop, which takes keys posted to the thread as
/// the user's, and later commands are applied from it.
pub(crate) fn popup(owner: HWND, items: &[String]) -> Result<(), String> {
    let failed = |error: windows::core::Error| error.to_string();
    // SAFETY: no preconditions; the menu is destroyed below.
    let menu = unsafe { CreatePopupMenu() }.map_err(failed)?;
    let made = items.iter().enumerate().try_for_each(|(index, item)| {
        let text: Vec<u16> = item.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: this thread's own menu, which copies the live text.
        unsafe { AppendMenuW(menu, MF_STRING, index + 1, PCWSTR(text.as_ptr())) }
    });
    if made.is_ok() {
        crate::window::acknowledge("applied");
        // Its answer is whether an item was chosen.
        // SAFETY: this thread's own menu and window.
        let _ = unsafe { TrackPopupMenu(menu, TPM_NONOTIFY, 100, 100, None, owner, None) };
    }
    // SAFETY: the menu made above, which has closed.
    let destroyed = unsafe { DestroyMenu(menu) };
    if made.is_ok() {
        // The command is answered already.
        if let Err(error) = destroyed {
            eprintln!("mockapp: a popup menu was not destroyed: {error}");
        }
        return Ok(());
    }
    made.map_err(failed)
}
