//! The text protocol (milestone M4): how an outpost sends text to Core and
//! how Core asks an outpost to read text, select, or move the caret.
//!
//! The rules the types follow:
//!
//! - Positions are the provider's, not Core's. A position is an opaque
//!   anchor the reader minted, plus a byte offset into the UTF-8 text of
//!   the chunk that anchor started (`verbatim_protocol::peer`'s `Anchor`
//!   and `Point`). Core never does arithmetic on provider positions; it only
//!   slices text it received, and the outpost converts between UTF-8 bytes
//!   and its own units (UTF-16 code units, UIA text ranges) at the
//!   boundary.
//! - Text is read on request, one unit at a time, never the whole document.
//! - Every chunk is capped at [`MAX_CHUNK_BYTES`], so one unit cannot grow
//!   Core's state without bound.
//! - A unit the provider does not support is refused, never approximated
//!   silently, and movement stops at the document's ends: a read of text
//!   reports how far it really moved.
//! - Formatting, the language among it, is [`crate::Format`]'s, answered only
//!   by a read that asks for it.

use serde::{Deserialize, Serialize};

/// The most UTF-8 bytes of text one chunk a reader reads carries. A
/// longer unit (a minified file's single line) is cut at a character
/// boundary at or before this length and marked truncated.
pub const MAX_CHUNK_BYTES: usize = 64 * 1024;

/// The most UTF-8 bytes of text one [`SelectionChange`] carries; its
/// [`characters`](SelectionChange::characters) count is always complete.
pub const MAX_SELECTION_TEXT_BYTES: usize = 4 * 1024;

/// The most UTF-8 bytes of text a [`crate::steps::RangeText`] carries, for a copy
/// to the clipboard; its [`code_points`](crate::steps::RangeText::code_points)
/// count is always complete.
pub const MAX_RANGE_BYTES: usize = 1024 * 1024;

/// A read of several units stops adding units once the text it read
/// reaches this many UTF-16 code units (as the providers count text, so at
/// most three times as many UTF-8 bytes), so a batch of long units stays
/// bounded; it always carries at least one.
pub const MAX_READ_AHEAD_TEXT: usize = 32 * 1024;

/// A text unit, of the units NVDA's text ranges move and expand by
/// (`nvda/source/textInfos/__init__.py` 311 to 326, its document being
/// NVDA's story), as far as M4 uses them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextUnit {
    /// One character: a grapheme cluster, whatever the provider's own
    /// character unit says (an emoji sequence or a letter with combining
    /// marks is one character).
    Character,
    /// The provider's word, which Core speaks where the application moved
    /// the caret itself (Control+Right Arrow), so speech matches where the
    /// caret went.
    Word,
    /// The provider's line, soft-wrapped lines included. Core never splits
    /// text on line breaks to find lines.
    Line,
    /// A sentence. Providers without one (UIA has none) refuse it
    /// ([`crate::steps::StepRefusal::NoSuchUnit`]).
    Sentence,
    /// The provider's paragraph.
    Paragraph,
    /// The provider's page, where it has pages.
    Page,
    /// The whole text. Never read as a chunk (it can be any size); used only
    /// to move to the start or end.
    Document,
}

/// Text that became selected or stopped being selected, which Core speaks
/// as NVDA's "selected" and "unselected" announcements.
///
/// The changes from a selection `[old_start, old_end)` to the selection
/// now `[new_start, new_end)` (each collapsed at the caret when nothing is
/// selected) are worked out by comparing endpoints, which only the outpost
/// can do:
///
/// - When the two do not overlap or touch (`new_end < old_start` or
///   `new_start > old_end`), the old text, if any, is unselected and the new
///   text, if any, is selected, in that order.
/// - Otherwise, first the start: `[new_start, old_start)` is selected when
///   the start moved back, `[old_start, new_start)` unselected when it
///   moved forward; then the end: `[old_end, new_end)` is selected when
///   the end moved forward, `[new_end, old_end)` unselected when it moved
///   back.
///
/// Empty changes are left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionChange {
    /// True for text newly selected, false for text no longer selected.
    pub selected: bool,
    /// The text, cut to [`MAX_SELECTION_TEXT_BYTES`].
    pub text: String,
    /// How many characters (grapheme clusters) the whole change has, even
    /// when `text` was cut.
    pub characters: u32,
}

/// What a read found compared with the node's last read, by the comparisons
/// only the provider can make.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one comparison the outpost makes"
)]
pub struct Compared {
    /// The caret left where it was.
    pub caret_moved: bool,
    /// The selection changed.
    pub selection_moved: bool,
    /// The characters beside the caret changed.
    pub beside_changed: bool,
    /// The unit at the caret changed.
    pub unit_changed: bool,
    /// The caret's line changed.
    pub line_changed: bool,
}

