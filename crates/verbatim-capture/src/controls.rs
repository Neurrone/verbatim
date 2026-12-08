//! The messages a reader sends the control with the keyboard focus: to an
//! edit control with no rich text as `NVDAObjects/window/edit.py` sends them,
//! and to a list view as `NVDAObjects/IAccessible/sysListView32.py` does.
//! Those that need memory in the control's process are not recorded, so they
//! are misses.

use verbatim_world::format::{Hwnd, Line, MessageLine, WorldTime};
use windows::Win32::UI::Controls::{
    EM_GETLINECOUNT, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINELENGTH, HDM_GETITEMCOUNT,
    LVM_GETFOCUSEDGROUP, LVM_GETHEADER, LVM_GETITEMCOUNT, LVM_GETSELECTEDCOUNT, LVM_GETVIEW,
};
use windows::Win32::UI::WindowsAndMessaging::{WM_GETTEXT, WM_GETTEXTLENGTH};

use crate::facts::{Answer, Windows};
use crate::said::Said;

/// The longest text whose lines are asked for, in UTF-16 units, since each
/// unit is asked about. A control once asked is asked however long its text
/// grows, so that no answer about an earlier text is left.
const LONGEST: u64 = 1000;

/// A message as it is sent: its window, its number and its first parameter.
type Sent = (Hwnd, u32, u64);

/// What was sent, with what it answered.
type Answers = Vec<(Sent, Answer)>;

/// What was written of the messages so far.
#[derive(Default)]
pub struct Controls {
    said: Said<Sent, Answer>,
    /// The focused edit control's text with its lines.
    lines: Option<(Hwnd, Answer, Answers)>,
}

impl Controls {
    /// Reads a window that has the keyboard focus, for an event at `t`.
    /// `class` is its class, as NVDA normalizes it.
    pub fn read(
        &mut self,
        api: &mut impl Windows,
        t: WorldTime,
        hwnd: Hwnd,
        class: &str,
    ) -> Vec<Line> {
        let answers = match class {
            "Edit" => self.edit(api, hwnd),
            "SysListView32" => list(api, hwnd),
            _ => None,
        };
        let mut lines = Vec::new();
        for (sent, answer) in answers.unwrap_or_default() {
            if self.said.news(sent, t, answer.clone()) {
                let (hwnd, msg, wparam) = sent;
                let (answer, buffer) = answer;
                lines.push(Line::Message(MessageLine {
                    t,
                    ended: Some(api.now()),
                    hwnd,
                    msg,
                    wparam,
                    lparam: 0,
                    sent: None,
                    answer,
                    buffer,
                }));
            }
        }
        lines
    }

    fn edit(&mut self, api: &mut impl Windows, hwnd: Hwnd) -> Option<Answers> {
        let last = self.lines.take().filter(|last| last.0 == hwnd);
        let length = api.send(hwnd, WM_GETTEXTLENGTH, 0)?;
        let size = u64::try_from(length.0).ok()?.checked_add(1)?;
        let text = api.send(hwnd, WM_GETTEXT, size)?;
        let selection = api.send(hwnd, EM_GETSEL, 0)?;
        let lines = match last {
            Some(last) if last.1 == text => last.2,
            last if size <= LONGEST || last.as_ref().is_some_and(|last| !last.2.is_empty()) => {
                lines(api, hwnd, size)?
            }
            _ => Vec::new(),
        };
        self.lines = Some((hwnd, text.clone(), lines.clone()));
        let own = [
            ((hwnd, WM_GETTEXTLENGTH, 0), length),
            ((hwnd, WM_GETTEXT, size), text),
            ((hwnd, EM_GETSEL, 0), selection),
        ];
        Some(own.into_iter().chain(lines).collect())
    }
}

/// The lines of an edit control's text, about each of its `size` units.
fn lines(api: &mut impl Windows, hwnd: Hwnd, size: u64) -> Option<Answers> {
    let count = api.send(hwnd, EM_GETLINECOUNT, 0)?;
    let starts = 0..u64::try_from(count.0).ok()?;
    let places = (0..size).flat_map(|at| [(EM_LINEFROMCHAR, at), (EM_LINELENGTH, at)]);
    let asked = places.chain(starts.map(|line| (EM_LINEINDEX, line)));
    let answers = asked.map(|(msg, at)| Some(((hwnd, msg, at), api.send(hwnd, msg, at)?)));
    let answers: Option<Vec<_>> = answers.collect();
    let mut answers = answers?;
    answers.push(((hwnd, EM_GETLINECOUNT, 0), count));
    Some(answers)
}

