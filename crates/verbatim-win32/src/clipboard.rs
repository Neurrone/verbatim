//! The clipboard's text. Unlike the crate's other queries it can wait on a program:
//! one that copied its text to be rendered on demand renders it while the read waits,
//! so it runs only on a thread that may wait for ever.
//!
//! Each call opens the clipboard with a window of its own, so that Windows refuses it at
//! once while another call of this process, on another thread, hangs in one. Windows lets
//! two threads in that give it no window, or the same one. While one hangs, no program
//! can use the clipboard.

use std::convert::Infallible;

use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::{ClipboardApi, ClipboardRead, Live, Misses, Recorded};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WS_OVERLAPPED,
};
use windows::core::w;

/// The clipboard, each call of it written by `recorder`.
#[must_use]
pub fn clipboard(recorder: &'static Recorder) -> impl ClipboardApi<Miss = Infallible> {
    Recorded::new(Raw, recorder)
}

/// The live calls.
struct Raw;

impl Misses for Raw {
    type Miss = Infallible;
}

impl Live for Raw {}

impl ClipboardApi for Raw {
    fn text(&mut self, limit: &usize) -> Result<Result<ClipboardRead, i32>, Infallible> {
        let text = text().map_err(|error| error.code().0);
        Ok(text.map(|text| {
            text.map_or(ClipboardRead::NoText, |text| {
                ClipboardRead::of(text, *limit)
            })
        }))
    }
}

/// A message-only window of this thread's, on no desktop, destroyed as it is dropped.
/// It is not `Send`, as the thread that made a window destroys it.
struct Owner(HWND);

impl Owner {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: a predefined class, the message-only parent, no menu or creation
        // data; the drop destroys the window on this thread.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }?;
        Ok(Self(window))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: the window `new` made, on this thread, destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// The clipboard, open on this thread until dropped, closed before its window goes.
struct Open {
    _owner: Owner,
}

impl Open {
    fn new() -> windows::core::Result<Self> {
        let owner = Owner::new()?;
        // SAFETY: opens the clipboard for this thread's own window; the drop closes it.
        unsafe { OpenClipboard(Some(owner.0)) }?;
        Ok(Self { _owner: owner })
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: closes the clipboard this thread opened.
        let _ = unsafe { CloseClipboard() };
    }
}

/// The clipboard's text, none where it holds none, whatever else it holds: files are
/// never read (NVDA's `getClipData`, `api.py` 427
/// to 435). A surrogate with no other half is U+FFFD here, where NVDA keeps it.
///
/// # Errors
///
/// Windows' error where the clipboard is in use, by a program or by another call of
/// this one, or its text was not given.
fn text() -> windows::core::Result<Option<String>> {
    let _open = Open::new()?;
    let format = u32::from(CF_UNICODETEXT.0);
    // SAFETY: takes a format alone.
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(None);
    }
    // SAFETY: the clipboard is open on this thread, and keeps the handle.
    let memory = HGLOBAL(unsafe { GetClipboardData(format) }?.0);
    // SAFETY: the clipboard's own handle, whose size bounds the read below.
    let units = unsafe { GlobalSize(memory) }.div_euclid(size_of::<u16>());
    // SAFETY: as above, unlocked below.
    let data = unsafe { GlobalLock(memory) }.cast::<u16>();
    if data.is_null() {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: the locked allocation holds `units` units, aligned as global memory is,
    // which nothing changes while the clipboard is open here.
    let held = unsafe { std::slice::from_raw_parts(data, units) };
    let text: Vec<u16> = held.iter().copied().take_while(|unit| *unit != 0).collect();
    // SAFETY: unlocks the lock taken above; `held` is not used after.
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(Some(String::from_utf16_lossy(&text)))
}
