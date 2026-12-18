// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Babbage B.V., Cyrille Bougot, Leonard de Ruijter, Wang Chong
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! An edit control's text, read by window messages as NVDA's
//! `EditTextInfo` reads a version 0 control (`NVDAObjects/window/edit.py`
//! 166 to 172, 400 to 432, 463 to 464, 469 to 514, 587 to 644, 1037 to
//! 1045) over `OffsetsTextInfo`'s units (`textInfos/offsets.py` 400 to
//! 553, 665 to 694, 714 to 722). Offsets are UTF-16 code units, as NVDA's
//! are (`textInfos/offsets.py` 273 to 274).
//!
//! Two reshapes, each for one answer per step:
//!
//! - NVDA's property cache reads `states` and `windowText` once per core
//!   pass (`NVDAObjects/__init__.py` 235); a step reads each once
//!   ([`EditText::story`]).
//! - A send NVDA reads as 0 when it fails (`watchdog.py` 435 to 445) fails
//!   the step here, and an `EM_LINEINDEX` answer that names no line
//!   (`LineStart::NoSuchLine`) fails it as no unit, the differences
//!   `docs/parity/text.md` approves ("A classic edit's failed reads").

mod offsets;
#[cfg(test)]
mod tests;

use verbatim_model::property::TextSummary;
use verbatim_model::{EditSelection, State, WindowHandle};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::BreakUnit;
use verbatim_windows_calls::utf16::Utf16;

use self::offsets::{CodePoints, find_end_of_line, find_end_of_word, find_start_of_line};
use self::offsets::{find_start_of_word, slice};
use crate::arena::{Node, Still};
use crate::platform::{Apis, Call, CallError, Field, LineCount, LineOf, LineStart, MsaaObject};
use crate::platform::{Platform, Value};
use crate::text::{Miss, sendable};
use crate::values::{Object, is_client_object, states_of_msaa};

/// Whether `node` is answered by the edit source: a plain MSAA object, its
/// window's client object at child 0, whose window's class is `Edit`, as
/// NVDA gives it `edit.Edit` and so `EditTextInfo`
/// (`NVDAObjects/IAccessible/__init__.py` 760 to 768,
/// `NVDAObjects/window/__init__.py` 128 to 129). No call into the
/// application: the class is the one the node was read with.
pub(crate) fn answers<P: Apis>(platform: &mut Platform<P>, node: &Node<P>) -> bool {
    let (Object::Msaa(object), Still::Class(class)) = (node.object(), node.still()) else {
        return false;
    };
    is_edit(platform, object, class)
}

/// Whether `object`, in a window of class `class`, is an edit control's
/// client object that is not `IAccessible2` ([`answers`]).
pub(crate) fn is_edit<P: Apis>(
    platform: &mut Platform<P>,
    object: &MsaaObject<P>,
    class: &str,
) -> bool {
    !object.is_ia2()
        && verbatim_window_classes::normalize(class) == "Edit"
        && is_client_object(platform, object)
}

/// An edit control's text, for one step.
pub(crate) struct EditText<'a, P: Apis> {
    platform: &'a mut Platform<P>,
    object: &'a MsaaObject<P>,
    window: WindowHandle,
    /// `accState` as this step read it, once.
    states: States,
    /// The whole text as this step read it, once.
    story: Option<Vec<u16>>,
}

impl<'a, P: Apis> EditText<'a, P> {
    /// The text of `object`, the client object of `window`.
    pub(crate) const fn new(
        platform: &'a mut Platform<P>,
        object: &'a MsaaObject<P>,
        window: WindowHandle,
    ) -> Self {
        Self {
            platform,
            object,
            window,
            states: States::Unread,
            story: None,
        }
    }

    /// The same, its `accState` already read by the step as `states`.
    const fn with_states(mut self, states: Option<i32>) -> Self {
        self.states = States::Read(states);
        self
    }

    /// The selection, `_getSelectionOffsets` of a version 0 control
    /// (`edit.py` 422 to 432): `EM_GETSEL`.
    pub(crate) fn selection(&mut self) -> Call<EditSelection> {
        self.platform.edit_selection(self.window)
    }

    /// The text's length, `_getStoryLength` of a version 0 control
    /// (`edit.py` 507 to 511): `WM_GETTEXTLENGTH`, sent each time, as NVDA
    /// caches no offsets.
    pub(crate) fn length(&mut self) -> Call<u32> {
        self.platform.text_length(self.window)
    }

