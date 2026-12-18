// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler,
// Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! What a focus's text says after its properties, NVDA's `getObjectSpeech`
//! for an object whose text is reported (`speech/speech.py` 905 to 923):
//! its selected text, or else its caret's line.

use verbatim_model::property::TextSummary;
use verbatim_model::{Message, Phrase, SelectionText};

use crate::machinery::speech::Span;

/// `BLANK_CHUNK_CHARS` (`speech/speech.py` 176).
const BLANK_CHUNK_CHARS: [char; 5] = [' ', '\n', '\r', '\0', '\u{a0}'];

/// `MAX_LENGTH_FOR_SELECTION_REPORTING` (1303).
const MAX_LENGTH_FOR_SELECTION_REPORTING: usize = 512;

/// `isBlank` (179 to 186): whether `text` is said as "blank", empty or
/// only spaces, line breaks, NUL and no-break space.
pub(crate) fn is_blank(text: &str) -> bool {
    text.chars().all(|each| BLANK_CHUNK_CHARS.contains(&each))
}

/// The speech of `summary`: `getPreselectedTextSpeech` (1254 to 1273) for a
/// selection, and for a line its text, or "blank" when `isBlank` holds, as
/// `getTextInfoSpeech` says a line for the reason of the caret (1936 to
/// 1940).
// TODO(port): the placeholder before an empty text's line (834 to 848),
// pending in `docs/parity/focus-announcement.md`.
pub(super) fn speech(summary: &TextSummary) -> Span {
    match summary {
        TextSummary::Selected(text) => Span::phrase(Phrase::Preselected(selection_message(text))),
        TextSummary::Line(line) if is_blank(line) => Span::message(Message::Blank),
        TextSummary::Line(line) => Span::text(line.clone()),
    }
}

/// `_getSelectionMessageSpeech` for a string (1306 to 1330): the text, or
/// its count of characters, code points as Python's `len` counts them, at
/// 512 or more.
fn selection_message(text: &str) -> SelectionText {
    let length = text.chars().count();
    if length < MAX_LENGTH_FOR_SELECTION_REPORTING {
        SelectionText::Text(text.to_owned())
    } else {
        SelectionText::Characters(u32::try_from(length).unwrap_or(u32::MAX))
    }
}
