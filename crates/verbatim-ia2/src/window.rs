//! The window messages the rewrite's Windows `Platform` sends through the
//! MSAA client: messages whose parameters are plain integers
//! ([`send_integers`]), never one that carries a pointer, so sending them
//! cannot make a window procedure in this process read memory it does not
//! own; and three typed sends whose pointers name buffers of their own,
//! locals of the send, which Windows marshals for these system messages
//! ([`edit_selection`]'s `EM_GETSEL`, [`window_text`]'s `WM_GETTEXT` and
//! [`edit_line`]'s `EM_GETLINE`).
//! A tree view's `HTREEITEM` is such an integer here, but the control
//! treats it as a pointer into its own process, so only item handles the
//! control itself produced are sent back to it.

use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, SetLastError, WIN32_ERROR, WPARAM};
use windows::Win32::UI::Controls::{
    EM_GETLINE, EM_GETLINECOUNT, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINELENGTH,
    LVM_GETITEMCOUNT, TVM_GETITEMSTATE, TVM_GETNEXTITEM, TVM_MAPACCIDTOHTREEITEM,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_GETTEXT, WM_GETTEXTLENGTH,
};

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
    /// `TVM_GETITEMSTATE`: the state bits of a tree view item a mask names.
    TreeViewItemState,
    /// `LVM_GETITEMCOUNT`: how many items a list view holds.
    ListViewItemCount,
    /// `EM_LINEFROMCHAR`: the line of an edit control that holds an offset.
    LineFromChar,
    /// `EM_LINEINDEX`: the offset where a line of an edit control starts.
    LineIndex,
    /// `EM_LINELENGTH`: how long the line holding an offset is.
    LineLength,
    /// `EM_GETLINECOUNT`: how many lines an edit control has.
    LineCount,
    /// `WM_GETTEXTLENGTH`: how many UTF-16 units a window's text has.
    TextLength,
}

impl IntegerMessage {
    /// The message of number `message`, `None` for one not offered.
    #[must_use]
    pub const fn of(message: u32) -> Option<Self> {
        match message {
            TVM_MAPACCIDTOHTREEITEM => Some(Self::TreeViewItemOfChild),
            TVM_GETNEXTITEM => Some(Self::TreeViewNextItem),
            TVM_GETITEMSTATE => Some(Self::TreeViewItemState),
            LVM_GETITEMCOUNT => Some(Self::ListViewItemCount),
            EM_LINEFROMCHAR => Some(Self::LineFromChar),
            EM_LINEINDEX => Some(Self::LineIndex),
            EM_LINELENGTH => Some(Self::LineLength),
            EM_GETLINECOUNT => Some(Self::LineCount),
            WM_GETTEXTLENGTH => Some(Self::TextLength),
            _ => None,
        }
    }

    const fn number(self) -> u32 {
        match self {
            Self::TreeViewItemOfChild => TVM_MAPACCIDTOHTREEITEM,
            Self::TreeViewNextItem => TVM_GETNEXTITEM,
            Self::TreeViewItemState => TVM_GETITEMSTATE,
            Self::ListViewItemCount => LVM_GETITEMCOUNT,
            Self::LineFromChar => EM_LINEFROMCHAR,
            Self::LineIndex => EM_LINEINDEX,
            Self::LineLength => EM_LINELENGTH,
            Self::LineCount => EM_GETLINECOUNT,
            Self::TextLength => WM_GETTEXTLENGTH,
        }
    }
}

/// Sends `message` with integer parameters by `SendMessageTimeoutW`, with
/// `SMTO_BLOCK | SMTO_ERRORONEXIT` and no time limit of its own
/// ([`NO_TIME_LIMIT`]), and answers its result: one
/// call, deciding nothing, for the rewrite's `Platform`, which tells a gone
/// window from a failure. A tree view item handle is sent back only to the control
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
    // SAFETY: every `IntegerMessage` takes plain integers in both
    // parameters, never a pointer into this process.
    unsafe { send(hwnd, message.number(), wparam, lparam) }
}

/// An edit control's selection, its start and end, by `EM_GETSEL` with two
/// `DWORD`s of this send's own, as NVDA reads it
/// (`nvda/source/NVDAObjects/window/edit.py` 424 to 432): they carry the
/// full 32-bit offsets, where the answer holds only 16 bits of each. Sent
/// as [`send_integers`] sends.
///
/// # Errors
///
/// As [`send_integers`]'s.
pub fn edit_selection(hwnd: isize) -> Call<(u32, u32)> {
    let (mut start, mut end) = (0u32, 0u32);
    // SAFETY: `EM_GETSEL` writes a `DWORD` at each pointer, both locals of
    // this function, which Windows marshals into this process; the send
    // returns only once it was answered or the window's thread has ended
    // ([`NO_TIME_LIMIT`]), so neither is written after it returns.
    unsafe {
        send(
            hwnd,
            EM_GETSEL,
            std::ptr::from_mut(&mut start).addr(),
            std::ptr::from_mut(&mut end).addr().cast_signed(),
        )
    }?;
    Ok((start, end))
}

