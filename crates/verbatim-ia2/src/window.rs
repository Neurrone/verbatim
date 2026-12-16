//! The window messages the rewrite's Windows `Platform` sends through the
//! MSAA client ([`send_integers`]): only messages whose parameters are
//! plain integers are offered, never one that carries a pointer, so
//! sending them cannot make a window procedure in this process read memory
//! it does not own. A tree view's `HTREEITEM` is such an integer here, but
//! the control treats it as a pointer into its own process, so only item
//! handles the control itself produced are sent back to it.

use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, SetLastError, WIN32_ERROR, WPARAM};
use windows::Win32::UI::Controls::{LVM_GETITEMCOUNT, TVM_GETNEXTITEM, TVM_MAPACCIDTOHTREEITEM};
use windows::Win32::UI::WindowsAndMessaging::{SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW};

use verbatim_windows_calls::failure::{AppFailure, Call, CallError};

/// The `HWND` for a handle value.
fn handle(hwnd: isize) -> HWND {
    verbatim_win32::window::hwnd(hwnd)
}

/// The time limit a message is sent with: the largest that waits, about 24.8
/// days, so the send returns only once the window procedure has answered
/// or, with `SMTO_ERRORONEXIT`, once the window's thread has ended, the
/// one way to tell when a message was answered, and so when a buffer it
/// carries may be freed. `SendMessageTimeoutW` takes a limit above
/// `i32::MAX` milliseconds as passed at once: with `u32::MAX` and one less
/// it failed with `ERROR_TIMEOUT` before a held message was answered
/// (measured 2026-11-06).
const NO_TIME_LIMIT: u32 = 0x7FFF_FFFF;

/// A message whose parameters and answer are plain integers, which the
/// rewrite's Windows `Platform` may send by its number: only these, so that
/// no message it sends carries a pointer into this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegerMessage {
    /// `TVM_MAPACCIDTOHTREEITEM`: a tree view item for an MSAA child id.
    TreeViewItemOfChild,
    /// `TVM_GETNEXTITEM`: a tree view item related to another.
    TreeViewNextItem,
    /// `LVM_GETITEMCOUNT`: how many items a list view holds.
    ListViewItemCount,
}

impl IntegerMessage {
    /// The message of number `message`, `None` for one not offered.
    #[must_use]
    pub const fn of(message: u32) -> Option<Self> {
        match message {
            TVM_MAPACCIDTOHTREEITEM => Some(Self::TreeViewItemOfChild),
            TVM_GETNEXTITEM => Some(Self::TreeViewNextItem),
            LVM_GETITEMCOUNT => Some(Self::ListViewItemCount),
            _ => None,
        }
    }

    const fn number(self) -> u32 {
        match self {
            Self::TreeViewItemOfChild => TVM_MAPACCIDTOHTREEITEM,
            Self::TreeViewNextItem => TVM_GETNEXTITEM,
            Self::ListViewItemCount => LVM_GETITEMCOUNT,
        }
    }
}

/// Sends `message` with integer parameters by `SendMessageTimeoutW`, with
/// `SMTO_BLOCK | SMTO_ERRORONEXIT` and no time limit of its own
/// ([`NO_TIME_LIMIT`]), and answers its result: one
/// call, deciding nothing, for the rewrite's `Platform`, which tells a gone
/// window from a failure (`docs/design/recording.md`, "The replay build's
/// amendment"). A tree view item handle is sent back only to the control
/// that produced it, as the callers' steps take it from that control's own
/// answer.
///
/// # Errors
///
/// [`CallError::Failed`] with the thread's last error after the send failed,
/// as an `HRESULT`, or [`AppFailure::Unreadable`] when it set none: never
/// [`CallError::Gone`], which the caller asks Windows.
pub fn send_integers(
    hwnd: isize,
    message: IntegerMessage,
    wparam: usize,
    lparam: isize,
) -> Call<isize> {
    let mut result = 0usize;
    // SAFETY: clears this thread's last error, so that one read after a
    // failure is the send's.
    unsafe { SetLastError(WIN32_ERROR(0)) };
    // SAFETY: every `IntegerMessage` takes plain integers in both
    // parameters, never a pointer into this process; any handle is
    // tolerated, failing for an invalid one; the result is a local.
    let sent = unsafe {
        SendMessageTimeoutW(
            handle(hwnd),
            message.number(),
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_BLOCK | SMTO_ERRORONEXIT,
            NO_TIME_LIMIT,
            Some(&raw mut result),
        )
    };
    if sent.0 == 0 {
        // SAFETY: GetLastError reads this thread's last error.
        let code = unsafe { GetLastError() }.to_hresult().0;
        return Err(CallError::Failed(AppFailure::of_code(code)));
    }
    Ok(result.cast_signed())
}
