// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2008-2019 NV Access Limited
// This file is covered by the GNU General Public License.
// See the file COPYING for more details.

//! Characters and words as Uniscribe breaks them, ported from NVDA's
//! `_calculateUniscribeOffsets` (`nvdaHelper/local/textUtils.cpp`, which
//! NVDA's `textInfos/offsets.py` 436 to 478 calls), which NVDA's
//! `EditTextInfo` uses for every Win32 edit control's characters and a
//! plain edit control's words, as Notepad's own segmentation does.
//!
//! A line of text is itemized into script runs (`ScriptItemize`) and broken
//! (`ScriptBreak`) into logical attributes per UTF-16 code unit: a
//! character starts where `fCharStop` is set, a word where `fWordStop` is.
//! As in NVDA, each run is broken from its start to the end of the text,
//! last run first, so the first run's analysis is the one left for the
//! whole text: breaking each run alone segments differently from Notepad.
//!
//! A word takes the white space after it and never the white space before
//! it, which `fWordStop` alone does not give where punctuation follows white
//! space (NVDA's #1656 corrections); white space is what the C runtime's
//! `iswspace` says it is, as for NVDA.

use verbatim_windows_calls::api::msaa::BreakUnit;
use verbatim_windows_calls::failure::{AppFailure, Call, CallError};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Globalization::{SCRIPT_ITEM, SCRIPT_LOGATTR, ScriptBreak, ScriptItemize};
use windows::core::PCWSTR;

/// `SCRIPT_LOGATTR`'s `fCharStop` bit.
const CHAR_STOP: u8 = 1 << 2;

/// `SCRIPT_LOGATTR`'s `fWordStop` bit.
const WORD_STOP: u8 = 1 << 3;

unsafe extern "C" {
    /// The C runtime's white space test, which NVDA's helper uses.
    fn iswspace(c: u16) -> i32;
}

/// Whether `unit` is white space, as the C runtime says.
fn is_space(unit: u16) -> bool {
    // SAFETY: `iswspace` reads only its argument.
    unsafe { iswspace(unit) != 0 }
}

/// Uniscribe's `unit` around UTF-16 offset `at` of the line `text`: its
/// start and end, relative to the line, as NVDA's helpers answer.
///
/// # Errors
///
/// [`CallError::Failed`] with Uniscribe's error when it fails to itemize or
/// break the text, which NVDA answers with its own segmentation; and
/// [`AppFailure::Unreadable`] for a line longer than a `u32` counts.
pub fn breaks(text: &[u16], unit: BreakUnit, at: u32) -> Call<(u32, u32)> {
    let unreadable = CallError::Failed(AppFailure::Unreadable);
    let Ok(at) = usize::try_from(at) else {
        return Err(unreadable);
    };
    let found = match unit {
        BreakUnit::Character => character(text, at),
        BreakUnit::Word => word(text, at),
    };
    let (start, end) =
        found.map_err(|error| CallError::Failed(AppFailure::of_code(error.code().0)))?;
    match (u32::try_from(start), u32::try_from(end)) {
        (Ok(start), Ok(end)) => Ok((start, end)),
        _ => Err(unreadable),
    }
}

