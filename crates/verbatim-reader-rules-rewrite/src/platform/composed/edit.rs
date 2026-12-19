//! An edit control's window messages and Uniscribe's breaks over its line,
//! each answer parsed once, here at the boundary, into a type that names
//! each miss, so that none reads as 0: the calls NVDA's `EditTextInfo`
//! makes of a version 0 edit control (`nvda/source/NVDAObjects/window/edit.py`
//! 400 to 432, 507 to 514, 617 to 644) and of its window's text
//! (`nvda/source/NVDAObjects/window/__init__.py` 234 to 241), and
//! `EM_GETLINE`, which reads a line's text by itself where NVDA slices it
//! from the whole text (`books/dev/src/explanation/design/classic-edit.md`).
//!
//! The answers to `EM_LINEFROMCHAR`, `EM_LINEINDEX` and `EM_GETLINECOUNT`
//! are C `int`s in the result's low 32 bits: the classic edit control
//! sign-extends a -1 into the result, but Common Controls version 6's,
//! which Windows Forms text boxes are, zero-extends it, so each is read
//! from its low 32 bits ([`int_answer`]).

use verbatim_model::EditSelection;
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::{BreakUnit, IntegerMessage};
use verbatim_windows_calls::api::{Unmade, WindowsApi as _};
use verbatim_windows_calls::utf16::Utf16;

use super::{Apis, Platform, missed, unmade_error};
use crate::platform::{Call, CallError, CallErrorExt as _, GoneBy};

/// Where `EM_LINEINDEX` says a line starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStart {
    /// At this UTF-16 offset.
    At(u32),
    /// -1: the control has no such line, as past its last.
    NoSuchLine,
}

/// How many lines `EM_GETLINECOUNT` says an edit control has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCount {
    /// This many, at least one.
    Lines(std::num::NonZeroU32),
    /// 0 or a negative answer, which NVDA's line rule tests for
    /// (`edit.py` 628 to 636).
    NoLines,
}

/// An answer that is a C `int` in the result's low 32 bits, read from
/// those bits alone (this module's note).
const fn int_answer(answer: i64) -> i32 {
    let [a, b, c, d, ..] = answer.to_le_bytes();
    i32::from_le_bytes([a, b, c, d])
}

/// An answer that is a count or an offset, which must fit a `u32`: one
/// that does not is an answer the reader cannot use.
fn length_answer(answer: i64) -> Call<u32> {
    u32::try_from(answer).map_err(|_negative_or_past| CallError::Failed(AppFailure::Unreadable))
}