    /// Whether the control is protected, a password field, by MSAA's
    /// states. A state that is not a number is one the reader cannot use,
    /// where NVDA reads states of 0 (`docs/parity/text.md`, "A classic
    /// edit's failed reads").
    fn protected(&mut self) -> Call<bool> {
        if let States::Unread = self.states {
            let states = match self.platform.field(self.object, Field::State)? {
                Value::I4(bits) => Some(bits),
                Value::Absent
                | Value::Bool(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_)
                | Value::Mixed => None,
            };
            self.states = States::Read(states);
        }
        let States::Read(Some(bits)) = self.states else {
            return Err(CallError::Failed(AppFailure::Unreadable));
        };
        Ok(states_of_msaa(bits).contains(State::Protected))
    }

    /// The whole text, `_getStoryText` (`edit.py` 469 to 472): stars of the
    /// length when protected, so that `WM_GETTEXT` is never sent, else
    /// `windowText` (`NVDAObjects/window/__init__.py` 234 to 238). Read once
    /// per step, the states first.
    pub(crate) fn story(&mut self) -> Call<&[u16]> {
        let story = match self.story.take() {
            Some(story) => story,
            None if self.protected()? => {
                let length = usize::try_from(self.length()?)
                    .map_err(|_past| CallError::Failed(AppFailure::Unreadable))?;
                vec![u16::from(b'*'); length]
            }
            None => {
                let length = self.length()?;
                let text = self.platform.window_text(self.window, length)?;
                text.units().to_vec()
            }
        };
        Ok(self.story.insert(story))
    }

    /// The text from `start` to `end`, `_getTextRange` of version 0
    /// (`textInfos/offsets.py` 400 to 419), its offsets clamped to the text.
    pub(crate) fn range(&mut self, start: u32, end: u32) -> Call<Vec<u16>> {
        Ok(slice(self.story()?, start, end).to_vec())
    }

    /// The code points before UTF-16 offset `offset`, the character offset
    /// a text step answers, counted as UI Automation's source counts it
    /// (`docs/design/rewrite/text-interface.md`, `Rebuild`) and as NVDA's
    /// character offsets step over a surrogate pair whole
    /// (`_getCharacterOffsets`, `textInfos/offsets.py` 480 to 500). The
    /// whole text is read, as UI Automation's source reads the text before
    /// the point.
    pub(crate) fn char_offset(&mut self, offset: u32) -> Call<u32> {
        let points = CodePoints::of(self.story()?).index_at(offset);
        Ok(crate::text::small(points))
    }

    /// The line at `offset`, `_getLineOffsets` (`edit.py` 623 to 644).
    ///
    /// # Errors
    ///
    /// [`Miss::NoLine`] when the control names no line or no start for it.
    pub(crate) fn line_offsets(&mut self, offset: u32) -> Result<(u32, u32), Miss> {
        let window = self.window;
        let LineOf::Line(line) = self.platform.edit_line_of(window, offset)? else {
            return Err(Miss::NoLine);
        };
        let LineStart::At(start) = self.platform.edit_line_start(window, line)? else {
            return Err(Miss::NoLine);
        };
        let length = self.platform.edit_line_length(window, offset)?;
        let mut end = start.checked_add(length).ok_or(UNREADABLE)?;
        // If we just seem to get invalid line info, calculate manually.
        if start == 0
            && end == 0
            && line == 0
            && self.platform.edit_line_count(window)? == LineCount::NoLines
            && self.length()? > 0
        {
            return Ok(self.found_line_offsets(offset)?);
        }
        // Some edit controls that show both line feed and carriage return
        // can give a length not including the line feed.
        if end <= offset {
            end = offset.checked_add(1).ok_or(UNREADABLE)?;
        }
        // Edit controls lie about their line length.
        let limit = self.length()?;
        while self.platform.edit_line_of(window, end)? == LineOf::Line(line) && end < limit {
            end = end.checked_add(1).ok_or(UNREADABLE)?;
        }
        Ok((start, end))
    }

    /// The line at `offset` found in the whole text, `OffsetsTextInfo`'s
    /// `_getLineOffsets` (`textInfos/offsets.py` 537 to 548).
    fn found_line_offsets(&mut self, offset: u32) -> Call<(u32, u32)> {
        let text = CodePoints::of(self.story()?);
        let at = text.index_at(offset);
        let (start, end) = (find_start_of_line(&text, at), find_end_of_line(&text, at));
        Ok((text.units_at(start), text.units_at(end)))
    }