/// The logical attributes of each code unit of `text`, which is not empty.
fn log_attrs(text: &[u16]) -> windows::core::Result<Vec<u8>> {
    let length = text.len();
    // ScriptItemize needs room for at least two items and writes a
    // terminating item after the last: room for every code unit as an
    // item, the terminator, and one more, as NVDA allocates.
    let mut items = vec![SCRIPT_ITEM::default(); length.saturating_add(2)];
    let mut count = 0i32;
    let told = items
        .get_mut(..=length)
        .ok_or_else(|| windows::core::Error::from_hresult(E_FAIL))?;
    // SAFETY: `told` outlives the call and holds the `length + 1` items the
    // call is told of, of which it writes at most that many.
    unsafe { ScriptItemize(text, None, None, told, &raw mut count)? };
    let items = usize::try_from(count)
        .ok()
        .filter(|count| *count > 0)
        .and_then(|count| items.get(..count))
        .ok_or_else(|| windows::core::Error::from_hresult(E_FAIL))?;
    let mut attrs = vec![SCRIPT_LOGATTR::default(); length];
    for item in items.iter().rev() {
        // An item names its first code unit; one that names none of the
        // text's is passed over.
        let Ok(start) = usize::try_from(item.iCharPos) else {
            continue;
        };
        let (Some(run), Some(attributes)) = (text.get(start..), attrs.get_mut(start..)) else {
            continue;
        };
        let units = i32::try_from(run.len())
            .map_err(|_too_long| windows::core::Error::from_hresult(E_FAIL))?;
        // SAFETY: `run` holds `units` code units, and `attributes` has room
        // for an attribute for each; both outlive the call.
        unsafe {
            ScriptBreak(
                PCWSTR(run.as_ptr()),
                units,
                &raw const item.a,
                attributes.as_mut_ptr(),
            )?;
        }
    }
    Ok(attrs.into_iter().map(|attr| attr._bitfield).collect())
}

/// Whether the attribute at `at` has `bit` set.
fn stops(attrs: &[u8], at: usize, bit: u8) -> bool {
    attrs.get(at).is_some_and(|attr| attr & bit != 0)
}

/// The span from the last stop of `bit` at or before `at` to the next one
/// after it, or the text's end.
fn span(attrs: &[u8], at: usize, bit: u8) -> (usize, usize) {
    let start = (0..=at).rev().find(|&i| stops(attrs, i, bit)).unwrap_or(0);
    let end = (at.saturating_add(1)..attrs.len())
        .find(|&i| stops(attrs, i, bit))
        .unwrap_or(attrs.len());
    (start, end)
}

/// The span of the character containing UTF-16 offset `at` of `text`, as
/// Uniscribe's character stops give it: from the last stop at or before
/// `at` to the next stop after it, or the text's end. At or past the end,
/// the one code unit at `at`, as NVDA's helper answers.
///
/// # Errors
///
/// When Uniscribe fails to itemize or break the text.
pub fn character(text: &[u16], at: usize) -> windows::core::Result<(usize, usize)> {
    if at >= text.len() {
        return Ok((at, at.saturating_add(1)));
    }
    let attrs = log_attrs(text)?;
    Ok(span(&attrs, at, CHAR_STOP))
}

/// The span of the word containing UTF-16 offset `at` of `text`, as NVDA's
/// helper finds it: from the last word stop at or before `at` to the next
/// one after it, or the text's end, then corrected for white space. The
/// start moves after the nearest white space before `at` that follows
/// other text back from `at`, since white space before a word is not its
/// own (white space at `at` and just before it belongs to the word before);
/// the end moves to the end of the first white space from `at`, since a
/// word ends with the white space after it. At or past the end, the one
/// code unit at `at`, as NVDA's helper answers.
///
/// # Errors
///
/// When Uniscribe fails to itemize or break the text.
pub fn word(text: &[u16], at: usize) -> windows::core::Result<(usize, usize)> {
    if at >= text.len() {
        return Ok((at, at.saturating_add(1)));
    }
    let attrs = log_attrs(text)?;
    let (mut start, mut end) = span(&attrs, at, WORD_STOP);
    let space = |i: usize| text.get(i).copied().is_some_and(is_space);
    // White space at `at` and just before it is the word before's: going
    // back from `at`, the word starts after the first white space found
    // once other text has been passed.
    let mut skipping = true;
    for i in (start..=at).rev() {
        if space(i) {
            if skipping {
                continue;
            }
            start = i.saturating_add(1);
            break;
        }
        skipping = false;
    }
    // The word ends after the first run of white space from `at`.
    if let Some(first) = (at..end).find(|&i| space(i)) {
        end = (first..end).find(|&i| !space(i)).unwrap_or(end);
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests;
