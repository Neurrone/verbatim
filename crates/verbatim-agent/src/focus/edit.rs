//! A classic edit control's caret, read from the control itself by its
//! messages, whichever UI Automation provider answers for it: the agent's
//! UI Automation client is served such an edit through UI Automation's
//! MSAA proxy, which has no text pattern, both for a Win32 `Edit` and for
//! a Windows Forms text box (`WindowsForms10.EDIT.*`), with Verbatim
//! running or not (measured 2026-12-19).

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Controls::EM_GETSEL;
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_TEXTSELECTIONCHANGED,
    EVENT_OBJECT_VALUECHANGE, GetWindowThreadProcessId, RealGetWindowClassW, SMTO_ABORTIFHUNG,
    SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_GETTEXT,
};

use crate::evidence::characters;
use crate::wait::{Events, until_read};

/// How long the edit has to answer one message; it answers at once
/// unless its thread is busy, and a busy thread fails the read.
const ANSWER_LIMIT_MS: u32 = 5000;

/// The events after which the caret is read again: the caret moving, the
/// text or selection changing, and the edit going.
const CARET_EVENTS: [(u32, u32); 4] = [
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY),
    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
    (EVENT_OBJECT_VALUECHANGE, EVENT_OBJECT_VALUECHANGE),
    (
        EVENT_OBJECT_TEXTSELECTIONCHANGED,
        EVENT_OBJECT_TEXTSELECTIONCHANGED,
    ),
];

/// Whether a window of class `class`, whose class Windows reports as
/// `real` (`RealGetWindowClass`), is a classic edit control: either name,
/// normalized as NVDA normalizes a class, is `Edit`, so a Windows Forms
/// text box and NVDA's mapped edit classes count.
pub(crate) fn is_edit_class(class: &str, real: &str) -> bool {
    [class, real]
        .iter()
        .any(|name| verbatim_window_classes::normalize(name) == "Edit")
}

/// The caret's offset, in characters from 0 with a line's end as one, as
/// [`characters`] counts, in an edit whose first `units` UTF-16 units
/// come before it.
fn caret_in(units: &[u16]) -> io::Result<u32> {
    characters(&String::from_utf16_lossy(units))
}

/// A focused classic edit control, with the process and thread it
/// belongs to.
pub(crate) struct ClassicEdit {
    window: HWND,
    class: String,
    pid: u32,
    thread: u32,
}

impl ClassicEdit {
    /// `window`, when it is a classic edit control ([`is_edit_class`]).
    pub(crate) fn of(window: HWND) -> Option<Self> {
        let class = super::class_name(window);
        let mut real = [0u16; 256];
        // SAFETY: `real` is a local buffer of the length passed.
        let length = unsafe { RealGetWindowClassW(window, &mut real) };
        let real = usize::try_from(length)
            .ok()
            .and_then(|length| real.get(..length))
            .map_or_else(String::new, String::from_utf16_lossy);
        if !is_edit_class(&class, &real) {
            return None;
        }
        let mut pid = 0;
        // SAFETY: `pid` is a local the call fills in.
        let thread = unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
        (thread != 0).then_some(Self {
            window,
            class,
            pid,
            thread,
        })
    }

    /// What the edit is, for a wait that ended without its caret.
    fn facts(&self) -> String {
        format!(
            "a classic edit read by its messages: class {:?}, window {:#x}, pid {}",
            self.class, self.window.0 as isize, self.pid
        )
    }

    /// Sends `message` with `wparam` and `lparam`, and answers its result.
    ///
    /// # Safety
    ///
    /// A pointer among the parameters names memory that stays this
    /// process's for its life, since the edit may write it after a send
    /// that gave up.
    unsafe fn send(&self, message: u32, wparam: usize, lparam: isize) -> io::Result<usize> {
        let mut answer = 0usize;
        // SAFETY: as the caller's contract says; the answer is a local.
        let sent = unsafe {
            SendMessageTimeoutW(
                self.window,
                message,
                WPARAM(wparam),
                LPARAM(lparam),
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                ANSWER_LIMIT_MS,
                Some(&raw mut answer),
            )
        };
        if sent.0 == 0 {
            return Err(io::Error::other(format!(
                "the focused edit did not answer message {message:#x} within {ANSWER_LIMIT_MS} ms: {}; {}",
                windows::core::Error::from_thread(),
                self.facts()
            )));
        }
        Ok(answer)
    }

