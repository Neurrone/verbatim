//! Which text attributes the formatting asked for is read from, and what
//! their values say: NVDA's `_getFormatFieldAtRange`
//! (`NVDAObjects/UIA/__init__.py` 366 to 456), raw, since Core words it.

use verbatim_model::{
    Alignment, BulletStyle, Colour, Comment, FontSize, Format, FormatAttribute, FormatSet,
    HeadingLevel, Indents, LineStyle, Revision, TextPosition,
};
use verbatim_windows_calls::api::uia::UiaAttributeId;

use crate::answers::Attribute;
use crate::platform::Value;
use verbatim_windows_calls::api::uia::numbers::attribute::{
    ALIGNMENT, ANNOTATION_TYPES, BACKGROUND_COLOR, BULLET_STYLE, CULTURE, FONT_NAME, FONT_SIZE,
    FONT_WEIGHT, FOREGROUND_COLOR, INDENT_FIRST_LINE, INDENT_LEADING, INDENT_TRAILING, IS_ITALIC,
    IS_SUBSCRIPT, IS_SUPERSCRIPT, LINE_SPACING, LINK, STRIKETHROUGH_STYLE, STYLE_ID, STYLE_NAME,
    UNDERLINE_STYLE,
};
use verbatim_windows_calls::api::uia::numbers::style::HEADING_1;
use verbatim_windows_calls::api::uia::numbers::{alignment, annotation, bullet_style, line_style};

