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
//! Three reshapes, each for one answer per step:
//!
//! - NVDA's property cache reads `states` and `windowText` once per core
//!   pass (`NVDAObjects/__init__.py` 235); the steps of one segment, which
//!   ends before any step that acts, read each once ([`EditText::story`],
//!   [`EditRead`]).
//! - NVDA slices a line from the whole text (`edit.py` 469 to 472); a line
//!   is read here by itself, by `EM_GETLINE`, and a slice inside it is
//!   taken from that read, so a caret's line reads no whole text
//!   ([`EditText::line_offsets`]).
//! - A send NVDA reads as 0 when it fails (`watchdog.py` 435 to 445) fails
//!   the step here, and an `EM_LINEINDEX` answer that names no line
//!   (`LineStart::NoSuchLine`) fails it as no unit, the differences
//!   `docs/parity/text.md` approves ("A classic edit's failed reads").

mod offsets;
#[cfg(test)]
mod tests;

use verbatim_model::{EditSelection, State, WindowHandle};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::BreakUnit;
use verbatim_windows_calls::utf16::Utf16;

use self::offsets::{CodePoints, find_end_of_line, find_end_of_word, find_start_of_line};
use self::offsets::{find_start_of_word, slice};
use crate::arena::{Node, Still};
use crate::platform::{Apis, Call, CallError, Field, LineCount, LineStart, MsaaObject};
use crate::platform::{Platform, Read, Value};
use crate::text::Miss;
use crate::values::{Object, is_client_object, states_of_msaa};

/// Whether `node` is answered by the edit source: a plain MSAA object, its
/// window's client object at child 0, whose window's class is `Edit`, as
/// NVDA gives it `edit.Edit` and so `EditTextInfo`
/// (`NVDAObjects/IAccessible/__init__.py` 760 to 768,
/// `NVDAObjects/window/__init__.py` 128 to 129). No call into the
/// application: the class is the one the node was read with.
pub(crate) fn answers<P: Apis>(platform: &mut Platform<P>, node: &Node<P>) -> Read<bool> {
    let (Object::Msaa(object), Still::Class(class)) = (node.object(), node.still()) else {
        return Ok(false);
    };
    is_edit(platform, object, class)
}

/// Whether `object`, in a window of class `class`, is an edit control's
/// client object that is not `IAccessible2` ([`answers`]).
pub(crate) fn is_edit<P: Apis>(
    platform: &mut Platform<P>,
    object: &MsaaObject<P>,
    class: &str,
) -> Read<bool> {
    Ok(!object.is_ia2()
        && verbatim_window_classes::normalize(class) == "Edit"
        && is_client_object(platform, object)?)
}

/// An edit control's text, for one step, over what its segment read ([`EditRead`]).
pub(crate) struct EditText<'a, P: Apis> {
    platform: &'a mut Platform<P>,
    object: &'a MsaaObject<P>,
    read: EditRead,
}

/// What a segment's steps have read of one edit control, once: its
/// `accState`, its whole text and the last line read. It lives only while the segment runs
/// (`execute::Segment`), whose steps end before one that acts, so no read
/// outlives what could change the text.
#[derive(Debug)]
pub(crate) struct EditRead {
    window: WindowHandle,
    /// `accState` as read, once.
    states: States,
    /// The whole text as read, once.
    story: Option<Vec<u16>>,
    /// The last line read by itself.
    line: Option<LineText>,
}

