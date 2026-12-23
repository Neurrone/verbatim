//! The words for formatting: a font, an underline, a bullet, an earcon and a
//! theme's problem.

use crate::locale::loader;
use crate::names::indication_name;
use i18n_embed::fluent::FluentLanguageLoader;

/// The spoken words for a formatting span (`SegmentContent::Format`):
/// NVDA's "spelling error" and "out of spelling error", "bold" and "no
/// bold" and the other font attributes, "strikethrough", "link" and "out
/// of link", a background color as "light grey background" or, after a
/// color, "on light grey", and a font name, size, or color as the text
/// the span holds, which NVDA forms from the application's font name, the
/// size in points ("11.0 pt") and its own name for the color ("dark red")
/// (`nvda/source/speech/speech.py` 2620 to 3120, `getFormatFieldSpeech`;
/// `nvda/source/NVDAObjects/UIA/__init__.py` 193 to 202 and 282 to 288).
/// The kind of
/// an underline is named as Microsoft Word names it ("double underline",
/// "wave underline"), a single one as NVDA's "underlined"
/// (`nvda/source/NVDAObjects/window/winword.py` 111 to 147,
/// `WdUnderline._displayStringLabels`); a bullet as NVDA names its
/// character ("bullet", "white bullet", "black square";
/// `nvda/source/locale/en/symbols.dic` 102 to 126).
#[must_use]
pub fn format_text(loader: &FluentLanguageLoader, format: &verbatim_model::TextFormat) -> String {
    use verbatim_model::{LineStyle, TextFormat};
    match format {
        TextFormat::SpellingError => i18n_embed_fl::fl!(loader, "format-spelling-error"),
        TextFormat::NotSpellingError => i18n_embed_fl::fl!(loader, "format-not-spelling-error"),
        TextFormat::GrammarError => i18n_embed_fl::fl!(loader, "format-grammar-error"),
        TextFormat::NotGrammarError => i18n_embed_fl::fl!(loader, "format-not-grammar-error"),
        TextFormat::Bold => i18n_embed_fl::fl!(loader, "format-bold"),
        TextFormat::NotBold => i18n_embed_fl::fl!(loader, "format-not-bold"),
        TextFormat::Italic => i18n_embed_fl::fl!(loader, "format-italic"),
        TextFormat::NotItalic => i18n_embed_fl::fl!(loader, "format-not-italic"),
        TextFormat::Underline => i18n_embed_fl::fl!(loader, "format-underline"),
        TextFormat::NotUnderline => i18n_embed_fl::fl!(loader, "format-not-underline"),
        TextFormat::FontName(text) | TextFormat::FontSize(text) | TextFormat::Color(text) => {
            text.clone()
        }
        TextFormat::BackgroundColor(color) => {
            i18n_embed_fl::fl!(loader, "format-background-color", color = color.as_str())
        }
        TextFormat::OnBackgroundColor(color) => {
            i18n_embed_fl::fl!(loader, "format-on-background-color", color = color.as_str())
        }
        TextFormat::Strikethrough(LineStyle::None) => {
            i18n_embed_fl::fl!(loader, "format-not-strikethrough")
        }
        TextFormat::Strikethrough(LineStyle::Double) => {
            i18n_embed_fl::fl!(loader, "format-double-strikethrough")
        }
        TextFormat::Strikethrough(_) => i18n_embed_fl::fl!(loader, "format-strikethrough"),
        TextFormat::UnderlineStyle(style) => underline_text(loader, *style),
        TextFormat::Bullet(style) => bullet_text(loader, *style),
        TextFormat::Link => i18n_embed_fl::fl!(loader, "format-link"),
        TextFormat::NotLink => i18n_embed_fl::fl!(loader, "format-not-link"),
    }
}

/// The words for an underline of `style`: NVDA's "underlined" for a
/// single one or one the application does not name, and Microsoft Word's
/// name for the others ("double underline", "wave underline").
fn underline_text(loader: &FluentLanguageLoader, style: verbatim_model::LineStyle) -> String {
    use i18n_embed_fl::fl;
    use verbatim_model::LineStyle;
    match style {
        LineStyle::None => fl!(loader, "format-not-underline"),
        LineStyle::WordsOnly => fl!(loader, "format-underline-words-only"),
        LineStyle::Double => fl!(loader, "format-underline-double"),
        LineStyle::Dotted => fl!(loader, "format-underline-dotted"),
        LineStyle::Dashed => fl!(loader, "format-underline-dashed"),
        LineStyle::DotDash => fl!(loader, "format-underline-dot-dash"),
        LineStyle::DotDotDash => fl!(loader, "format-underline-dot-dot-dash"),
        LineStyle::Wavy => fl!(loader, "format-underline-wavy"),
        LineStyle::Thick => fl!(loader, "format-underline-thick"),
        LineStyle::DoubleWavy => fl!(loader, "format-underline-double-wavy"),
        LineStyle::ThickWavy => fl!(loader, "format-underline-thick-wavy"),
        LineStyle::LongDash => fl!(loader, "format-underline-long-dash"),
        LineStyle::ThickDashed => fl!(loader, "format-underline-thick-dashed"),
        LineStyle::ThickDotDash => fl!(loader, "format-underline-thick-dot-dash"),
        LineStyle::ThickDotDotDash => fl!(loader, "format-underline-thick-dot-dot-dash"),
        LineStyle::ThickDotted => fl!(loader, "format-underline-thick-dotted"),
        LineStyle::ThickLongDash => fl!(loader, "format-underline-thick-long-dash"),
        LineStyle::Single | LineStyle::Other => fl!(loader, "format-underline"),
    }
}

