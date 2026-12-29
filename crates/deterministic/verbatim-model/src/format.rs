//! The formatting of text as a source gives it, and which of it a read asks
//! for. Core words it, since wording depends on the user's language.

use serde::{Deserialize, Serialize};

/// Raw formatting of a stretch of text. `None`: not asked, or the source has
/// no one value for it, an attribute whose own read failed among them, as in
/// NVDA (`UIAHandler/utils.py` 248). What is `None` is not written in a message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    /// The language, a BCP 47 tag such as `zh-CN`: always asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The font's name, "Calibri".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_name: Option<String>,
    /// The font's size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<FontSize>,
    /// Whether it is bold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// Whether it is italic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    /// The line under it, [`LineStyle::None`] for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underline: Option<LineStyle>,
    /// The line through it, [`LineStyle::None`] for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strikethrough: Option<LineStyle>,
    /// How it is emphasised.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emphasis: Option<Emphasis>,
    /// Whether it is highlighted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlighted: Option<bool>,
    /// Its place against the line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<TextPosition>,
    /// Its colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Colour>,
    /// Its background's colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Colour>,
    /// Its style's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Its paragraph's alignment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    /// Its paragraph's indents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indents: Option<Indents>,
    /// Its line spacing, as the source words it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<String>,
    /// Whether it is a link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<bool>,
    /// The level of the heading it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<HeadingLevel>,
    /// The bullet of the list item it is in, [`BulletStyle::None`] outside a list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bullet: Option<BulletStyle>,
    /// Whether it is a spelling error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spelling_error: Option<bool>,
    /// Whether it is a grammar error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grammar_error: Option<bool>,
    /// The tracked change it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    /// The comment on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<Comment>,
    /// Whether it is bookmarked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<bool>,
    /// The page it is on, as the source numbers it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// The section it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<u32>,
    /// The line it is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_number: Option<u32>,
    /// Whether what follows it is collapsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
}

/// A font's size.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FontSize {
    /// In hundredths of a point.
    Points(u32),
    /// As a page's style gives it, "1.5em".
    Css(String),
}

/// How text is emphasised.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Emphasis {
    /// Strong.
    Strong,
    /// Emphasised.
    Emphasised,
    /// Both.
    Both,
}

/// Text's place against its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextPosition {
    /// On the line.
    Baseline,
    /// Above it.
    Superscript,
    /// Below it.
    Subscript,
}

/// A colour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Colour {
    /// Red, green and blue.
    Rgb(u8, u8, u8),
    /// None: what is behind shows.
    Transparent,
    /// As the source names it.
    Named(String),
}

/// A paragraph's alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alignment {
    /// To the left.
    Left,
    /// Centred.
    Centre,
    /// To the right.
    Right,
    /// To both sides.
    Justified,
}

/// A paragraph's indents, in hundredths of a point, each `None` where the
/// source gives none. One with no indent at all is not made, nor decoded: that
/// is [`Format::indents`] being `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "IndentFields")]
pub struct Indents {
    first_line: Option<i32>,
    left: Option<i32>,
    right: Option<i32>,
}

/// An [`Indents`] before it is checked.
#[derive(Deserialize)]
struct IndentFields {
    first_line: Option<i32>,
    left: Option<i32>,
    right: Option<i32>,
}

impl Indents {
    /// The first line's, the left and the right; `None` when there is none.
    #[must_use]
    pub const fn new(
        first_line: Option<i32>,
        left: Option<i32>,
        right: Option<i32>,
    ) -> Option<Self> {
        match (first_line, left, right) {
            (None, None, None) => None,
            _ => Some(Self {
                first_line,
                left,
                right,
            }),
        }
    }

    /// The first line's.
    #[must_use]
    pub const fn first_line(self) -> Option<i32> {
        self.first_line
    }

    /// The left.
    #[must_use]
    pub const fn left(self) -> Option<i32> {
        self.left
    }

    /// The right.
    #[must_use]
    pub const fn right(self) -> Option<i32> {
        self.right
    }
}

impl TryFrom<IndentFields> for Indents {
    type Error = &'static str;

    fn try_from(fields: IndentFields) -> Result<Self, Self::Error> {
        let IndentFields {
            first_line,
            left,
            right,
        } = fields;
        Self::new(first_line, left, right).ok_or("the indents hold no indent")
    }
}

