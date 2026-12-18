//! The text protocol (milestone M4): how an outpost sends text to Core and
//! how Core asks an outpost to read text, select, or move the caret (`books/dev/src/reference/crates/verbatim-model.md`, "The text protocol").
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
//! - Text carries its language in [`LanguageRun`]s, so speech can switch
//!   voices and word segmentation can follow the language.

use serde::{Deserialize, Serialize};

/// The most UTF-8 bytes of text one chunk a reader reads carries. A
/// longer unit (a minified file's single line) is cut at a character
/// boundary at or before this length and marked truncated.
pub const MAX_CHUNK_BYTES: usize = 64 * 1024;

/// The most UTF-8 bytes of text one [`SelectionChange`] carries; its
/// [`characters`](SelectionChange::characters) count is always complete.
pub const MAX_SELECTION_TEXT_BYTES: usize = 4 * 1024;

/// The most UTF-8 bytes of text a [`crate::steps::RangeText`] carries, for a copy
/// to the clipboard.
pub const MAX_RANGE_BYTES: usize = 1024 * 1024;

/// The most bytes a focus's selected text ([`crate::property::TextSummary`])
/// may take as JSON, read whole as NVDA reads it: half the 32 MiB a frame
/// of the readers' pipes may take (`MAX_FRAME_BYTES` in
/// `crates/verbatim-process/src/transport/frame.rs`), so the answer that carries
/// it fits one frame. A larger selection fails its read, logged.
pub const MAX_SUMMARY_JSON_BYTES: usize = 16 * 1024 * 1024;

/// A read of several units stops adding units once the text it read
/// reaches this many UTF-16 code units (as the providers count text, so at
/// most three times as many UTF-8 bytes), so a batch of long units stays
/// bounded; it always carries at least one.
pub const MAX_READ_AHEAD_TEXT: usize = 32 * 1024;

/// A text unit, of the units NVDA's text ranges move and expand by
/// (`docs/nvda/text-infos.md`, "The contract"), as far as M4 uses them.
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

/// The language of a span of a chunk's text, from the provider's culture
/// or language attribute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageRun {
    /// Byte offset of the span's start in the chunk's text.
    pub start: u32,
    /// Byte offset just past the span's end.
    pub end: u32,
    /// BCP 47 language tag, such as `zh-CN`.
    pub language: String,
}

/// The formatting of a stretch of text, as an outpost read it (milestone M4
/// item 7; `docs/nvda/document-formatting.md`). An attribute the provider
/// does not expose, or that its read did not ask for ([`TextDetails`]), is
/// `None` (false for the errors).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextAttributes {
    /// The text is a spelling error.
    pub spelling_error: bool,
    /// The text is a grammar error.
    pub grammar_error: bool,
    /// The font's name, "Calibri".
    pub font_name: Option<String>,
    /// The font's size as spoken, "11.0 pt".
    pub font_size: Option<String>,
    /// The text's color as spoken, "dark red".
    pub color: Option<String>,
    /// Whether the text is bold.
    pub bold: Option<bool>,
    /// Whether the text is italic.
    pub italic: Option<bool>,
    /// Whether the text is underlined, read for the font attributes.
    pub underline: Option<bool>,
    /// The kind of underline, read for its own indication; when it is
    /// read, underlining is reported by its kind.
    pub underline_style: Option<LineStyle>,
    /// The kind of line through the text, [`LineStyle::None`] for none.
    pub strikethrough: Option<LineStyle>,
    /// The background's color as spoken, "light grey".
    pub background_color: Option<String>,
    /// The bullet of the list item the text is in, [`BulletStyle::None`]
    /// outside a list.
    pub bullet: Option<BulletStyle>,
    /// The text is a link.
    pub link: bool,
}

/// A kind of line drawn under or through text: UIA's text decoration line
/// styles, named as Microsoft Word names its underlines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LineStyle {
    /// No line.
    None,
    /// One line.
    Single,
    /// One line under the words but not the spaces between them.
    WordsOnly,
    /// Two lines.
    Double,
    /// Dots.
    Dotted,
    /// Dashes.
    Dashed,
    /// Dots and dashes.
    DotDash,
    /// Two dots, then a dash.
    DotDotDash,
    /// A wave.
    Wavy,
    /// One thick line.
    Thick,
    /// Two waves.
    DoubleWavy,
    /// A thick wave.
    ThickWavy,
    /// Long dashes.
    LongDash,
    /// Thick dashes.
    ThickDashed,
    /// Thick dots and dashes.
    ThickDotDash,
    /// Thick dots, two then a dash.
    ThickDotDotDash,
    /// Thick dots.
    ThickDotted,
    /// Thick long dashes.
    ThickLongDash,
    /// A line of a kind the application does not name.
    Other,
}

impl LineStyle {}

/// The bullet of a list item: UIA's bullet styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BulletStyle {
    /// Not a bulleted list item.
    None,
    /// A hollow round bullet.
    HollowRound,
    /// A filled round bullet.
    FilledRound,
    /// A hollow square bullet.
    HollowSquare,
    /// A filled square bullet.
    FilledSquare,
    /// A dash.
    Dash,
    /// A bullet of a kind the application does not name.
    Other,
}