#[expect(
    clippy::missing_errors_doc,
    reason = "every call fails alike, as `CallError` says"
)]
impl<A: Apis> Platform<A> {
    /// A send's answer, a failed one decoded as every window message's: the
    /// window's end when `IsWindow` says the window is gone, since
    /// `SMTO_ERRORONEXIT` fails a send whose window's thread ended, and
    /// the application's failure otherwise.
    pub(super) fn sent<T>(
        &mut self,
        window: WindowHandle,
        read: Result<Result<T, i32>, Unmade<A::Miss>>,
    ) -> Call<T> {
        match read {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(code)) => match self.api.is_window(&window) {
                Ok(true) => Err(CallError::Failed(AppFailure::of_code(code))),
                Ok(false) => Err(CallError::Gone(GoneBy::Check)),
                Err(miss) => Err(missed(miss)),
            },
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    /// The line, counted from 0, of `window`'s edit control that holds
    /// UTF-16 offset `offset`, by `EM_LINEFROMCHAR`, which documents no
    /// negative answer: one is an answer the reader cannot use.
    pub fn edit_line_of(&mut self, window: WindowHandle, offset: u32) -> Call<u32> {
        let answer = self.message(window, IntegerMessage::LineFromChar, offset.into(), 0)?;
        length_answer(int_answer(answer).into())
    }

    /// Where line `line` of `window`'s edit control starts, by
    /// `EM_LINEINDEX`. A negative answer other than -1 is one the reader
    /// cannot use.
    pub fn edit_line_start(&mut self, window: WindowHandle, line: u32) -> Call<LineStart> {
        let answer = self.message(window, IntegerMessage::LineIndex, line.into(), 0)?;
        match int_answer(answer) {
            -1 => Ok(LineStart::NoSuchLine),
            start => u32::try_from(start)
                .map(LineStart::At)
                .map_err(|_negative| CallError::Failed(AppFailure::Unreadable)),
        }
    }

    /// How many UTF-16 units the line of `window`'s edit control that holds
    /// offset `offset` has, its line break not among them, by
    /// `EM_LINELENGTH`, which takes an offset, not a line.
    pub fn edit_line_length(&mut self, window: WindowHandle, offset: u32) -> Call<u32> {
        let answer = self.message(window, IntegerMessage::LineLength, offset.into(), 0)?;
        length_answer(answer)
    }

    /// How many lines `window`'s edit control has, by `EM_GETLINECOUNT`,
    /// NVDA's `windowTextLineCount` (`NVDAObjects/window/__init__.py` 240
    /// to 241).
    pub fn edit_line_count(&mut self, window: WindowHandle) -> Call<LineCount> {
        let answer = self.message(window, IntegerMessage::LineCount, 0, 0)?;
        let count = u32::try_from(int_answer(answer)).ok();
        Ok(count
            .and_then(std::num::NonZeroU32::new)
            .map_or(LineCount::NoLines, LineCount::Lines))
    }

    /// How many UTF-16 units `window`'s text has, by `WM_GETTEXTLENGTH`, as
    /// NVDA's version 0 `_getStoryLength` reads it (`edit.py` 507 to 511).
    pub fn text_length(&mut self, window: WindowHandle) -> Call<u32> {
        let answer = self.message(window, IntegerMessage::TextLength, 0, 0)?;
        length_answer(answer)
    }

    /// `window`'s edit control's selection, by `EM_GETSEL` with two
    /// `DWORD`s, as NVDA's `_getSelectionOffsets` reads a version 0
    /// control's (`edit.py` 422 to 432).
    pub fn edit_selection(&mut self, window: WindowHandle) -> Call<EditSelection> {
        let read = self.api.edit_selection(&window);
        let (start, end) = self.sent(window, read)?;
        Ok(EditSelection { start, end })
    }

    /// `window`'s text, as NVDA's `windowText` reads it after its length
    /// `length` (`NVDAObjects/window/__init__.py` 234 to 238): `WM_GETTEXT`
    /// of at most `length` units, cut at its first NUL as its buffer's
    /// `value` cuts it.
    pub fn window_text(&mut self, window: WindowHandle, length: u32) -> Call<Utf16> {
        let read = self.api.window_text(&window, &length);
        let text = self.sent(window, read)?;
        let units = text.units();
        let end = units.iter().position(|unit| *unit == 0);
        Ok(match end.and_then(|end| units.get(..end)) {
            Some(before) => Utf16::new(before.to_vec()),
            None => text,
        })
    }

    /// Line `line` of `window`'s edit control, by `EM_GETLINE` into a
    /// buffer of `length` units: the units copied, at most `length`, its
    /// line break not among them. A length of 0 sends nothing.
    pub fn edit_line_text(&mut self, window: WindowHandle, line: u32, length: u16) -> Call<Utf16> {
        if length == 0 {
            return Ok(Utf16::new(Vec::new()));
        }
        let read = self.api.edit_line(&window, &line, &length);
        self.sent(window, read)
    }

    /// Uniscribe's `unit` around UTF-16 offset `at` of the line `text`, its
    /// start and end relative to the line, as NVDA's
    /// `_calculateUniscribeOffsets` answers (`textInfos/offsets.py` 436 to
    /// 478); `None` when Uniscribe failed, which is logged here, its taker,
    /// and which NVDA answers by its own segmentation. A replay's miss is a
    /// miss (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"), never Uniscribe's failure.
    pub fn breaks(&mut self, text: &Utf16, unit: BreakUnit, at: u32) -> Call<Option<(u32, u32)>> {
        match self.api.breaks(text, &unit, &at) {
            Ok(Ok(found)) => Ok(Some(found)),
            Ok(Err(code)) => {
                CallError::Failed(AppFailure::of_code(code))
                    .log_taken("Uniscribe's failure takes NVDA's own segmentation");
                Ok(None)
            }
            Err(miss) => Err(missed(miss)),
        }
    }
}

#[cfg(test)]
mod tests;