    /// The word at `offset`, `_getWordOffsets` of version 0 (`edit.py` 610
    /// to 614): a lone `\r` or `\n` is a word of its own, and any other is
    /// `OffsetsTextInfo`'s (`textInfos/offsets.py` 502 to 532), with
    /// Uniscribe's segmentation forced (`edit.py` 170 to 172).
    pub(crate) fn word_offsets(&mut self, offset: u32) -> Result<(u32, u32), Miss> {
        let next = offset.saturating_add(1);
        if matches!(self.range(offset, next)?.as_slice(), [0x0D | 0x0A]) {
            return Ok((offset, next));
        }
        let (line_start, line_end) = self.line_offsets(offset)?;
        let mut line = self.range(line_start, line_end)?;
        // Convert NULL and non-breaking space to space to make sure that
        // words will break on them.
        for unit in &mut line {
            if matches!(*unit, 0 | 0xA0) {
                *unit = u16::from(b' ');
            }
        }
        let relative = offset.saturating_sub(line_start);
        if let Some((start, end)) = self.uniscribe_word(&line, relative)? {
            return Ok((
                start.saturating_add(line_start),
                end.saturating_add(line_start),
            ));
        }
        // Fall back to the older word offsets detection that only breaks on
        // non alphanumeric.
        let text = CodePoints::of(&line);
        let at = text.index_at(relative);
        let (start, end) = (find_start_of_word(&text, at), find_end_of_word(&text, at));
        let (start, end) = (text.units_at(start), text.units_at(end));
        Ok((
            start.saturating_add(line_start),
            end.saturating_add(line_start),
        ))
    }

    /// Uniscribe's word around `relative` in `line`, as NVDA's
    /// `UniscribeWordSegmentationStrategy` asks it
    /// (`textUtils/_wordSeg/wordSegStrategy.py` 184 to 225): two
    /// alphanumeric characters are put after the line, since Uniscribe
    /// does some strange things with a string of not more than two in a
    /// row, and the end is kept within the line.
    fn uniscribe_word(&mut self, line: &[u16], relative: u32) -> Call<Option<(u32, u32)>> {
        let line_length = u32::try_from(line.len()).map_err(|_past| UNREADABLE)?;
        let mut text = line.to_vec();
        text.extend("xx".encode_utf16());
        let found = self
            .platform
            .breaks(&Utf16::new(text), BreakUnit::Word, relative)?;
        Ok(found.map(|(start, end)| (start, end.min(line_length))))
    }

    /// The character at `offset`, `OffsetsTextInfo._getCharacterOffsets`
    /// (`textInfos/offsets.py` 480 to 500) with Uniscribe's segmentation
    /// forced (`edit.py` 168): Uniscribe's character over the line, else
    /// the code point at the offset.
    pub(crate) fn character_offsets(&mut self, offset: u32) -> Result<(u32, u32), Miss> {
        let (line_start, line_end) = self.line_offsets(offset)?;
        let line = self.range(line_start, line_end)?;
        let relative = offset.saturating_sub(line_start);
        let found =
            self.platform
                .breaks(&Utf16::new(line.clone()), BreakUnit::Character, relative)?;
        let (start, end) = found.unwrap_or_else(|| {
            let text = CodePoints::of(&line);
            let start = text.index_at(relative);
            let end = text.index_ending(relative.saturating_add(1));
            (text.units_at(start), text.units_at(end))
        });
        Ok((
            start.saturating_add(line_start),
            end.saturating_add(line_start),
        ))
    }
}

/// A step's read of `accState`: none yet, or its number, `None` when the
/// answer was not one.
#[derive(Clone, Copy)]
enum States {
    Unread,
    Read(Option<i32>),
}

/// An answer the reader cannot use: an offset past what a `u32` counts.
const UNREADABLE: CallError = CallError::Failed(AppFailure::Unreadable);

/// What an edit control's text says of it, as NVDA's object speech reads
/// it (`speech/speech.py` 905 to 921): its selected text, else the line at
/// its caret. `states` is the `accState` the focus read made. A control
/// that names no line says nothing.
pub(crate) fn summary<P: Apis>(
    platform: &mut Platform<P>,
    object: &MsaaObject<P>,
    window: WindowHandle,
    states: Option<i32>,
) -> Call<Option<TextSummary>> {
    let mut text = EditText::new(platform, object, window).with_states(states);
    let selection = text.selection()?;
    if selection.start != selection.end {
        let selected = text.range(selection.start, selection.end)?;
        let selected = sendable(String::from_utf16_lossy(&selected))?;
        return Ok(Some(TextSummary::Selected(selected)));
    }
    let (start, end) = match text.line_offsets(selection.start) {
        Ok(line) => line,
        Err(Miss::NoLine | Miss::NoSuchUnit | Miss::NoText) => return Ok(None),
        Err(Miss::Call(error)) => return Err(error),
    };
    let line = text.range(start, end)?;
    Ok(Some(TextSummary::Line(String::from_utf16_lossy(&line))))
}