fn list(api: &mut impl Windows, hwnd: Hwnd) -> Option<Answers> {
    let mut answers = Vec::new();
    for msg in [
        LVM_GETITEMCOUNT,
        LVM_GETSELECTEDCOUNT,
        LVM_GETVIEW,
        LVM_GETFOCUSEDGROUP,
        LVM_GETHEADER,
    ] {
        answers.push(((hwnd, msg, 0), api.send(hwnd, msg, 0)?));
    }
    let header = answers.last().map_or(0, |(_, header)| header.0);
    if header != 0 {
        let header = Hwnd(header.cast_unsigned());
        let columns = api.send(header, HDM_GETITEMCOUNT, 0)?;
        answers.push(((header, HDM_GETITEMCOUNT, 0), columns));
    }
    Some(answers)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use verbatim_world::{Server, SimTime};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Controls::EM_SETSEL;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SendMessageW};

    use super::*;
    use crate::clock::Clock;
    use crate::desktop::{Machine, window};
    use crate::testing::{control, world};

    #[test]
    fn an_edit_controls_text_lines_and_selection_replay() {
        let control = control();
        let hwnd = window(control).expect("a handle");
        let select = |start, end| {
            // SAFETY: a message to a window of this thread, with no pointer.
            unsafe { SendMessageW(control, EM_SETSEL, Some(WPARAM(start)), Some(LPARAM(end))) };
        };
        let mut machine = Machine::new(Clock::start().expect("a clock"));
        let mut controls = Controls::default();
        // As the tests' own clock has it, after which every read ends.
        let t = machine.now().0;
        let (first, second, third) = (WorldTime(t), WorldTime(t + 1), WorldTime(t + 2));
        select(5, 8);
        let mut lines = controls.read(&mut machine, first, hwnd, "Edit");
        assert!(controls.read(&mut machine, second, hwnd, "Edit").is_empty());
        select(8, 8);
        // A read that no event caused, then the event that arrived before it.
        // Each is the selection alone, 8 to 8, dated by its read.
        let selection_at = |t: WorldTime| {
            let answer = (8 << 16) | 8;
            (t, EM_GETSEL, answer, Some(vec![8, 0, 0, 0, 8, 0, 0, 0]))
        };
        let summary = |lines: &[Line]| -> Vec<_> {
            let summary = |line: &Line| match line {
                Line::Message(line) => (line.t, line.msg, line.answer, line.buffer.clone()),
                other @ (Line::Header(_)
                | Line::Process(_)
                | Line::Window(_)
                | Line::Foreground(_)
                | Line::Thread(_)
                | Line::Desktop(_)
                | Line::Element(_)
                | Line::Focus(_)
                | Line::Gone(_)
                | Line::Msaa(_)
                | Line::Text(_)
                | Line::Event(_)
                | Line::Key(_)
                | Line::Act(_)
                | Line::Step(_)
                | Line::End(_)
                | Line::Resumed(_)
                | Line::Reader(_)
                | Line::Say(_)
                | Line::Speech(_)
                | Line::Clipboard(_)) => panic!("{other:?} is not a message"),
            };
            lines.iter().map(summary).collect()
        };
        let moved = controls.read(&mut machine, third, hwnd, "Edit");
        assert_eq!(summary(&moved), [selection_at(third)]);
        lines.extend(moved);
        let moved = controls.read(&mut machine, second, hwnd, "Edit");
        assert_eq!(summary(&moved), [selection_at(second)]);
        lines.extend(moved);
        // SAFETY: the window made above, on its own thread.
        unsafe { DestroyWindow(control) }.expect("it goes");
        let mut server = Server::new(world(&BTreeMap::new(), &lines));
        let mut read = |t: WorldTime, msg, wparam| {
            let read = server.message(SimTime(t.0), hwnd, msg, wparam, 0, None);
            let read = read.expect("an answer");
            (read.answer, read.buffer)
        };
        let selection = |start: u8, end: u8| Some(vec![start, 0, 0, 0, end, 0, 0, 0]);
        assert_eq!(read(first, EM_GETSEL, 0).1, selection(5, 8));
        assert_eq!(read(second, EM_GETSEL, 0).1, selection(8, 8));
        assert_eq!(read(first, WM_GETTEXTLENGTH, 0).0, 8);
        let text: Vec<u8> = "one\r\ntwo\0".bytes().flat_map(|byte| [byte, 0]).collect();
        assert_eq!(read(first, WM_GETTEXT, 9), (8, Some(text)));
        assert_eq!(read(first, EM_LINEFROMCHAR, 6).0, 1);
        assert_eq!(read(first, EM_LINEINDEX, 1).0, 5);
        assert_eq!(read(first, EM_LINELENGTH, 5).0, 3);
    }
}