/// A heading's level, 1 to 9.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct HeadingLevel(u8);

impl TryFrom<u8> for HeadingLevel {
    type Error = &'static str;

    fn try_from(level: u8) -> Result<Self, Self::Error> {
        if matches!(level, 1..=9) {
            Ok(Self(level))
        } else {
            Err("a heading's level is not 1 to 9")
        }
    }
}

impl From<HeadingLevel> for u8 {
    fn from(level: HeadingLevel) -> Self {
        level.0
    }
}

/// A tracked change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Revision {
    /// Inserted.
    Inserted,
    /// Deleted.
    Deleted,
}

/// A comment's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Comment {
    /// Open.
    Open,
    /// Not posted yet.
    Draft,
    /// Resolved.
    Resolved,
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

/// A kind of formatting a read may ask for, one for each setting of NVDA's
/// document formatting (`config/configSpec.py` 239 to 286) that changes what a
/// provider is asked: UI Automation (`_getFormatFieldAtRange`,
/// `NVDAObjects/UIA/__init__.py` 391 to 418, and `UIA/wordDocument.py`), an
/// edit control, or Office's object models (`NVDAObjects/window/winword.py` 489
/// to 512, `excel.py`). A source that has no such formatting leaves it `None`,
/// so what is asked is the same of every text. The settings that only change
/// what is said of an answer are not here, nor whether formatting after the
/// cursor is looked for, which is no kind of formatting. The language is always
/// asked.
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
    /// Spelling errors.
    SpellingErrors,
    /// Grammar errors.
    GrammarErrors,
    /// Links.
    Links,
    /// Superscript and subscript.
    Position,
    /// A paragraph's indents.
    Indentation,
    /// Alignment.
    Alignment,
    /// Line spacing.
    LineSpacing,
    /// The style's name.
    Style,
    /// Headings.
    Headings,
    /// Comments.
    Comments,
    /// Insertions and deletions tracked.
    Revisions,
    /// Bookmarks.
    Bookmarks,
    /// Highlighted text.
    Highlight,
    /// Page and section numbers, and the text's columns.
    Pages,
    /// Line numbers.
    LineNumbers,
    /// What a table and its cells are, where the source answers it as formatting.
    Tables,
    /// The same of tables used for layout.
    LayoutTables,
    /// A cell's borders.
    CellBorders,
    /// Lists, where the source answers them only when asked.
    Lists,
    /// Pictures, the same.
    Graphics,
}

impl FormatAttribute {
    /// Every attribute, in declaration order.
    pub const ALL: [Self; 28] = [
        Self::FontName,
        Self::FontSize,
        Self::Color,
        Self::BackgroundColor,
        Self::FontAttributes,
        Self::Strikethrough,
        Self::UnderlineStyle,
        Self::BulletStyle,
        Self::SpellingErrors,
        Self::GrammarErrors,
        Self::Links,
        Self::Position,
        Self::Indentation,
        Self::Alignment,
        Self::LineSpacing,
        Self::Style,
        Self::Headings,
        Self::Comments,
        Self::Revisions,
        Self::Bookmarks,
        Self::Highlight,
        Self::Pages,
        Self::LineNumbers,
        Self::Tables,
        Self::LayoutTables,
        Self::CellBorders,
        Self::Lists,
        Self::Graphics,
    ];

    const fn bit(self) -> u32 {
        match self {
            Self::FontName => 1 << 0,
            Self::FontSize => 1 << 1,
            Self::Color => 1 << 2,
            Self::BackgroundColor => 1 << 3,
            Self::FontAttributes => 1 << 4,
            Self::Strikethrough => 1 << 5,
            Self::UnderlineStyle => 1 << 6,
            Self::BulletStyle => 1 << 7,
            Self::SpellingErrors => 1 << 8,
            Self::GrammarErrors => 1 << 9,
            Self::Links => 1 << 10,
            Self::Position => 1 << 11,
            Self::Indentation => 1 << 12,
            Self::Alignment => 1 << 13,
            Self::LineSpacing => 1 << 14,
            Self::Style => 1 << 15,
            Self::Headings => 1 << 16,
            Self::Comments => 1 << 17,
            Self::Revisions => 1 << 18,
            Self::Bookmarks => 1 << 19,
            Self::Highlight => 1 << 20,
            Self::Pages => 1 << 21,
            Self::LineNumbers => 1 << 22,
            Self::Tables => 1 << 23,
            Self::LayoutTables => 1 << 24,
            Self::CellBorders => 1 << 25,
            Self::Lists => 1 << 26,
            Self::Graphics => 1 << 27,
        }
    }
}