/// Whether `compared` is evidence of a key's effect, by its wait's effect
/// test `effect`: the caret having left where it was, the characters
/// beside it changing, the selection changing, and where the test counts
/// them, the unit at the caret changing (Delete) and the caret's line
/// changing (a key that deletes) (`docs/parity/text.md`, "What counts as a caret key's evidence").
#[must_use]
pub fn had_effect(compared: Compared, effect: crate::steps::EffectTest) -> bool {
    compared.caret_moved
        || compared.selection_moved
        || compared.beside_changed
        || (effect.unit && compared.unit_changed)
        || (effect.line && compared.line_changed)
}

/// A movement by whole units, positive forward and negative back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextMovement {
    /// The unit moved by.
    pub unit: TextUnit,
    /// How many units, and which way.
    pub count: i32,
}

/// How the selection differs from the selection baseline's range as it
/// now is, in both the terms Core may speak it in: Core chooses at the
/// answer, by its text-changed flag and the value changes waiting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionDifference {
    /// What became selected and unselected, each part's text what its
    /// range now holds, by the rule [`SelectionChange`] describes; empty when the old range and the new selection
    /// are both empty.
    pub changes: Vec<SelectionChange>,
    /// The whole new selection's text, its `selected` true; `None` when
    /// nothing is selected.
    pub new_selection: Option<SelectionChange>,
}

/// An edit control's selection, by its character offsets as the control
/// gives them (`EM_GETSEL` or `EM_EXGETSEL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditSelection {
    /// The start's offset.
    pub start: u32,
    /// The end's offset.
    pub end: u32,
}

/// What a caret key does, as Core's caret handling knows it: the motion
/// the application performs, and whether it extends the selection (the
/// key was pressed with Shift).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CaretKey {
    /// The motion.
    pub motion: CaretMotion,
    /// Shift was held: the selection changes, and the change is spoken.
    pub select: bool,
}

/// The caret motions of NVDA's editable-text commands
/// (`nvda/source/editableText.py` 387 to 413, `EditableText`'s gestures;
/// `nvda/source/NVDAObjects/behaviors.py` 247 to 253, for Enter).
/// The key is always passed
/// to the application, which moves the caret; Core only reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CaretMotion {
    /// Left Arrow.
    PreviousCharacter,
    /// Right Arrow.
    NextCharacter,
    /// Control+Left Arrow.
    PreviousWord,
    /// Control+Right Arrow.
    NextWord,
    /// Up Arrow.
    PreviousLine,
    /// Down Arrow.
    NextLine,
    /// Control+Up Arrow.
    PreviousParagraph,
    /// Control+Down Arrow.
    NextParagraph,
    /// Alt+Up Arrow: the previous sentence, where the application moves
    /// by sentence.
    PreviousSentence,
    /// Alt+Down Arrow: the next sentence, where the application moves by
    /// sentence.
    NextSentence,
    /// Home.
    StartOfLine,
    /// End.
    EndOfLine,
    /// Page Up.
    PreviousPage,
    /// Page Down.
    NextPage,
    /// Control+Home.
    Top,
    /// Control+End.
    Bottom,
    /// Backspace: deletes the character before the caret.
    Backspace,
    /// Control+Backspace: deletes the word before the caret.
    BackspaceWord,
    /// Delete: deletes the character at the caret.
    Delete,
    /// Control+Delete: deletes the word at the caret.
    DeleteWord,
    /// Control+A: selects everything.
    SelectAll,
    /// Enter in a text field other than a terminal: the application
    /// breaks the line, and the new line's text before the caret is spoken,
    /// as NVDA's new-line script speaks it.
    NewLine,
    /// Any other key passed to the application that types no text (bash's
    /// Control+A and Control+E, Alt+B and Alt+F, Control+W): what it did is
    /// judged by its evidence, text removed at the caret or where the caret
    /// landed (`docs/parity/text.md`, "TextInfo-equivalent layer").
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_judgement_counts_what_the_effect_test_names() {
        use crate::steps::EffectTest;
        let moves = EffectTest {
            unit: false,
            line: false,
        };
        let deletes_back = EffectTest {
            unit: false,
            line: true,
        };
        let deletes = EffectTest {
            unit: true,
            line: true,
        };
        let caret = Compared {
            caret_moved: true,
            ..Compared::default()
        };
        assert!(had_effect(caret, moves));
        let unit = Compared {
            unit_changed: true,
            ..Compared::default()
        };
        assert!(!had_effect(unit, moves));
        assert!(!had_effect(unit, deletes_back));
        assert!(had_effect(unit, deletes));
        let line = Compared {
            line_changed: true,
            ..Compared::default()
        };
        assert!(!had_effect(line, moves));
        assert!(had_effect(line, deletes_back));
    }
}