/// One stretch of a chunk's text with the same formatting: a byte range of
/// the chunk's text and its attributes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatRun {
    /// The byte offset in the chunk's text where the stretch starts.
    pub start: u32,
    /// The byte offset just past its end.
    pub end: u32,
    /// Its formatting.
    pub attributes: TextAttributes,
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
/// changing (a key that deletes) (`docs/parity/text.md`).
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

/// A formatting attribute a text read may fetch, one per attribute the
/// theme switches (`books/dev/src/reference/crates/verbatim-core.md`, "Formatting").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FormatAttribute {
    /// The font's name.
    FontName,
    /// The font's size.
    FontSize,
    /// The text's colour.
    Color,
    /// The background's colour.
    BackgroundColor,
    /// Bold, italic and underline.
    FontAttributes,
    /// Strikethrough.
    Strikethrough,
    /// The kind of underline.
    UnderlineStyle,
    /// A list item's bullet.
    BulletStyle,
}

impl FormatAttribute {
    /// Every attribute, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::FontName,
        Self::FontSize,
        Self::Color,
        Self::BackgroundColor,
        Self::FontAttributes,
        Self::Strikethrough,
        Self::UnderlineStyle,
        Self::BulletStyle,
    ];

    const fn bit(self) -> u8 {
        match self {
            Self::FontName => 1 << 0,
            Self::FontSize => 1 << 1,
            Self::Color => 1 << 2,
            Self::BackgroundColor => 1 << 3,
            Self::FontAttributes => 1 << 4,
            Self::Strikethrough => 1 << 5,
            Self::UnderlineStyle => 1 << 6,
            Self::BulletStyle => 1 << 7,
        }
    }
}

/// A set of [`FormatAttribute`]s, stored as a bitmask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FormatSet(u8);

impl FormatSet {
    /// No attribute.
    pub const NONE: Self = Self(0);
    /// Every attribute.
    pub const ALL: Self = Self::of(&FormatAttribute::ALL);

    /// The set of `attributes`.
    #[must_use]
    pub const fn of(mut attributes: &[FormatAttribute]) -> Self {
        let mut bits = 0;
        while let [first, rest @ ..] = attributes {
            bits |= first.bit();
            attributes = rest;
        }
        Self(bits)
    }

    /// Whether `attribute` is in the set.
    #[must_use]
    pub const fn contains(self, attribute: FormatAttribute) -> bool {
        self.0 & attribute.bit() != 0
    }

    /// This set with `attribute` added.
    #[must_use]
    pub const fn with(self, attribute: FormatAttribute) -> Self {
        Self(self.0 | attribute.bit())
    }

    /// This set without `attribute`.
    #[must_use]
    pub const fn without(self, attribute: FormatAttribute) -> Self {
        Self(self.0 & !attribute.bit())
    }
}

/// What a text read fetches beyond the text: the format attributes the
/// settings ask for, spelling and grammar errors, and links. Core chooses
/// it per request from its settings, the read's unit and its reason, and
/// the outpost reads exactly what it names
/// (`books/dev/src/reference/crates/verbatim-core.md`, "Formatting").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextDetails {
    /// The format attributes.
    pub formats: FormatSet,
    /// Spelling errors.
    pub spelling_errors: bool,
    /// Grammar errors.
    pub grammar_errors: bool,
    /// Links.
    pub links: bool,
}

impl TextDetails {
    /// Every detail.
    pub const ALL: Self = Self {
        formats: FormatSet::ALL,
        spelling_errors: true,
        grammar_errors: true,
        links: true,
    };

    /// Nothing beyond the text.
    pub const NONE: Self = Self {
        formats: FormatSet::NONE,
        spelling_errors: false,
        grammar_errors: false,
        links: false,
    };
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
/// (`docs/nvda/editable-text-and-terminals.md`). The key is always passed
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

    /// A set holds exactly the attributes it was made of or given, and
    /// loses one taken away; every attribute is in the whole set and none in
    /// the empty one.
    #[test]
    fn a_format_set_holds_the_attributes_it_was_given() {
        let set = FormatSet::of(&[FormatAttribute::FontName, FormatAttribute::Color]);
        let held = |set: FormatSet| FormatAttribute::ALL.map(|attribute| set.contains(attribute));
        assert_eq!(
            held(set),
            [true, false, true, false, false, false, false, false]
        );
        let set = set
            .with(FormatAttribute::BulletStyle)
            .without(FormatAttribute::FontName);
        assert_eq!(
            held(set),
            [false, false, true, false, false, false, false, true]
        );
        assert_eq!(held(FormatSet::ALL), [true; 8]);
        assert_eq!(held(FormatSet::NONE), [false; 8]);
        assert_eq!(
            FormatSet::NONE
                .with(FormatAttribute::Color)
                .without(FormatAttribute::Color),
            FormatSet::NONE
        );
    }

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