    /// The caret's offset: the selection's end (`EM_GETSEL`, in UTF-16
    /// units, whole past 65,535), counted in characters over the text
    /// before it (`WM_GETTEXT`).
    fn caret(&self) -> io::Result<u32> {
        let mut ends = Box::new([0u32; 2]);
        let [start, end] = &mut *ends;
        // SAFETY: `EM_GETSEL` writes a `DWORD` at each pointer, which
        // Windows marshals into this process. Should the edit give up the
        // send and write later, the words are leaked below so the write
        // lands in memory still this process's.
        let selected = unsafe {
            self.send(
                EM_GETSEL,
                std::ptr::from_mut(start).addr(),
                std::ptr::from_mut(end).addr().cast_signed(),
            )
        };
        if let Err(error) = selected {
            Box::leak(ends);
            return Err(error);
        }
        let units = usize::try_from(ends[1]).map_err(io::Error::other)?;
        let mut before = vec![0u16; units.saturating_add(1)];
        // SAFETY: `WM_GETTEXT` writes at most `units + 1` units, NUL
        // included, into `before`, which holds them. Should the edit give
        // up the send and write later, the buffer is leaked below so the
        // write lands in memory still this process's.
        let copied = unsafe {
            self.send(
                WM_GETTEXT,
                before.len(),
                before.as_mut_ptr().addr().cast_signed(),
            )
        };
        let copied = match copied {
            Ok(copied) => copied,
            Err(error) => {
                before.leak();
                return Err(error);
            }
        };
        before.truncate(copied.min(units));
        caret_in(&before)
    }

    /// Waits up to `timeout` for the caret's offset to be `want`, reading
    /// it now and after each event of the edit's thread, and returns the
    /// last one read, with the edit's facts when it was not `want`. The
    /// edit's process ending fails the wait at once, naming it.
    ///
    /// # Errors
    ///
    /// Returns an error if the process cannot be watched, it ended, or a
    /// read fails.
    pub(crate) fn caret_offset(
        &self,
        want: u32,
        timeout: Duration,
    ) -> io::Result<(u32, Option<String>)> {
        // SAFETY: a query-and-wait open of a plain process id; owned below.
        let process = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                self.pid,
            )
        }
        .map_err(|error| {
            io::Error::other(format!("process {} cannot be watched: {error}", self.pid))
        })?;
        // SAFETY: a handle just opened, owned here alone.
        let process = unsafe { OwnedHandle::from_raw_handle(process.0) };
        let handle = HANDLE(process.as_raw_handle());
        let events = Events {
            ranges: &CARET_EVENTS,
            process: self.pid,
            thread: self.thread,
            any_object: true,
            handles: &[handle],
        };
        let mut last = None;
        let met = until_read(
            &events,
            || {
                // SAFETY: a zero-time wait on a handle this function owns.
                if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
                    return Err(io::Error::other(format!(
                        "the focused text's process ended: {}",
                        self.facts()
                    )));
                }
                let offset = self.caret()?;
                last = Some(offset);
                Ok((offset == want).then_some(()))
            },
            timeout,
        )?;
        let last = last.ok_or_else(|| io::Error::other("the caret was not read"))?;
        Ok((last, met.is_none().then(|| self.facts())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_is_known_by_its_class_or_its_real_class() {
        assert!(is_edit_class("Edit", "Edit"));
        assert!(is_edit_class("EDIT", ""));
        assert!(is_edit_class(
            "WindowsForms10.EDIT.app.0.34f5582_r6_ad1",
            "WindowsForms10.EDIT.app.0.34f5582_r6_ad1"
        ));
        assert!(is_edit_class("SomeAppEdit", "Edit"));
        assert!(!is_edit_class("RichEditD2DPT", "RichEditD2DPT"));
        assert!(!is_edit_class(
            "WindowsForms10.RichEdit20W.app.0.1",
            "RichEdit20W"
        ));
    }

    #[test]
    fn the_caret_counts_characters_a_line_end_as_one() {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        assert_eq!(caret_in(&units("")).unwrap(), 0);
        assert_eq!(caret_in(&units("alpha\r\nbeta")).unwrap(), 10);
        assert_eq!(caret_in(&units("a\nb")).unwrap(), 3);
        // A character outside the basic plane is two units and one
        // character.
        assert_eq!(caret_in(&units("a\u{1F600}b")).unwrap(), 3);
    }
}