/// The attributes `asked` is read from, with the language's, which is always
/// asked, in one order for one set, as they are a recorded call's argument.
/// What UI Automation has no attribute for adds none.
pub(super) fn ids(asked: FormatSet) -> Vec<UiaAttributeId> {
    let mut ids = vec![CULTURE];
    for attribute in FormatAttribute::ALL {
        if asked.contains(attribute) {
            ids.extend_from_slice(of(attribute));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

const fn of(attribute: FormatAttribute) -> &'static [UiaAttributeId] {
    match attribute {
        FormatAttribute::FontName => &[FONT_NAME],
        FormatAttribute::FontSize => &[FONT_SIZE],
        FormatAttribute::Color => &[FOREGROUND_COLOR],
        FormatAttribute::BackgroundColor => &[BACKGROUND_COLOR],
        FormatAttribute::FontAttributes => &[FONT_WEIGHT, IS_ITALIC, UNDERLINE_STYLE],
        FormatAttribute::Strikethrough => &[STRIKETHROUGH_STYLE],
        FormatAttribute::UnderlineStyle => &[UNDERLINE_STYLE],
        FormatAttribute::BulletStyle => &[BULLET_STYLE],
        FormatAttribute::SpellingErrors
        | FormatAttribute::GrammarErrors
        | FormatAttribute::Comments
        | FormatAttribute::Revisions
        | FormatAttribute::Bookmarks => &[ANNOTATION_TYPES],
        FormatAttribute::Links => &[LINK],
        FormatAttribute::Position => &[IS_SUPERSCRIPT, IS_SUBSCRIPT],
        FormatAttribute::Indentation => &[INDENT_FIRST_LINE, INDENT_LEADING, INDENT_TRAILING],
        FormatAttribute::Alignment => &[ALIGNMENT],
        FormatAttribute::LineSpacing => &[LINE_SPACING],
        FormatAttribute::Style => &[STYLE_NAME],
        FormatAttribute::Headings => &[STYLE_ID],
        FormatAttribute::Highlight
        | FormatAttribute::Pages
        | FormatAttribute::LineNumbers
        | FormatAttribute::Tables
        | FormatAttribute::LayoutTables
        | FormatAttribute::CellBorders
        | FormatAttribute::Lists
        | FormatAttribute::Graphics => &[],
    }
}

/// The attributes of one range, each with its value.
pub(super) struct Attributes<'a> {
    /// What was asked.
    pub(super) asked: FormatSet,
    pub(super) ids: &'a [UiaAttributeId],
    pub(super) values: &'a [Attribute],
}

impl Attributes<'_> {
    /// Whether one has more than one value over the range.
    pub(super) fn mixed(&self) -> bool {
        let mixed = |value: &Attribute| matches!(value, Attribute::Value(Value::Mixed));
        self.values.iter().any(mixed)
    }

    fn get(&self, id: UiaAttributeId) -> Option<&Attribute> {
        let place = self.ids.iter().position(|asked| *asked == id)?;
        self.values.get(place)
    }

    fn integer(&self, id: UiaAttributeId) -> Option<i32> {
        match self.get(id)? {
            Attribute::Value(Value::I4(value)) => Some(*value),
            Attribute::Value(_) | Attribute::Object | Attribute::Unreadable => None,
        }
    }

    fn flag(&self, id: UiaAttributeId) -> Option<bool> {
        match self.get(id)? {
            Attribute::Value(Value::Bool(value)) => Some(*value),
            Attribute::Value(_) | Attribute::Object | Attribute::Unreadable => None,
        }
    }

    fn string(&self, id: UiaAttributeId) -> Option<String> {
        match self.get(id)? {
            Attribute::Value(Value::Text(value)) => Some(value.clone()),
            Attribute::Value(_) | Attribute::Object | Attribute::Unreadable => None,
        }
    }

    /// A measure in points, in hundredths.
    fn hundredths(&self, id: UiaAttributeId) -> Option<i32> {
        match self.get(id)? {
            Attribute::Value(Value::R8(points)) => rounded(*points * 100.0),
            Attribute::Value(_) | Attribute::Object | Attribute::Unreadable => None,
        }
    }

    /// Whether it is a link: a link's value is the range it leads to, or
    /// anything else that is not nothing (`_getFormatFieldLinks`, 329).
    fn link(&self) -> Option<bool> {
        Some(match self.get(LINK)? {
            Attribute::Object => true,
            Attribute::Value(Value::Bool(is)) => *is,
            Attribute::Value(Value::I4(value)) => *value != 0,
            Attribute::Value(Value::Text(value)) => !value.is_empty(),
            Attribute::Value(
                Value::Absent | Value::R8(_) | Value::I4s(_) | Value::R8s(_) | Value::Mixed,
            )
            | Attribute::Unreadable => return None,
        })
    }

    /// The annotations on it: some providers give one value and not a list
    /// (`_getFormatFieldAnnotationTypes`, 351).
    fn annotations(&self) -> Option<&[i32]> {
        match self.get(ANNOTATION_TYPES)? {
            Attribute::Value(Value::I4s(types)) => Some(types),
            Attribute::Value(Value::I4(kind)) => Some(std::slice::from_ref(kind)),
            Attribute::Value(_) | Attribute::Object | Attribute::Unreadable => None,
        }
    }

    /// Whether it names an annotation, which may be of a part of the range
    /// alone: Word answers a part's for the whole ("an entire text chunk can give
    /// valid annotation types", `NVDAObjects/UIA/wordDocument.py`, 526 to 534).
    pub(super) fn annotated(&self) -> bool {
        self.annotations()
            .is_some_and(|types| types.iter().any(|kind| *kind != 0))
    }

    /// Its place against the line: on it only where the provider says that it
    /// is neither above nor below.
    fn position(&self) -> Option<TextPosition> {
        match (self.flag(IS_SUPERSCRIPT), self.flag(IS_SUBSCRIPT)) {
            (Some(true), _) => Some(TextPosition::Superscript),
            (_, Some(true)) => Some(TextPosition::Subscript),
            (None, None) => None,
            (Some(false) | None, Some(false) | None) => Some(TextPosition::Baseline),
        }
    }

    /// The locale whose name is the language, none for none given
    /// (`_getFormatFieldCulture`, 380).
    pub(super) fn culture(&self) -> Option<i32> {
        self.integer(CULTURE).filter(|culture| *culture != 0)
    }

    /// The formatting they give, in `language`.
    pub(super) fn format(&self, language: Option<String>) -> Format {
        let asked = |attribute| self.asked.contains(attribute);
        let annotations = self.annotations();
        let annotated = |by, kind: i32| {
            let annotations = annotations.filter(|_| asked(by))?;
            Some(annotations.contains(&kind))
        };
        let is = |by, kind| annotated(by, kind) == Some(true);
        // TODO(port): a comment that is a draft or resolved, and a bookmark,
        // which are annotation types Word registers
        // (`_UIACustomAnnotationTypes`), with the office phase.
        let revision = if is(FormatAttribute::Revisions, annotation::INSERTION) {
            Some(Revision::Inserted)
        } else if is(FormatAttribute::Revisions, annotation::DELETION) {
            Some(Revision::Deleted)
        } else {
            None
        };
        Format {
            language,
            font_name: self.string(FONT_NAME),
            font_size: self
                .hundredths(FONT_SIZE)
                .and_then(|size| u32::try_from(size).ok())
                .map(FontSize::Points),
            bold: self.integer(FONT_WEIGHT).map(|weight| weight >= 700),
            italic: self.flag(IS_ITALIC),
            underline: self.integer(UNDERLINE_STYLE).map(line_style),
            strikethrough: self.integer(STRIKETHROUGH_STYLE).map(line_style),
            position: self.position(),
            color: self.integer(FOREGROUND_COLOR).map(colour),
            background: self.integer(BACKGROUND_COLOR).map(colour),
            style: self.string(STYLE_NAME),
            alignment: self.integer(ALIGNMENT).and_then(alignment),
            indents: Indents::new(
                self.hundredths(INDENT_FIRST_LINE),
                self.hundredths(INDENT_LEADING),
                self.hundredths(INDENT_TRAILING),
            ),
            line_spacing: self
                .string(LINE_SPACING)
                .filter(|spacing| !spacing.is_empty()),
            link: self.link(),
            heading: self.integer(STYLE_ID).and_then(heading),
            bullet: self.integer(BULLET_STYLE).map(bullet),
            spelling_error: annotated(FormatAttribute::SpellingErrors, annotation::SPELLING_ERROR),
            grammar_error: annotated(FormatAttribute::GrammarErrors, annotation::GRAMMAR_ERROR),
            revision,
            comment: is(FormatAttribute::Comments, annotation::COMMENT).then_some(Comment::Open),
            ..Format::default()
        }
    }
}

