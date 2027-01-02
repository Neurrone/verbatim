// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler,
// Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! What a focus's text says after its properties, NVDA's `getObjectSpeech`
//! for an object whose text is reported (`speech/speech.py` 905 to 923):
//! its selected text, or else its caret's line.

use verbatim_model::{Message, Phrase, SelectionText};

use crate::machinery::commands_and_events::speech::Span;
use crate::machinery::focus::FocusText;

/// `BLANK_CHUNK_CHARS` (`speech/speech.py` 176).
const BLANK_CHUNK_CHARS: [char; 5] = [' ', '\n', '\r', '\0', '\u{a0}'];

/// `MAX_LENGTH_FOR_SELECTION_REPORTING` (1303).
const MAX_LENGTH_FOR_SELECTION_REPORTING: usize = 512;

/// `isBlank` (179 to 186): whether `text` is said as "blank", empty or
/// only spaces, line breaks, NUL and no-break space.
pub(crate) fn is_blank(text: &str) -> bool {
    text.chars().all(|each| BLANK_CHUNK_CHARS.contains(&each))
}

/// `text`, or "blank" when `isBlank` holds.
pub(crate) fn text_or_blank(text: &str) -> Span {
    if is_blank(text) {
        Span::message(Message::Blank)
    } else {
        Span::text(text)
    }
}

/// The speech of `text`: `getPreselectedTextSpeech` (1254 to 1273) for a
/// selection, and for a line its text, or "blank" when `isBlank` holds, as
/// `getTextInfoSpeech` says a line for the reason of the caret (1936 to
/// 1940).
// TODO(port): the placeholder before an empty text's line (834 to 848), which only
// web fields have (`docs/parity/focus-announcement.md`, "Focus announcement content and property order").
pub(super) fn speech(text: &FocusText) -> Span {
    match text {
        FocusText::Selected { text, characters } => {
            Span::phrase(Phrase::Preselected(selection_message(text, *characters)))
        }
        FocusText::Line(line) => text_or_blank(line),
    }
}

/// `_getSelectionMessageSpeech` for a string (1306 to 1330): the text, or
/// its count of characters over the whole selection, at 512 or more, by
/// grapheme cluster where NVDA counts code points
/// (`docs/parity/text.md`, "Selecting with Shift"). A text that a reader cut,
/// by its bytes, can have fewer than 512 where each is long, as a family
/// emoji of 25 bytes is; the cut text is then said as if it were whole.
pub(crate) fn selection_message(text: &str, characters: u32) -> SelectionText {
    if usize::try_from(characters).is_ok_and(|length| length < MAX_LENGTH_FOR_SELECTION_REPORTING) {
        SelectionText::Text(text.to_owned())
    } else {
        SelectionText::Characters(characters)
    }
}
