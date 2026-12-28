// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Babbage B.V., Leonard de Ruijter, Wang Chong
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! NVDA's offset helpers over a text: its conversion between UTF-16 offsets
//! and the offsets of a Python string, which counts code points
//! (`WideStringOffsetConverter`, `textUtils/__init__.py` 108 to 236), and
//! its line and word finders (`textInfos/offsets.py` 89 to 188), each over
//! code points as NVDA's run over a `str`.

/// A text's code points, each with the UTF-16 offset where it ends: a lone
/// surrogate is one, as Python's `surrogatepass` decodes it.
pub(super) struct CodePoints {
    points: Vec<(char, u32)>,
}

impl CodePoints {
    /// The code points of `units`.
    pub(super) fn of(units: &[u16]) -> Self {
        let mut end = 0u32;
        let points = char::decode_utf16(units.iter().copied())
            .map(|point| {
                // A lone surrogate is one unit, as the replacement
                // character is, and one character, as NVDA's offset
                // converter counts it.
                let character = point.unwrap_or(char::REPLACEMENT_CHARACTER);
                let length: u32 = if character.len_utf16() == 2 { 2 } else { 1 };
                end = end.saturating_add(length);
                (character, end)
            })
            .collect();
        Self { points }
    }

    fn len(&self) -> usize {
        self.points.len()
    }

    fn at(&self, index: usize) -> Option<char> {
        self.points.get(index).map(|(character, _)| *character)
    }

    /// The string offset of UTF-16 offset `units` as a point's start,
    /// `encodedToStrOffsets(units, units)[0]`: the code points that end at
    /// or before it, so that an offset inside a surrogate pair is the
    /// pair's.
    pub(super) fn index_at(&self, units: u32) -> usize {
        self.points.iter().filter(|(_, end)| *end <= units).count()
    }

    /// The string offset of UTF-16 offset `units` as a range's end: the
    /// code points that start before it, so that a range ending inside a
    /// surrogate pair holds the pair.
    pub(super) fn index_ending(&self, units: u32) -> usize {
        let mut start = 0;
        self.points
            .iter()
            .take_while(|(_, end)| {
                let before = start < units;
                start = *end;
                before
            })
            .count()
    }

    /// The text as a string, and the code point index where each of its
    /// bytes starts its point, with the text's length after the last.
    fn string(&self) -> (String, Vec<usize>) {
        let line: String = self.points.iter().map(|(character, _)| character).collect();
        let mut index_of_byte = Vec::with_capacity(line.len().saturating_add(1));
        for (index, (character, _)) in self.points.iter().enumerate() {
            index_of_byte.extend(std::iter::repeat_n(index, character.len_utf8()));
        }
        index_of_byte.push(self.len());
        (line, index_of_byte)
    }

    /// The UTF-16 offset of string offset `index`, clamped to the text,
    /// `strToEncodedOffsets`.
    pub(super) fn units_at(&self, index: usize) -> u32 {
        match index.checked_sub(1) {
            None => 0,
            Some(last) => self
                .points
                .get(last.min(self.len().saturating_sub(1)))
                .map_or(0, |(_, end)| *end),
        }
    }
}

/// `units` from `start` to `end`, as NVDA slices a text by UTF-16 offsets
/// (`textInfos/offsets.py` 409 to 419): each clamped to the text, a range
/// holding every code point it touches, and nothing when it is empty or
/// reversed.
pub(super) fn slice(units: &[u16], start: u32, end: u32) -> &[u16] {
    if start >= end {
        return &[];
    }
    let text = CodePoints::of(units);
    let from = text.units_at(text.index_at(start));
    let to = text.units_at(text.index_ending(end));
    let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
        return &[];
    };
    units.get(from..to).unwrap_or_default()
}

/// Python's `str.isspace`: Unicode's white space, and the four information
/// separators, which Python counts as space by their bidirectional class.
fn is_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1C}'..='\u{1F}').contains(&character)
}

/// Whether a character's general category is a letter, a mark or a number,
/// `unicodedata.category(c)[0] in "LMN"`.
fn is_lmn(character: char) -> bool {
    verbatim_text::is_letter_mark_or_number(character)
}

/// `text.rfind(target, 0, end)`.
fn rfind(text: &CodePoints, target: char, end: usize) -> Option<usize> {
    (0..end.min(text.len()))
        .rev()
        .find(|index| text.at(*index) == Some(target))
}

/// `text.find(target, start)`.
fn find(text: &CodePoints, target: char, start: usize) -> Option<usize> {
    (start..text.len()).find(|index| text.at(*index) == Some(target))
}

/// `findStartOfLine` (`textInfos/offsets.py` 89 to 113) with no line
/// length: back from `offset` to just past the previous line break.
pub(super) fn find_start_of_line(text: &CodePoints, offset: usize) -> usize {
    let Some(last) = text.len().checked_sub(1) else {
        return 0;
    };
    let mut offset = offset.min(last);
    // `offset - 1` as Python indexes and slices with it: at 0, the text's
    // last character, and a slice to it.
    let before = offset.checked_sub(1).unwrap_or(last);
    if text.at(offset) == Some('\n') && text.at(before) == Some('\r') {
        offset = before;
    }
    let start = rfind(text, '\n', offset).or_else(|| rfind(text, '\r', offset));
    start.map_or(0, |start| start.saturating_add(1))
}

