//! The answers a test scripts for an edit control's window messages and
//! Uniscribe's breaks: each send alone, and an edit whose facts expand
//! into every send's answer.

use verbatim_model::WindowHandle;
use verbatim_windows_calls::api::Call;
use verbatim_windows_calls::api::msaa::{BreakUnit, IntegerMessage, MsaaCall};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::{Script, raw};
use crate::platform::{Call as Answer, Value};

/// `STATE_SYSTEM_PROTECTED`.
const PROTECTED: i32 = 0x2000_0000;

/// `E_FAIL`: Uniscribe's failure, as a test scripts it.
const E_FAIL: i32 = 0x8000_4005_u32.cast_signed();

/// An edit control's facts, from which the answer of every send the edit
/// source makes follows.
#[derive(Clone, Debug)]
pub(crate) struct Edit<'a> {
    /// Its text, each line break the control's own, `\r\n`.
    pub text: &'a str,
    /// Where each line starts, as UTF-16 offsets, the first 0: a line
    /// break ends a line, and so may a wrap.
    pub lines: &'a [u32],
    /// Its selection's start and end.
    pub selection: (u32, u32),
    /// Its client object, whose MSAA states say whether it is protected.
    pub object: ObjectId,
    /// Whether it is protected, a password field.
    pub protected: bool,
}

impl Script {
    /// `window`'s edit control's selection, by `EM_GETSEL`.
    #[track_caller]
    pub(crate) fn edit_selection(
        &mut self,
        window: WindowHandle,
        answer: Answer<(u32, u32)>,
    ) -> &mut Self {
        let fact = self.fact(format!("edit_selection({}): {answer:?}", window.get()));
        let call = Call::Msaa(MsaaCall::EditSelection { window });
        self.sent(fact, window, &call, answer);
        self
    }

    /// `window`'s text read after its length `length`, by `WM_GETTEXT`:
    /// the units the control copied.
    #[track_caller]
    pub(crate) fn window_text(
        &mut self,
        window: WindowHandle,
        length: u32,
        answer: Answer<&str>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "window_text({}, {length}): {answer:?}",
            window.get()
        ));
        let call = Call::Msaa(MsaaCall::WindowText { window, length });
        self.sent(fact, window, &call, answer.map(Utf16::from));
        self
    }

    /// Line `line` of `window`'s edit control read into `length` units, by
    /// `EM_GETLINE`: the units the control copied.
    #[track_caller]
    pub(crate) fn edit_line(
        &mut self,
        window: WindowHandle,
        (line, length): (u32, u16),
        answer: Answer<&str>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "edit_line({}, {line}, {length}): {answer:?}",
            window.get()
        ));
        let call = Call::Msaa(MsaaCall::EditLine {
            window,
            line,
            length,
        });
        self.sent(fact, window, &call, answer.map(Utf16::from));
        self
    }

    /// Uniscribe's `unit` around `at` of the line `text`: its span, or
    /// `None` for its failure.
    #[track_caller]
    pub(crate) fn breaks(
        &mut self,
        text: &str,
        unit: BreakUnit,
        at: u32,
        answer: Option<(u32, u32)>,
    ) -> &mut Self {
        let fact = self.fact(format!("breaks({text:?}, {unit:?}, {at}): {answer:?}"));
        let call = Call::Msaa(MsaaCall::Breaks {
            text: Utf16::from(text),
            unit,
            at,
        });
        self.put(fact, &call, &answer.ok_or(E_FAIL));
        self
    }

    /// `window`'s edit control as `edit` states it: the answer of every
    /// send the edit source makes of it, `EM_LINEFROMCHAR` and
    /// `EM_LINELENGTH` at every offset up to one past the text's end, and
    /// its object's states, unless another fact answers them.
    #[track_caller]
    pub(crate) fn edit(&mut self, window: WindowHandle, edit: &Edit<'_>) -> &mut Self {
        let fact = self.fact(format!("edit({}): {edit:?}", window.get()));
        let units: Vec<u16> = edit.text.encode_utf16().collect();
        let length = u32::try_from(units.len()).expect("a scripted text fits a u32");
        assert_eq!(edit.lines.first(), Some(&0), "the first line starts at 0");
        let send = |script: &mut Self, message, w: u32, answer: i64| {
            let call = Call::Msaa(MsaaCall::SendMessage {
                window,
                message,
                w: usize::try_from(w).expect("a parameter"),
                l: 0,
            });
            let answer = isize::try_from(answer).expect("an answer");
            script.put(fact, &call, &Ok::<_, i32>(answer));
        };
        send(self, IntegerMessage::TextLength, 0, length.into());
        let count = u32::try_from(edit.lines.len()).expect("a line count");
        send(self, IntegerMessage::LineCount, 0, count.into());
        for (line, start) in (0..).zip(edit.lines) {
            send(self, IntegerMessage::LineIndex, line, (*start).into());
        }
        send(self, IntegerMessage::LineIndex, count, -1);
        for offset in 0..=length.saturating_add(1) {
            let line = edit
                .lines
                .iter()
                .rposition(|start| *start <= offset)
                .expect("the first line starts at 0");
            let start = edit.lines[line];
            let next = edit.lines.get(line + 1).copied().unwrap_or(length);
            let mut held = &units[start as usize..next as usize];
            if let Some(before) = held.strip_suffix(&[u16::from(b'\r'), u16::from(b'\n')]) {
                held = before;
            }
            let line = u32::try_from(line).expect("a line");
            send(self, IntegerMessage::LineFromChar, offset, line.into());
            let held = i64::try_from(held.len()).expect("a length");
            send(self, IntegerMessage::LineLength, offset, held);
        }
        let call = Call::Msaa(MsaaCall::EditSelection { window });
        self.put(fact, &call, &Ok::<_, i32>(edit.selection));
        let call = Call::Msaa(MsaaCall::WindowText { window, length });
        self.put(fact, &call, &Ok::<_, i32>(Utf16::new(units.clone())));
        for (line, start) in (0..).zip(edit.lines) {
            let next = edit.lines.get(line as usize + 1).copied().unwrap_or(length);
            let mut held = &units[*start as usize..next as usize];
            if let Some(before) = held.strip_suffix(&[u16::from(b'\r'), u16::from(b'\n')]) {
                held = before;
            }
            let length = u16::try_from(held.len()).expect("a scripted line fits a u16");
            let call = Call::Msaa(MsaaCall::EditLine {
                window,
                line,
                length,
            });
            self.put(fact, &call, &Ok::<_, i32>(Utf16::new(held.to_vec())));
        }
        let state = if edit.protected { PROTECTED } else { 0 };
        let call = Call::Msaa(MsaaCall::State {
            object: edit.object,
        });
        self.put_soft(fact, &call, &Ok::<_, i32>(raw(&Value::I4(state))));
        self
    }
}