/// The words for a bullet of `style`, as NVDA names the character Word
/// shows for it: "bullet", "white bullet", "black square", "white square",
/// "dash".
fn bullet_text(loader: &FluentLanguageLoader, style: verbatim_model::BulletStyle) -> String {
    use i18n_embed_fl::fl;
    use verbatim_model::BulletStyle;
    match style {
        BulletStyle::HollowRound => fl!(loader, "format-bullet-hollow-round"),
        BulletStyle::HollowSquare => fl!(loader, "format-bullet-hollow-square"),
        BulletStyle::FilledSquare => fl!(loader, "format-bullet-filled-square"),
        BulletStyle::Dash => fl!(loader, "format-bullet-dash"),
        BulletStyle::None | BulletStyle::FilledRound | BulletStyle::Other => {
            fl!(loader, "format-bullet")
        }
    }
}

/// The spoken words for an event a theme reports by speech ("browse
/// mode", "40 percent").
#[must_use]
pub fn earcon_text(loader: &FluentLanguageLoader, earcon: verbatim_model::Earcon) -> String {
    use verbatim_model::Earcon;
    match earcon {
        Earcon::AppNotResponding => i18n_embed_fl::fl!(loader, "earcon-app-not-responding"),
        Earcon::Start => i18n_embed_fl::fl!(loader, "earcon-start"),
        Earcon::Exit => i18n_embed_fl::fl!(loader, "earcon-exit"),
        Earcon::Error => i18n_embed_fl::fl!(loader, "earcon-error"),
        Earcon::BrowseMode => i18n_embed_fl::fl!(loader, "earcon-browse-mode"),
        Earcon::FocusMode => i18n_embed_fl::fl!(loader, "earcon-focus-mode"),
        Earcon::SuggestionsOpened => i18n_embed_fl::fl!(loader, "earcon-suggestions-opened"),
        Earcon::SuggestionsClosed => i18n_embed_fl::fl!(loader, "earcon-suggestions-closed"),
        Earcon::Progress(percent) => {
            i18n_embed_fl::fl!(loader, "earcon-progress", percent = percent.to_string())
        }
    }
}

/// A problem found loading a theme, worded for the theme panel's
/// description.
#[must_use]
pub fn theme_problem_text(problem: &verbatim_config::ThemeProblem) -> String {
    use verbatim_config::ThemeProblem;
    let loader = loader();
    match problem {
        ThemeProblem::UnknownIndication { id } => {
            i18n_embed_fl::fl!(loader, "theme-problem-unknown-indication", id = id.as_str())
        }
        ThemeProblem::SoundOnlyWithoutSound { indication } => i18n_embed_fl::fl!(
            loader,
            "theme-problem-sound-only-without-sound",
            indication = indication_name(*indication)
        ),
        ThemeProblem::MissingSound { indication, file } => i18n_embed_fl::fl!(
            loader,
            "theme-problem-missing-sound",
            indication = indication_name(*indication),
            file = file.as_str()
        ),
        ThemeProblem::UnreadableSound {
            indication,
            file,
            reason,
        } => i18n_embed_fl::fl!(
            loader,
            "theme-problem-unreadable-sound",
            indication = indication_name(*indication),
            file = file.as_str(),
            reason = reason.as_str()
        ),
        ThemeProblem::InvalidSoundName { indication, file } => i18n_embed_fl::fl!(
            loader,
            "theme-problem-invalid-sound-name",
            indication = indication_name(*indication),
            file = file.as_str()
        ),
        ThemeProblem::UnknownVoiceStyle { indication, style } => i18n_embed_fl::fl!(
            loader,
            "theme-problem-unknown-voice-style",
            indication = indication_name(*indication),
            style = style.as_str()
        ),
        ThemeProblem::GainTooHigh {
            indication: Some(indication),
        } => i18n_embed_fl::fl!(
            loader,
            "theme-problem-gain-too-high",
            indication = indication_name(*indication)
        ),
        ThemeProblem::GainTooHigh { indication: None } => {
            i18n_embed_fl::fl!(loader, "theme-problem-theme-gain-too-high")
        }
    }
}