/// A set of [`FormatAttribute`]s, stored as a bitmask. One with a bit of no
/// attribute does not decode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct FormatSet(u32);

impl TryFrom<u32> for FormatSet {
    type Error = &'static str;

    fn try_from(bits: u32) -> Result<Self, Self::Error> {
        if bits & !Self::ALL.0 == 0 {
            Ok(Self(bits))
        } else {
            Err("a format set has a bit of no attribute")
        }
    }
}

impl From<FormatSet> for u32 {
    fn from(set: FormatSet) -> Self {
        set.0
    }
}

impl FormatSet {
    /// No attribute.
    pub const NONE: Self = Self(0);
    /// What NVDA's settings report by default (`config/configSpec.py` 239 to
    /// 287), of what decides which formatting is read. The default theme
    /// reports the same.
    pub const BY_DEFAULT: Self = Self::of(&[
        FormatAttribute::SpellingErrors,
        FormatAttribute::GrammarErrors,
        FormatAttribute::Links,
        FormatAttribute::Headings,
        FormatAttribute::Comments,
        FormatAttribute::Revisions,
        FormatAttribute::Bookmarks,
        FormatAttribute::Highlight,
        FormatAttribute::Pages,
        FormatAttribute::Tables,
        FormatAttribute::Lists,
        FormatAttribute::Graphics,
    ]);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A set holds exactly the attributes it was made of or given, and loses
    /// one taken away; every attribute is in the whole set, each with a bit of
    /// its own, and none in the empty one.
    #[test]
    fn a_format_set_holds_the_attributes_it_was_given() {
        let held = |set: FormatSet| {
            let mut held = FormatAttribute::ALL.to_vec();
            held.retain(|attribute| set.contains(*attribute));
            held
        };
        let set = FormatSet::of(&[FormatAttribute::FontName, FormatAttribute::Color]);
        assert_eq!(
            held(set),
            [FormatAttribute::FontName, FormatAttribute::Color]
        );
        let set = set
            .with(FormatAttribute::Bookmarks)
            .without(FormatAttribute::FontName);
        assert_eq!(
            held(set),
            [FormatAttribute::Color, FormatAttribute::Bookmarks]
        );
        assert_eq!(held(FormatSet::ALL), FormatAttribute::ALL);
        assert_eq!(held(FormatSet::NONE), []);
        for attribute in FormatAttribute::ALL {
            assert_eq!(held(FormatSet::of(&[attribute])), [attribute]);
        }
    }

    /// Each value no source gives does not decode, beside one that does.
    #[test]
    fn invalid_formatting_does_not_decode() {
        let past = u32::from(FormatSet::ALL) + 1;
        assert!(serde_json::from_str::<FormatSet>(&past.to_string()).is_err());
        assert_eq!(
            serde_json::from_str::<FormatSet>("0").ok(),
            Some(FormatSet::NONE)
        );
        for (level, valid) in [(0, false), (1, true), (9, true), (10, false)] {
            let decoded = serde_json::from_str::<HeadingLevel>(&level.to_string());
            assert_eq!(decoded.is_ok(), valid, "{level}");
        }
        let none = r#"{"first_line":null,"left":null,"right":null}"#;
        assert!(serde_json::from_str::<Indents>(none).is_err());
        assert!(serde_json::from_str::<Indents>(&none.replacen("null", "0", 1)).is_ok());
    }

    /// Formatting a source has none of is not written, and what is written is
    /// read back whole.
    #[test]
    fn only_formatting_there_is_is_written() {
        let written = |format: &Format| serde_json::to_string(format).expect("JSON");
        assert_eq!(written(&Format::default()), "{}");
        let format = Format {
            font_size: Some(FontSize::Points(1100)),
            heading: HeadingLevel::try_from(2).ok(),
            indents: Indents::new(None, Some(3600), None),
            ..Format::default()
        };
        let read = serde_json::from_str::<Format>(&written(&format));
        assert_eq!(read.ok(), Some(format));
    }
}
