//! The messages a reader sends an edit control to read its text, as
//! `NVDAObjects/window/edit.py` sends them to one with no rich text. One
//! with rich text needs memory in its process and is not recorded: its
//! messages are misses.

use verbatim_world::format::{Hwnd, Line, MessageLine, WorldTime};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{
    EM_GETLINECOUNT, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINELENGTH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETTEXT, WM_GETTEXTLENGTH,
};

use crate::desktop::handle;

/// The longest text whose lines are asked for, in characters, since each
/// character is asked about.
const LONGEST: usize = 1000;

/// How long a message waits for its answer, in milliseconds.
const TIMEOUT: u32 = 2000;

/// What was last read of the focused edit control.
#[derive(Debug, Default)]
pub struct Edit {
    last: Option<(Hwnd, String, Vec<u8>)>,
}

impl Edit {
    /// Reads the window with the keyboard focus, at `t`, when it is an edit
    /// control. Answers what changed.
    pub fn read(&mut self, t: WorldTime, focus: Option<Hwnd>) -> Vec<Line> {
        let last = self.last.take();
        focus
            .filter(|hwnd| is_edit(handle(*hwnd)))
            .and_then(|hwnd| self.changed(t, hwnd, last))
            .unwrap_or_default()
    }

    fn changed(
        &mut self,
        t: WorldTime,
        hwnd: Hwnd,
        last: Option<(Hwnd, String, Vec<u8>)>,
    ) -> Option<Vec<Line>> {
        let asked = |msg, wparam: usize, buffer: Option<Vec<u8>>, answer: isize| {
            Line::Message(MessageLine {
                t,
                hwnd,
                msg,
                wparam: wparam as u64,
                lparam: 0,
                sent: None,
                answer: answer as i64,
                buffer,
            })
        };
        let window = handle(hwnd);
        let length = ask(window, WM_GETTEXTLENGTH, 0, 0)?;
        let mut wide = vec![0_u16; usize::try_from(length).ok()? + 2];
        let size = wide.len() - 1;
        let to = wide.as_mut_ptr().expose_provenance().cast_signed();
        let copied = ask(window, WM_GETTEXT, size, to)?;
        wide.truncate(usize::try_from(copied).ok()? + 1);
        let text = String::from_utf16_lossy(&wide);
        let (mut start, mut end) = (0_u32, 0_u32);
        let from = (&raw mut start).expose_provenance();
        let to = (&raw mut end).expose_provenance().cast_signed();
        let packed = ask(window, EM_GETSEL, from, to)?;
        let selection = [start.to_le_bytes(), end.to_le_bytes()].concat();
        let last = last.filter(|last| last.0 == hwnd);
        let (same_text, same_selection) =
            last.map_or((false, false), |last| (last.1 == text, last.2 == selection));
        let mut lines = Vec::new();
        if !same_selection {
            let buffer = Some(selection.clone());
            lines.push(asked(EM_GETSEL, 0, buffer, packed));
        }
        if !same_text {
            lines.push(asked(WM_GETTEXTLENGTH, 0, None, length));
            let bytes = wide.iter().flat_map(|unit| unit.to_le_bytes()).collect();
            lines.push(asked(WM_GETTEXT, size, Some(bytes), copied));
            let count = ask(window, EM_GETLINECOUNT, 0, 0)?;
            lines.push(asked(EM_GETLINECOUNT, 0, None, count));
            if wide.len() <= LONGEST {
                let places =
                    (0..wide.len()).flat_map(|at| [(EM_LINEFROMCHAR, at), (EM_LINELENGTH, at)]);
                let starts = (0..usize::try_from(count).ok()?).map(|line| (EM_LINEINDEX, line));
                for (msg, at) in places.chain(starts) {
                    lines.push(asked(msg, at, None, ask(window, msg, at, 0)?));
                }
            }
        }
        self.last = Some((hwnd, text, selection));
        Some(lines)
    }
}

/// Whether a window is an edit control with no rich text.
fn is_edit(hwnd: HWND) -> bool {
    let mut class = [0; 64];
    // SAFETY: the buffer outlives the call; any handle is tolerated.
    let length = unsafe { GetClassNameW(hwnd, &mut class) };
    let length = usize::try_from(length).unwrap_or(0);
    String::from_utf16_lossy(&class[..length]).eq_ignore_ascii_case("edit")
}

/// A message's answer, none when its window does not answer.
fn ask(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    let mut answer = 0;
    // SAFETY: the messages sent here write at most to the buffers their
    // parameters name, which outlive the call; the system carries these to
    // another process and back.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            TIMEOUT,
            Some(&raw mut answer),
        )
    };
    (sent.0 != 0).then_some(answer.cast_signed())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use verbatim_world::{Server, SimTime};
    use windows::Win32::UI::Controls::EM_SETSEL;
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

    use super::*;
    use crate::desktop::window;
    use crate::testing::{control, world};

    #[test]
    fn an_edit_controls_text_lines_and_selection_replay() {
        let control = control();
        let hwnd = window(control).expect("a handle");
        ask(control, EM_SETSEL, 5, 8).expect("an answer");
        let mut edit = Edit::default();
        let mut lines = edit.read(WorldTime(10), Some(hwnd));
        assert!(edit.read(WorldTime(20), Some(hwnd)).is_empty());
        ask(control, EM_SETSEL, 8, 8).expect("an answer");
        let moved = edit.read(WorldTime(30), Some(hwnd));
        assert_eq!(moved.len(), 1, "{moved:?}");
        lines.extend(moved);
        // SAFETY: the window made above, on its own thread.
        unsafe { DestroyWindow(control) }.expect("it goes");
        let mut server = Server::new(world(&BTreeMap::new(), &lines));
        let mut read = |t, msg, wparam| {
            let read = server.message(SimTime(t), hwnd, msg, wparam, 0, None);
            let read = read.expect("an answer");
            (read.answer, read.buffer)
        };
        let selection = |start: u8, end: u8| Some(vec![start, 0, 0, 0, end, 0, 0, 0]);
        assert_eq!(read(10, EM_GETSEL, 0).1, selection(5, 8));
        assert_eq!(read(30, EM_GETSEL, 0).1, selection(8, 8));
        assert_eq!(read(10, WM_GETTEXTLENGTH, 0).0, 8);
        let text: Vec<u8> = "one\r\ntwo\0".bytes().flat_map(|byte| [byte, 0]).collect();
        assert_eq!(read(10, WM_GETTEXT, 9), (8, Some(text)));
        assert_eq!(read(10, EM_LINEFROMCHAR, 6).0, 1);
        assert_eq!(read(10, EM_LINEINDEX, 1).0, 5);
        assert_eq!(read(10, EM_LINELENGTH, 5).0, 3);
    }
}