/// A window's text, by `WM_GETTEXT` into a buffer of `length + 2` UTF-16
/// units of this send's own, offering `length + 1`, as NVDA's `windowText`
/// sizes it (`nvda/source/NVDAObjects/window/__init__.py` 234 to 238): the
/// units copied, as many as the answer counts and at most `length`. Sent
/// as [`send_integers`] sends.
///
/// # Errors
///
/// As [`send_integers`]'s, and [`AppFailure::Unreadable`] for a negative
/// count, one past `length`, or a length whose buffer this process cannot allocate, as for a
/// window answering `WM_GETTEXTLENGTH` with 0xFFFFFFFF.
pub fn window_text(hwnd: isize, length: u32) -> Call<Vec<u16>> {
    let offered = usize::try_from(length)
        .ok()
        .and_then(|length| length.checked_add(1));
    let Some(offered) = offered else {
        return Err(CallError::Failed(AppFailure::Unreadable));
    };
    let Some(mut buffer) = zeroed_units(offered.saturating_add(1)) else {
        return Err(CallError::Failed(AppFailure::Unreadable));
    };
    // SAFETY: `WM_GETTEXT` writes at most `offered` units, NUL included,
    // into `buffer`, which holds one more and is this function's own;
    // Windows marshals it into this process, and the send returns only
    // once it was answered or the window's thread has ended
    // ([`NO_TIME_LIMIT`]), so it is not written after it returns.
    let copied = unsafe {
        send(
            hwnd,
            WM_GETTEXT,
            offered,
            buffer.as_mut_ptr().addr().cast_signed(),
        )
    }?;
    // The answer counts the units copied, the NUL not among them; a
    // negative count, or one past the buffer, is no count.
    let copied = usize::try_from(copied)
        .ok()
        .filter(|copied| *copied < offered)
        .ok_or(CallError::Failed(AppFailure::Unreadable))?;
    buffer.truncate(copied);
    Ok(buffer)
}

/// Line `line` of an edit control, counted from 0, by `EM_GETLINE` into a
/// buffer of `length` UTF-16 units of this send's own, its first word
/// holding that size as the message asks
/// (<https://learn.microsoft.com/windows/win32/controls/em-getline>): the
/// units copied, as many as the answer counts and at most `length`, no line
/// break among them. A `length` of 0 copies nothing and is not sent. Sent as
/// [`send_integers`] sends.
///
/// # Errors
///
/// As [`send_integers`]'s, and [`AppFailure::Unreadable`] for a negative
/// count or one past the buffer.
pub fn edit_line(hwnd: isize, line: u32, length: u16) -> Call<Vec<u16>> {
    if length == 0 {
        return Ok(Vec::new());
    }
    let mut buffer = vec![0u16; usize::from(length)];
    if let Some(size) = buffer.first_mut() {
        *size = length;
    }
    let Ok(line) = usize::try_from(line) else {
        return Err(CallError::Failed(AppFailure::Unreadable));
    };
    // SAFETY: `EM_GETLINE` writes at most the size its buffer's first word
    // gives, `length` units, into `buffer`, which holds that many and is
    // this function's own; Windows marshals it into this process, and the
    // send returns only once it was answered or the window's thread has
    // ended ([`NO_TIME_LIMIT`]), so it is not written after it returns.
    let copied = unsafe {
        send(
            hwnd,
            EM_GETLINE,
            line,
            buffer.as_mut_ptr().addr().cast_signed(),
        )
    }?;
    // A negative count, or one past the buffer, is no count.
    let copied = usize::try_from(copied)
        .ok()
        .filter(|copied| *copied <= usize::from(length))
        .ok_or(CallError::Failed(AppFailure::Unreadable))?;
    buffer.truncate(copied);
    Ok(buffer)
}

/// A buffer of `units` zeroed UTF-16 units, or `None` when it cannot be
/// allocated: its size is the application's answer, so a failure is the
/// read's, not this process's end.
fn zeroed_units(units: usize) -> Option<Vec<u16>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(units).ok()?;
    buffer.resize(units, 0u16);
    Some(buffer)
}

/// Sends `message` by `SendMessageTimeoutW`, with
/// `SMTO_BLOCK | SMTO_ERRORONEXIT` and no time limit of its own
/// ([`NO_TIME_LIMIT`]), and answers its result.
///
/// # Safety
///
/// Each parameter is a plain integer, or a pointer to memory of the
/// caller's that the message may read or write as its documentation says
/// and that outlives this call.
unsafe fn send(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> Call<isize> {
    let mut result = 0usize;
    // SAFETY: clears this thread's last error, so that one read after a
    // failure is the send's.
    unsafe { SetLastError(WIN32_ERROR(0)) };
    // SAFETY: the parameters are as the caller's contract says; any handle
    // is tolerated, failing for an invalid one; the result is a local.
    let sent = unsafe {
        SendMessageTimeoutW(
            handle(hwnd),
            message,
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

#[cfg(test)]
mod tests {
    use super::zeroed_units;

    /// A buffer too large to allocate is a miss, not an abort; this one's
    /// size overflows before any allocation is tried.
    #[test]
    fn an_unallocatable_buffer_is_none() {
        assert_eq!(zeroed_units(usize::MAX / 2), None);
        assert_eq!(zeroed_units(3), Some(vec![0, 0, 0]));
    }
}