/// `number` as a whole one, none past `i32`.
fn rounded(number: f64) -> Option<i32> {
    let number = number.round();
    let within = f64::from(i32::MIN)..=f64::from(i32::MAX);
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "whole and within `i32`"
    )]
    within.contains(&number).then_some(number as i32)
}

fn heading(style: i32) -> Option<HeadingLevel> {
    let level = style.checked_sub(HEADING_1)?.checked_add(1)?;
    HeadingLevel::try_from(u8::try_from(level).ok()?).ok()
}

/// A colour from a `COLORREF`, whose low byte is red.
const fn colour(value: i32) -> Colour {
    let [red, green, blue, _] = value.to_le_bytes();
    Colour::Rgb(red, green, blue)
}

const fn alignment(value: i32) -> Option<Alignment> {
    Some(match value {
        alignment::LEFT => Alignment::Left,
        alignment::CENTERED => Alignment::Centre,
        alignment::RIGHT => Alignment::Right,
        alignment::JUSTIFIED => Alignment::Justified,
        _ => return None,
    })
}

/// A `TextDecorationLineStyle`.
const fn line_style(value: i32) -> LineStyle {
    match value {
        line_style::NONE => LineStyle::None,
        line_style::SINGLE => LineStyle::Single,
        line_style::WORDS_ONLY => LineStyle::WordsOnly,
        line_style::DOUBLE => LineStyle::Double,
        line_style::DOT => LineStyle::Dotted,
        line_style::DASH => LineStyle::Dashed,
        line_style::DASH_DOT => LineStyle::DotDash,
        line_style::DASH_DOT_DOT => LineStyle::DotDotDash,
        line_style::WAVY => LineStyle::Wavy,
        line_style::THICK_SINGLE => LineStyle::Thick,
        line_style::DOUBLE_WAVY => LineStyle::DoubleWavy,
        line_style::THICK_WAVY => LineStyle::ThickWavy,
        line_style::LONG_DASH => LineStyle::LongDash,
        line_style::THICK_DASH => LineStyle::ThickDashed,
        line_style::THICK_DASH_DOT => LineStyle::ThickDotDash,
        line_style::THICK_DASH_DOT_DOT => LineStyle::ThickDotDotDash,
        line_style::THICK_DOT => LineStyle::ThickDotted,
        line_style::THICK_LONG_DASH => LineStyle::ThickLongDash,
        _ => LineStyle::Other,
    }
}