/// A line's text read by itself: its offsets, as NVDA's line rule gives
/// them, and its units from its start to its end or the text's end,
/// whichever is first, as a slice of the whole text holds them.
#[derive(Debug)]
struct LineText {
    start: u32,
    end: u32,
    units: Vec<u16>,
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
            read: EditRead {
                window,
                states: States::Unread,
                story: None,
                line: None,
            },
        }
    }

    /// The text of `object`, the client object of `window`, keeping what
    /// `earlier` read of the same window in the same segment.
    pub(crate) fn after(
        platform: &'a mut Platform<P>,
        object: &'a MsaaObject<P>,
        window: WindowHandle,
        earlier: Option<EditRead>,
    ) -> Self {
        match earlier {
            Some(read) if read.window == window => Self {
                platform,
                object,
                read,
            },
            Some(_) | None => Self::new(platform, object, window),
        }
    }

    /// What it read, for the segment's next step.
    pub(crate) fn into_read(self) -> EditRead {
        self.read
    }

    /// The selection, `_getSelectionOffsets` of a version 0 control
    /// (`edit.py` 422 to 432): `EM_GETSEL`.
    pub(crate) fn selection(&mut self) -> Call<EditSelection> {
        self.platform.edit_selection(self.read.window)
    }

    /// The text's length, `_getStoryLength` of a version 0 control
    /// (`edit.py` 507 to 511): `WM_GETTEXTLENGTH`, sent each time, as NVDA
    /// caches no offsets.
    pub(crate) fn length(&mut self) -> Call<u32> {
        self.platform.text_length(self.read.window)
    }

    /// Whether the control is protected, a password field, by MSAA's
    /// states. A state that is not a number is one the reader cannot use,
    /// where NVDA reads states of 0 (`docs/parity/text.md`, "A classic
    /// edit's failed reads").
    fn protected(&mut self) -> Call<bool> {
        if let States::Unread = self.read.states {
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
            self.read.states = States::Read(states);
        }
        let States::Read(Some(bits)) = self.read.states else {
            return Err(CallError::Failed(AppFailure::Unreadable));
        };
        Ok(states_of_msaa(bits).contains(State::Protected))
    }

    /// The whole text, `_getStoryText` (`edit.py` 469 to 472): stars of the
    /// length when protected, so that `WM_GETTEXT` is never sent, else
    /// `windowText` (`NVDAObjects/window/__init__.py` 234 to 238). Read once
    /// per segment, the states first.
    pub(crate) fn story(&mut self) -> Call<&[u16]> {
        let story = match self.read.story.take() {
            Some(story) => story,
            None if self.protected()? => {
                let length = usize::try_from(self.length()?)
                    .map_err(|_past| CallError::Failed(AppFailure::Unreadable))?;
                vec![u16::from(b'*'); length]
            }
            None => {
                let length = self.length()?;
                let text = self.platform.window_text(self.read.window, length)?;
                text.units().to_vec()
            }
        };
        Ok(self.read.story.insert(story))
    }

    /// The text from `start` to `end`, `_getTextRange` of version 0
    /// (`textInfos/offsets.py` 400 to 419), its offsets clamped to the text:
    /// nothing read for an empty range, a slice of the line read last when
    /// it holds the range, else of the whole text.
    pub(crate) fn range(&mut self, start: u32, end: u32) -> Call<Vec<u16>> {
        if start >= end {
            return Ok(Vec::new());
        }
        if let Some(line) = &self.read.line
            && line.start <= start
            && end <= line.end
        {
            let at = |offset: u32| offset.saturating_sub(line.start);
            return Ok(slice(&line.units, at(start), at(end)).to_vec());
        }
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

    /// The line at `offset`, `_getLineOffsets` (`edit.py` 623 to 644), its
    /// text read for the slices of the step ([`Self::read_line`]).
    ///
    /// # Errors
    ///
    /// [`Miss::NoLine`] when the control names no start for the line.
    pub(crate) fn line_offsets(&mut self, offset: u32) -> Result<(u32, u32), Miss> {
        let window = self.read.window;
        let line = self.platform.edit_line_of(window, offset)?;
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
        while self.platform.edit_line_of(window, end)? == line && end < limit {
            end = end.checked_add(1).ok_or(UNREADABLE)?;
        }
        self.read_line(line, (start, end), length, limit)?;
        Ok((start, end))
    }

    /// Reads the text of line `line`, from `start` to `end`, of which
    /// `EM_LINELENGTH` counted `length` units, in a text of `limit`: stars
    /// when protected, with no text sent, else by `EM_GETLINE` with no
    /// whole read. What lies past the counted units up to the next line's
    /// start is the control's line break, which `EM_GETLINE` leaves out: 2
    /// units are its `\r\n` (`books/dev/src/explanation/design/classic-edit.md`,
    /// "Rules"). A line past `EM_GETLINE`'s 65,535 units, a break
    /// of another length (`EM_FMTLINES`' soft break, or a single `\r` or
    /// `\n` the control was told to break at), a text that ends inside the
    /// counted units or a copy shorter than asked holds no line, so its
    /// slices are of the whole text.
    fn read_line(
        &mut self,
        line: u32,
        (start, end): (u32, u32),
        length: u32,
        limit: u32,
    ) -> Call<()> {
        let reach = end.min(limit).saturating_sub(start);
        let units = if self.protected()? {
            let count = usize::try_from(reach).map_err(|_past| UNREADABLE)?;
            Some(vec![u16::from(b'*'); count])
        } else {
            self.line_units(line, length, reach)?
        };
        self.read.line = units.map(|units| LineText { start, end, units });
        Ok(())
    }

    /// The `reach` units from line `line`'s start, `length` of them its
    /// text by `EM_GETLINE` and the rest its break ([`Self::read_line`]);
    /// `None` where they are not read so.
    fn line_units(&mut self, line: u32, length: u32, reach: u32) -> Call<Option<Vec<u16>>> {
        const CR_LF: [u16; 2] = [0x0D, 0x0A];
        let line_break: &[u16] = match reach.checked_sub(length) {
            Some(0) => &[],
            Some(2) => &CR_LF,
            Some(_) | None => return Ok(None),
        };
        let Ok(asked) = u16::try_from(length) else {
            return Ok(None);
        };
        let text = self
            .platform
            .edit_line_text(self.read.window, line, asked)?;
        if text.units().len() != usize::from(asked) {
            return Ok(None);
        }
        let mut units = text.units().to_vec();
        units.extend_from_slice(line_break);
        Ok(Some(units))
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
    ///
    /// The line is read before the character at `offset`, where NVDA reads
    /// the character first, so that the character is a slice of the line's
    /// read, not of the whole text: the same offsets.
    pub(crate) fn word_offsets(&mut self, offset: u32) -> Result<(u32, u32), Miss> {
        let next = offset.saturating_add(1);
        let (line_start, line_end) = self.line_offsets(offset)?;
        if matches!(self.range(offset, next)?.as_slice(), [0x0D | 0x0A]) {
            return Ok((offset, next));
        }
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

/// A segment's read of `accState`: none yet, or its number, `None` when the
/// answer was not one.
#[derive(Clone, Copy, Debug)]
enum States {
    Unread,
    Read(Option<i32>),
}

/// An answer the reader cannot use: an offset past what a `u32` counts.
const UNREADABLE: CallError = CallError::Failed(AppFailure::Unreadable);