/// `findEndOfLine` (`textInfos/offsets.py` 116 to 141) with no line length:
/// on from `offset` to just past the next line break.
pub(super) fn find_end_of_line(text: &CodePoints, offset: usize) -> usize {
    let Some(last) = text.len().checked_sub(1) else {
        return 0;
    };
    let offset = offset.min(last);
    let mut end = Some(offset);
    if text.at(offset) != Some('\n') {
        end = find(text, '\n', offset);
    }
    if end.is_none() && text.at(offset) != Some('\r') {
        end = find(text, '\r', offset);
    }
    end.unwrap_or(last).saturating_add(1)
}

/// `findStartOfWord` (`textInfos/offsets.py` 144 to 164): back over white
/// space, then over letters, marks and numbers.
pub(super) fn find_start_of_word(text: &CodePoints, offset: usize) -> usize {
    if offset >= text.len() {
        return offset;
    }
    let mut offset = offset;
    while let Some(before) = offset.checked_sub(1)
        && text.at(offset).is_some_and(is_space)
    {
        offset = before;
    }
    if !text.at(offset).is_some_and(is_lmn) {
        return offset;
    }
    while let Some(before) = offset.checked_sub(1)
        && text.at(before).is_some_and(is_lmn)
    {
        offset = before;
    }
    offset
}

/// `findEndOfWord` (`textInfos/offsets.py` 167 to 188): on over letters,
/// marks and numbers, or one other character that is no separator, then
/// over white space.
pub(super) fn find_end_of_word(text: &CodePoints, offset: usize) -> usize {
    if offset >= text.len() {
        return offset.saturating_add(1);
    }
    let mut offset = offset;
    let first = text.at(offset);
    if first.is_some_and(is_lmn) {
        while text.at(offset).is_some_and(is_lmn) {
            offset = offset.saturating_add(1);
        }
    } else if !first.is_some_and(|c| is_lmn(c) || verbatim_text::is_separator(c)) {
        offset = offset.saturating_add(1);
    }
    while text.at(offset).is_some_and(is_space) {
        offset = offset.saturating_add(1);
    }
    offset
}

/// The word unit around UTF-16 offset `at` of the line `units`, relative to
/// the line, or `None` at or past its end.
///
/// The word stops are where `verbatim-text`'s segments start, by Unicode's
/// word rules through ICU4X with no language known
/// ([`verbatim_text::Segmenter::words_in`]), white space excepted: Dickson's
/// ruling of 2026-12-19 in `docs/parity/text.md`, "Text is segmented by
/// Unicode's rules", in place of NVDA's Uniscribe. What the unit spans
/// around those stops is NVDA's helper's (`calculateWordOffsets`,
/// `nvdaHelper/local/textUtils.cpp` 112 to 157): from the last stop at or
/// before `at` to the next after it, the start moved after the nearest
/// white space back from `at` once other text has been passed, so white
/// space at `at` and just before it is the word before's, and the end moved
/// to the end of the first white space from `at`, so a word takes the white
/// space after it.
pub(super) fn word_unit(units: &[u16], at: u32) -> Option<(u32, u32)> {
    let text = CodePoints::of(units);
    let at = text.index_at(at);
    if at >= text.len() {
        return None;
    }
    let (line, index_of_byte) = text.string();
    let space = |index: usize| text.at(index).is_some_and(verbatim_text::is_space);
    let rules = verbatim_text::WordRules::for_text(&line, None);
    let stops: Vec<usize> = verbatim_text::Segmenter::new()
        .words_in(&line, rules, None)
        .into_iter()
        .filter_map(|segment| index_of_byte.get(segment.start).copied())
        .filter(|&start| start == 0 || !space(start))
        .collect();
    let mut start = stops.iter().rev().find(|&&stop| stop <= at).copied()?;
    let mut end = stops
        .iter()
        .find(|&&stop| stop > at)
        .copied()
        .unwrap_or(text.len());
    let mut skipping = true;
    for index in (start..=at).rev() {
        if space(index) {
            if skipping {
                continue;
            }
            start = index.saturating_add(1);
            break;
        }
        skipping = false;
    }
    if let Some(first) = (at..end).find(|&index| space(index)) {
        end = (first..end).find(|&index| !space(index)).unwrap_or(end);
    }
    Some((text.units_at(start), text.units_at(end)))
}

/// The character around UTF-16 offset `at` of the line `units`, relative
/// to the line: the grapheme cluster holding it, by Unicode's rules through
/// ICU4X ([`verbatim_text::graphemes`]), Dickson's ruling of 2026-12-19 in
/// `docs/parity/text.md`, "Text is segmented by Unicode's rules", in place
/// of NVDA's Uniscribe character stops. At or past the line's end, the one
/// code unit at `at`, as NVDA's helper answers there
/// (`_calculateUniscribeOffsets`, `nvdaHelper/local/textUtils.cpp` 89 to
/// 93).
pub(super) fn character_unit(units: &[u16], at: u32) -> (u32, u32) {
    let text = CodePoints::of(units);
    let index = text.index_at(at);
    if index >= text.len() {
        return (at, at.saturating_add(1));
    }
    let (line, index_of_byte) = text.string();
    let cluster = verbatim_text::graphemes(&line)
        .into_iter()
        .filter_map(|range| {
            let start = index_of_byte.get(range.start).copied()?;
            let end = index_of_byte.get(range.end).copied()?;
            Some((start, end))
        })
        .find(|&(start, end)| start <= index && index < end);
    let (start, end) = cluster.unwrap_or((index, index.saturating_add(1)));
    (text.units_at(start), text.units_at(end))
}