/// A `BulletStyle`.
const fn bullet(value: i32) -> BulletStyle {
    match value {
        bullet_style::NONE => BulletStyle::None,
        bullet_style::HOLLOW_ROUND_BULLET => BulletStyle::HollowRound,
        bullet_style::FILLED_ROUND_BULLET => BulletStyle::FilledRound,
        bullet_style::HOLLOW_SQUARE_BULLET => BulletStyle::HollowSquare,
        bullet_style::FILLED_SQUARE_BULLET => BulletStyle::FilledSquare,
        bullet_style::DASH_BULLET => BulletStyle::Dash,
        _ => BulletStyle::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(asked: &[FormatAttribute], values: &[(UiaAttributeId, Attribute)]) -> Format {
        let asked = FormatSet::of(asked);
        let ids = ids(asked);
        let value = |id| {
            let given = values.iter().find(|(given, _)| *given == id);
            given.map_or(Attribute::Value(Value::Absent), |(_, value)| value.clone())
        };
        let values: Vec<_> = ids.iter().copied().map(value).collect();
        let attributes = Attributes {
            asked,
            ids: &ids,
            values: &values,
        };
        attributes.format(None)
    }

    /// The attributes of NVDA's default settings, once each and in one order,
    /// with the language's though nothing is asked; and none for what UI
    /// Automation has no attribute for.
    #[test]
    fn a_set_asks_its_attributes_once() {
        let asked = FormatSet::of(&[
            FormatAttribute::Links,
            FormatAttribute::Headings,
            FormatAttribute::SpellingErrors,
            FormatAttribute::GrammarErrors,
            FormatAttribute::Comments,
            FormatAttribute::Tables,
        ]);
        assert_eq!(ids(asked), [CULTURE, ANNOTATION_TYPES, STYLE_ID, LINK]);
        assert_eq!(ids(FormatSet::of(&[FormatAttribute::Pages])), [CULTURE]);
    }

    /// A value given is told from one the provider does not support, an object
    /// is a link, a list of annotations tells each kind asked, and one alone is
    /// taken as a list.
    #[test]
    fn values_become_raw_formatting() {
        let asked = [
            FormatAttribute::Links,
            FormatAttribute::Headings,
            FormatAttribute::SpellingErrors,
            FormatAttribute::Revisions,
            FormatAttribute::FontAttributes,
            FormatAttribute::Color,
            FormatAttribute::FontSize,
        ];
        assert_eq!(read(&asked, &[]), Format::default());
        let format = read(
            &asked,
            &[
                (LINK, Attribute::Object),
                (STYLE_ID, Attribute::Value(Value::I4(HEADING_1 + 1))),
                (
                    ANNOTATION_TYPES,
                    Attribute::Value(Value::I4s(vec![
                        annotation::SPELLING_ERROR,
                        annotation::DELETION,
                        annotation::COMMENT,
                    ])),
                ),
                (FONT_WEIGHT, Attribute::Value(Value::I4(700))),
                (UNDERLINE_STYLE, Attribute::Value(Value::I4(7))),
                (FOREGROUND_COLOR, Attribute::Value(Value::I4(0x0003_0201))),
                (FONT_SIZE, Attribute::Value(Value::R8(10.5))),
            ],
        );
        let expected = Format {
            link: Some(true),
            heading: HeadingLevel::try_from(2).ok(),
            spelling_error: Some(true),
            revision: Some(Revision::Deleted),
            bold: Some(true),
            underline: Some(LineStyle::DotDotDash),
            color: Some(Colour::Rgb(1, 2, 3)),
            font_size: Some(FontSize::Points(1050)),
            ..Format::default()
        };
        assert_eq!(format, expected);
        let grammar = [(
            ANNOTATION_TYPES,
            Attribute::Value(Value::I4(annotation::GRAMMAR_ERROR)),
        )];
        let format = read(&[FormatAttribute::GrammarErrors], &grammar);
        assert_eq!(format.grammar_error, Some(true));
        assert_eq!(format.spelling_error, None);
        let past = [(STYLE_ID, Attribute::Value(Value::I4(HEADING_1 + 9)))];
        assert_eq!(read(&[FormatAttribute::Headings], &past).heading, None);
        // Each attribute that any formatting is read from is asked, and gives its own.
        let text = |text: &str| Attribute::Value(Value::Text(text.to_owned()));
        let number = |number| Attribute::Value(Value::I4(number));
        let flag = |flag| Attribute::Value(Value::Bool(flag));
        let points = |points| Attribute::Value(Value::R8(points));
        let every = [
            (BACKGROUND_COLOR, number(0x0006_0504)),
            (BULLET_STYLE, number(bullet_style::DASH_BULLET)),
            (FONT_NAME, text("Calibri")),
            (FONT_SIZE, points(11.0)),
            (FONT_WEIGHT, number(400)),
            (FOREGROUND_COLOR, number(0x0003_0201)),
            (ALIGNMENT, number(alignment::JUSTIFIED)),
            (INDENT_FIRST_LINE, points(1.0)),
            (INDENT_LEADING, points(2.0)),
            (INDENT_TRAILING, points(3.0)),
            (IS_ITALIC, flag(true)),
            (IS_SUBSCRIPT, flag(true)),
            (IS_SUPERSCRIPT, flag(false)),
            (STRIKETHROUGH_STYLE, number(line_style::DOUBLE)),
            (UNDERLINE_STYLE, number(line_style::WAVY)),
            (ANNOTATION_TYPES, number(annotation::INSERTION)),
            (STYLE_NAME, text("Quote")),
            (STYLE_ID, number(HEADING_1 + 2)),
            (LINK, flag(false)),
            (LINE_SPACING, text("Double")),
        ];
        let given = every.iter().map(|(id, _)| *id);
        let mut given: Vec<_> = given.chain([CULTURE]).collect();
        given.sort_unstable();
        assert_eq!(ids(FormatSet::of(&FormatAttribute::ALL)), given);
        let expected = Format {
            background: Some(Colour::Rgb(4, 5, 6)),
            bullet: Some(BulletStyle::Dash),
            font_name: Some("Calibri".to_owned()),
            font_size: Some(FontSize::Points(1100)),
            bold: Some(false),
            color: Some(Colour::Rgb(1, 2, 3)),
            alignment: Some(Alignment::Justified),
            indents: Indents::new(Some(100), Some(200), Some(300)),
            italic: Some(true),
            position: Some(TextPosition::Subscript),
            strikethrough: Some(LineStyle::Double),
            underline: Some(LineStyle::Wavy),
            spelling_error: Some(false),
            grammar_error: Some(false),
            revision: Some(Revision::Inserted),
            style: Some("Quote".to_owned()),
            heading: HeadingLevel::try_from(3).ok(),
            link: Some(false),
            line_spacing: Some("Double".to_owned()),
            ..Format::default()
        };
        assert_eq!(read(&FormatAttribute::ALL, &every), expected);
    }

    /// A list and one alone name an annotation; an empty list, none, zero and
    /// what is mixed name none.
    #[test]
    fn an_annotation_is_named_by_a_list_or_alone() {
        let named = |value| {
            let values = [Attribute::Value(value)];
            let attributes = Attributes {
                asked: FormatSet::of(&[FormatAttribute::SpellingErrors]),
                ids: &[ANNOTATION_TYPES],
                values: &values,
            };
            attributes.annotated()
        };
        assert!(
            named(Value::I4s(vec![annotation::SPELLING_ERROR]))
                && named(Value::I4(annotation::SPELLING_ERROR))
        );
        let none = [
            Value::I4s(Vec::new()),
            Value::I4(0),
            Value::Absent,
            Value::Mixed,
        ];
        assert!(!none.into_iter().any(named));
    }
}
