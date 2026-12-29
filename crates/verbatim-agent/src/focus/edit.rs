//! A classic edit control's caret, read from the control itself by its
//! messages, whichever UI Automation provider answers for it: the agent's
//! UI Automation client is served such an edit through UI Automation's
//! MSAA proxy, which has no text pattern, both for a Win32 `Edit` and for
//! a Windows Forms text box (`WindowsForms10.EDIT.*`), with Verbatim
//! running or not (measured 2026-12-19).

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::time::Duration;

use verbatim_extension_rules::seen_by_built_in_rules;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Controls::{
    EM_GETEXTENDEDSTYLE, EM_GETLINE, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX, ES_EX_ALLOWEOL_CR,
    ES_EX_ALLOWEOL_LF,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_AUTOHSCROLL, ES_MULTILINE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_TEXTSELECTIONCHANGED, EVENT_OBJECT_VALUECHANGE, GWL_STYLE, GetWindowLongPtrW,
    GetWindowThreadProcessId, RealGetWindowClassW, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT,
    SendMessageTimeoutW, WM_GETTEXT,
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
/// `real` (`RealGetWindowClass`), is a classic edit control: either name is
/// seen as `Edit` by Verbatim's own rules for every program, so a Windows Forms
/// text box and the edit classes of other toolkits count.
pub(crate) fn is_edit_class(class: &str, real: &str) -> bool {
    [class, real]
        .iter()
        .any(|name| seen_by_built_in_rules(name).is("Edit"))
}

/// The caret's offset, in characters from 0 with a line's end as one, as
/// [`characters`] counts, in an edit whose first `units` UTF-16 units
/// come before it.
fn caret_in(units: &[u16]) -> io::Result<u32> {
    characters(&String::from_utf16_lossy(units))
}

/// The caret's offset, counted as [`caret_in`] counts, in an edit whose
/// every line ends in a hard break, `\r\n`: two units and one character,
/// so the lines before the caret's hold `start - line` characters. The
/// caret is on line `line`, which starts at unit `start`, `reach` units
/// into it; `before` is the line's copy (`EM_GETLINE`) up to the caret,
/// which leaves out the line's break. A caret past the copy stands
/// between the break's `\r` and its `\n`, one character further on.
///
/// A character outside the basic plane is two units and one character, so
/// one on an earlier line counts as two: the line indexes cannot show it.
///
/// # Errors
///
/// Returns an error if the line indexes are not of such an edit: a line
/// starting before its own index's breaks, or a caret more than one unit
/// past its line's text.
fn caret_by_lines(line: u32, start: u32, before: &[u16], reach: u32) -> io::Result<u32> {
    let copied = u32::try_from(before.len()).map_err(io::Error::other)?;
    let past = reach.checked_sub(copied).filter(|past| *past <= 1);
    let (Some(earlier), Some(past)) = (start.checked_sub(line), past) else {
        return Err(io::Error::other(format!(
            "line {line} at unit {start} with the caret {reach} units in and {copied} copied is not a line of an edit whose every line ends in a hard break"
        )));
    };
    Ok(earlier + caret_in(before)? + past)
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
    /// units, whole past 65,535), counted in characters. Where every line
    /// ends in a hard break, its line and that line's text before it
    /// count it ([`caret_by_lines`]), so the text box under measurement
    /// copies no more than one line for the check; otherwise it is
    /// counted over the whole text before it ([`Self::caret_over_text`]).
    fn caret(&self) -> io::Result<u32> {
        let end = self.selection_end()?;
        match self.caret_line(end)? {
            Some((line, start, before)) => {
                caret_by_lines(line, start, &before, end.saturating_sub(start))
            }
            None => self.caret_over_text(end),
        }
    }

    /// Whether every line of the edit ends in a hard break, `\r\n`: a
    /// single-line edit, holding one line, or a multi-line one that does
    /// not wrap (`ES_AUTOHSCROLL`), whose lines end only at a break, and
    /// whose breaks are only `\r\n` (no `ES_EX_ALLOWEOL_CR` or `_LF`).
    /// A wrapped line ends in no break, or in a soft one, `\r\r\n`,
    /// after `EM_FMTLINES`, so its lines' indexes do not count breaks.
    fn lines_end_in_hard_breaks(&self) -> io::Result<bool> {
        // SAFETY: a style read of a window handle; a gone window reads 0.
        let style = unsafe { GetWindowLongPtrW(self.window, GWL_STYLE) };
        let flag = |bit: i32| style & isize::try_from(bit).unwrap_or(0) != 0;
        if !flag(ES_MULTILINE) {
            return Ok(true);
        }
        if !flag(ES_AUTOHSCROLL) {
            return Ok(false);
        }
        // SAFETY: no pointer among the parameters. An edit before common
        // controls 6 answers 0, and has no other break.
        let extended = unsafe { self.send(EM_GETEXTENDEDSTYLE, 0, 0) }?;
        let lone = usize::try_from(ES_EX_ALLOWEOL_CR | ES_EX_ALLOWEOL_LF).unwrap_or(usize::MAX);
        Ok(extended & lone == 0)
    }

    /// The selection's end, `EM_GETSEL`'s, in UTF-16 units.
    fn selection_end(&self) -> io::Result<u32> {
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
        Ok(ends[1])
    }

    /// The caret's line, that line's first unit and its text before the
    /// caret at unit `end`, read by the line messages, where every line
    /// ends in a hard break ([`Self::lines_end_in_hard_breaks`]) and the
    /// text fits one copy (`EM_GETLINE` takes its length in 16 bits);
    /// `None` otherwise.
    fn caret_line(&self, end: u32) -> io::Result<Option<(u32, u32, Vec<u16>)>> {
        if !self.lines_end_in_hard_breaks()? {
            return Ok(None);
        }
        let end = usize::try_from(end).map_err(io::Error::other)?;
        // SAFETY: no pointer among the parameters, here and in the next.
        let line = unsafe { self.send(EM_LINEFROMCHAR, end, 0) }?;
        // SAFETY: as above.
        let start = unsafe { self.send(EM_LINEINDEX, line, 0) }?;
        let Some(reach) = end.checked_sub(start) else {
            return Err(io::Error::other(format!(
                "the caret at unit {end} is before its line {line}'s start at {start}; {}",
                self.facts()
            )));
        };
        let Ok(length) = u16::try_from(reach) else {
            return Ok(None);
        };
        let mut before = vec![0u16; usize::from(length).max(1)];
        let copied = if length == 0 {
            0
        } else {
            before[0] = length;
            // SAFETY: `EM_GETLINE` writes at most the units its buffer's
            // first word names, `length`, into `before`, which holds them.
            // Should the edit give up the send and write later, the buffer
            // is leaked below so the write lands in memory still this
            // process's.
            let copied =
                unsafe { self.send(EM_GETLINE, line, before.as_mut_ptr().addr().cast_signed()) };
            match copied {
                Ok(copied) => copied,
                Err(error) => {
                    before.leak();
                    return Err(error);
                }
            }
        };
        before.truncate(copied.min(usize::from(length)));
        let narrow = |value: usize| u32::try_from(value).map_err(io::Error::other);
        Ok(Some((narrow(line)?, narrow(start)?, before)))
    }

    /// The caret at unit `end`, counted over the whole text before it
    /// (`WM_GETTEXT`), for an edit whose lines' indexes do not count its
    /// breaks or whose caret's line is too long for one copy.
    fn caret_over_text(&self, end: u32) -> io::Result<u32> {
        let units = usize::try_from(end).map_err(io::Error::other)?;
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

    /// The caret at unit `at` of `text`, counted as [`caret_by_lines`]
    /// counts it from what an edit whose lines end only at `\r\n` answers:
    /// the line holding `at`, its first unit, and its text up to `at`
    /// without its break.
    fn by_lines(text: &str, at: usize) -> u32 {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut starts = vec![0];
        starts.extend(
            units
                .windows(2)
                .enumerate()
                .filter(|(_, pair)| *pair == [0x0D, 0x0A])
                .map(|(index, _)| index + 2),
        );
        let line = starts.iter().rposition(|start| *start <= at).unwrap();
        let start = starts[line];
        let ends = starts.get(line + 1).map_or(units.len(), |next| next - 2);
        let before = &units[start..at.min(ends)];
        let narrow = |value: usize| u32::try_from(value).unwrap();
        caret_by_lines(narrow(line), narrow(start), before, narrow(at - start)).unwrap()
    }

    #[test]
    fn the_caret_counted_by_lines_is_counted_as_over_the_text() {
        for text in [
            "",
            "alpha\r\nbeta",
            "a\r\n\r\nb\r\n",
            "a\nb\rc\r\nd",
            "x\r\r\ny",
            "one\r\na\u{1F600}b",
        ] {
            let units: Vec<u16> = text.encode_utf16().collect();
            for at in 0..=units.len() {
                assert_eq!(
                    by_lines(text, at),
                    caret_in(&units[..at]).unwrap(),
                    "{text:?} at {at}"
                );
            }
        }
    }

    #[test]
    fn a_character_outside_the_basic_plane_on_an_earlier_line_counts_as_two() {
        assert_eq!(by_lines("\u{1F600}\r\nb", 4), 3);
        assert_eq!(
            caret_in(&"\u{1F600}\r\nb".encode_utf16().collect::<Vec<_>>()[..4]).unwrap(),
            2
        );
    }

    #[test]
    fn line_indexes_of_another_edit_are_an_error() {
        // A line starting before its own index's breaks: a wrapped line.
        assert!(caret_by_lines(3, 2, &[], 0).is_err());
        // A caret two units past its line's text.
        assert!(caret_by_lines(0, 0, &[0x61], 3).is_err());
    }
}
