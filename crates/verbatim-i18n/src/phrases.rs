//! The phrases Verbatim composes: a report's message, a table's size, a
//! selection, a typing echo, and an offset's percentage.

use crate::messages;
use crate::names::character_name;
use i18n_embed::fluent::FluentLanguageLoader;
use verbatim_model::ShownValue;
use verbatim_model::synth::{SettingId, SynthId, ids};

/// The localized wording of a fixed reader message — a navigation edge and
/// its siblings — used by the speech pipeline when it renders
/// `SegmentContent::Message` spans. Wording matches NVDA's.
#[must_use]
pub fn message_text(loader: &FluentLanguageLoader, message: verbatim_model::Message) -> String {
    use verbatim_model::{Landmark, Message};
    match message {
        Message::NoNextObject => i18n_embed_fl::fl!(loader, "message-no-next-object"),
        Message::NoPreviousObject => i18n_embed_fl::fl!(loader, "message-no-previous-object"),
        Message::NoContainingObject => i18n_embed_fl::fl!(loader, "message-no-containing-object"),
        Message::NoObjectsInside => i18n_embed_fl::fl!(loader, "message-no-objects-inside"),
        Message::Landmark(landmark) => match landmark {
            Landmark::Banner => i18n_embed_fl::fl!(loader, "landmark-banner"),
            Landmark::Complementary => i18n_embed_fl::fl!(loader, "landmark-complementary"),
            Landmark::ContentInfo => i18n_embed_fl::fl!(loader, "landmark-content-info"),
            Landmark::Main => i18n_embed_fl::fl!(loader, "landmark-main"),
            Landmark::Navigation => i18n_embed_fl::fl!(loader, "landmark-navigation"),
            Landmark::Search => i18n_embed_fl::fl!(loader, "landmark-search"),
            Landmark::Form => i18n_embed_fl::fl!(loader, "landmark-form"),
        },
        Message::Desktop => i18n_embed_fl::fl!(loader, "message-desktop"),
        Message::Top => i18n_embed_fl::fl!(loader, "message-top"),
        Message::Bottom => i18n_embed_fl::fl!(loader, "message-bottom"),
        Message::Left => i18n_embed_fl::fl!(loader, "message-left"),
        Message::Right => i18n_embed_fl::fl!(loader, "message-right"),
        Message::Blank => i18n_embed_fl::fl!(loader, "message-blank"),
        Message::MoveToFocus => i18n_embed_fl::fl!(loader, "message-move-to-focus"),
        Message::NoNavigatorObject => i18n_embed_fl::fl!(loader, "message-no-navigator-object"),
        Message::NoFocus => i18n_embed_fl::fl!(loader, "message-no-focus"),
        Message::Activate => i18n_embed_fl::fl!(loader, "message-activate"),
        Message::NoAction => i18n_embed_fl::fl!(loader, "message-no-action"),
        Message::Invoke => i18n_embed_fl::fl!(loader, "message-invoke"),
        Message::Space => i18n_embed_fl::fl!(loader, "message-space"),
        Message::StartMarked => i18n_embed_fl::fl!(loader, "message-start-marked"),
        Message::NoStartMarker => i18n_embed_fl::fl!(loader, "message-no-start-marker"),
        Message::NoStatusBarInformation => {
            i18n_embed_fl::fl!(loader, "message-no-status-bar-information")
        }
        Message::NoStatusLineFound => i18n_embed_fl::fl!(loader, "message-no-status-line-found"),
        Message::PressTwiceToCopy => i18n_embed_fl::fl!(loader, "message-press-twice-to-copy"),
        Message::CaretMovesReview => i18n_embed_fl::fl!(loader, "message-caret-moves-review"),
        Message::CaretDoesNotMoveReview => {
            i18n_embed_fl::fl!(loader, "message-caret-does-not-move-review")
        }
        Message::NotSupported => i18n_embed_fl::fl!(loader, "message-not-supported"),
        Message::CannotSelect => i18n_embed_fl::fl!(loader, "message-cannot-select"),
        Message::NoCaret => i18n_embed_fl::fl!(loader, "message-no-caret"),
        Message::SecureDesktop => i18n_embed_fl::fl!(loader, "message-secure-desktop"),
        Message::ReportNewOutputOn => i18n_embed_fl::fl!(loader, "message-report-new-output-on"),
        Message::ReportNewOutputOff => {
            i18n_embed_fl::fl!(loader, "message-report-new-output-off")
        }
        Message::TerminalLineCut => i18n_embed_fl::fl!(loader, "message-terminal-line-cut"),
        Message::SelectionRemoved => i18n_embed_fl::fl!(loader, "message-selection-removed"),
        Message::UnableToCopy => i18n_embed_fl::fl!(loader, "clipboard-copy-failed"),
        Message::NoSettings => i18n_embed_fl::fl!(loader, "message-no-settings"),
        Message::DelayedCharacterDescriptionsOn => {
            i18n_embed_fl::fl!(loader, "message-delayed-character-descriptions-on")
        }
        Message::DelayedCharacterDescriptionsOff => {
            i18n_embed_fl::fl!(loader, "message-delayed-character-descriptions-off")
        }
        Message::ConfigurationSaved => i18n_embed_fl::fl!(loader, "message-configuration-saved"),
        Message::DialogRequiresResponse => {
            i18n_embed_fl::fl!(loader, "message-dialog-requires-response")
        }
        Message::RecordingEnabled => i18n_embed_fl::fl!(loader, "recording-enabled"),
        Message::RecordingVideoEnabled => i18n_embed_fl::fl!(loader, "recording-video-enabled"),
        Message::RecordingVideoFailed => i18n_embed_fl::fl!(loader, "recording-video-failed"),
        Message::RecordingFailed => i18n_embed_fl::fl!(loader, "recording-failed"),
        Message::RecordingStopped => i18n_embed_fl::fl!(loader, "recording-stopped"),
        Message::RecordingSaving => i18n_embed_fl::fl!(loader, "recording-saving"),
        Message::RecordingSaved => i18n_embed_fl::fl!(loader, "recording-saved"),
        Message::RecordingPartlySaved => i18n_embed_fl::fl!(loader, "recording-partly-saved"),
        Message::RecordingNotSaved => i18n_embed_fl::fl!(loader, "recording-not-saved"),
        Message::RecordingStillSaving => i18n_embed_fl::fl!(loader, "recording-still-saving"),
    }
}

/// `value` of a property said plainly, in the text its line of
/// `verbatim_model::spoken!` names, which does not compile without that text; as it
/// is for one with no words of its own.
fn property_text(
    loader: &FluentLanguageLoader,
    property: verbatim_model::property::Plain,
    value: &str,
) -> String {
    macro_rules! said {
        (as $kind:ident) => {{
            let _no_words = loader;
            value.to_owned()
        }};
        (in $text:literal) => {
            i18n_embed_fl::fl!(loader, $text, value = value)
        };
    }
    macro_rules! texts {
        ($([$($rule:ident)*] $($plain:ident ($($form:tt)+))*)+) => {
            match property {
                $($(verbatim_model::property::Plain::$plain => said!($($form)+),)*)+
            }
        };
    }
    verbatim_model::spoken!(texts)
}

/// "3 rows", or "1 row".
fn row_count_text(loader: &FluentLanguageLoader, rows: u32) -> String {
    if rows == 1 {
        i18n_embed_fl::fl!(loader, "phrase-table-row")
    } else {
        i18n_embed_fl::fl!(loader, "phrase-table-rows", count = rows.to_string())
    }
}

/// "2 columns", or "1 column".
fn column_count_text(loader: &FluentLanguageLoader, columns: u32) -> String {
    if columns == 1 {
        i18n_embed_fl::fl!(loader, "phrase-table-column")
    } else {
        i18n_embed_fl::fl!(loader, "phrase-table-columns", count = columns.to_string())
    }
}

/// NVDA's "with 3 rows and 2 columns", with one count when the other is 0.
fn table_counts(loader: &FluentLanguageLoader, rows: u32, columns: u32) -> String {
    match (rows, columns) {
        (0, columns) => i18n_embed_fl::fl!(
            loader,
            "phrase-table-counts-one",
            counts = column_count_text(loader, columns)
        ),
        (rows, 0) => i18n_embed_fl::fl!(
            loader,
            "phrase-table-counts-one",
            counts = row_count_text(loader, rows)
        ),
        (rows, columns) => i18n_embed_fl::fl!(
            loader,
            "phrase-table-counts",
            rows = row_count_text(loader, rows),
            columns = column_count_text(loader, columns)
        ),
    }
}

/// The localized wording of a reader message with values in it
/// (`SegmentContent::Phrase`), used by the speech pipeline when it renders
/// utterances. Wording matches NVDA's.
#[must_use]
pub fn phrase_text(loader: &FluentLanguageLoader, phrase: &verbatim_model::Phrase) -> String {
    use verbatim_model::Phrase;
    match phrase {
        Phrase::Selected(text) => {
            i18n_embed_fl::fl!(
                loader,
                "phrase-selected",
                text = selection_text(loader, text)
            )
        }
        Phrase::Unselected(text) => {
            i18n_embed_fl::fl!(
                loader,
                "phrase-unselected",
                text = selection_text(loader, text)
            )
        }
        Phrase::SelectedInstead(text) => i18n_embed_fl::fl!(
            loader,
            "phrase-selected-instead",
            text = selection_text(loader, text)
        ),
        Phrase::Preselected(text) => {
            i18n_embed_fl::fl!(
                loader,
                "phrase-preselected",
                text = selection_text(loader, text)
            )
        }
        Phrase::Positioned { x, y } => i18n_embed_fl::fl!(
            loader,
            "phrase-positioned",
            x = x.to_string(),
            y = y.to_string()
        ),
        Phrase::OffsetPositioned {
            offset,
            length,
            point,
        } => {
            let percent = offset_percent(*offset, *length);
            match point {
                Some((x, y)) => i18n_embed_fl::fl!(
                    loader,
                    "phrase-offset-percent-at",
                    percent = percent,
                    x = x.to_string(),
                    y = y.to_string()
                ),
                None => i18n_embed_fl::fl!(loader, "phrase-offset-percent", percent = percent),
            }
        }
        Phrase::SpeakTypedCharacters(mode) => i18n_embed_fl::fl!(
            loader,
            "phrase-speak-typed-characters",
            mode = typing_echo_name(loader, *mode)
        ),
        Phrase::SpeakTypedWords(mode) => i18n_embed_fl::fl!(
            loader,
            "phrase-speak-typed-words",
            mode = typing_echo_name(loader, *mode)
        ),
        Phrase::TableCounts { rows, columns } => table_counts(loader, *rows, *columns),
        Phrase::SkippedLines(1) => {
            i18n_embed_fl::fl!(loader, "phrase-skipped-line", count = "1")
        }
        Phrase::SkippedLines(count) => {
            i18n_embed_fl::fl!(loader, "phrase-skipped-lines", count = count.to_string())
        }
        Phrase::SkippedUncountedLines => {
            i18n_embed_fl::fl!(loader, "phrase-skipped-uncounted-lines")
        }
        Phrase::SkippedMoreThanLines(1) => {
            i18n_embed_fl::fl!(loader, "phrase-skipped-more-than-line", count = "1")
        }
        Phrase::SkippedMoreThanLines(count) => i18n_embed_fl::fl!(
            loader,
            "phrase-skipped-more-than-lines",
            count = count.to_string()
        ),
        Phrase::SkippedAboutLines(1) => {
            i18n_embed_fl::fl!(loader, "phrase-skipped-about-line", count = "1")
        }
        Phrase::SkippedAboutLines(count) => i18n_embed_fl::fl!(
            loader,
            "phrase-skipped-about-lines",
            count = count.to_string()
        ),
        Phrase::Items(1) => i18n_embed_fl::fl!(loader, "phrase-item", count = "1"),
        Phrase::Items(count) => {
            i18n_embed_fl::fl!(loader, "phrase-items", count = count.to_string())
        }
        Phrase::Property(property, value) => property_text(loader, *property, value),
        Phrase::LockKeyState { key, on } => messages::toggle_key_state(loader, *key, *on),
        Phrase::CopiedToClipboard(text) => messages::clipboard_copied(loader, text),
        Phrase::SynthesizerNotStarted { chosen, used } => i18n_embed_fl::fl!(
            loader,
            "synth-not-started",
            chosen = synthesizer_name(loader, chosen),
            used = synthesizer_name(loader, used)
        ),
        Phrase::BuiltInModuleFailed(module) => {
            i18n_embed_fl::fl!(loader, "built-in-module-failed", module = module.as_str())
        }
        Phrase::BuiltInModulesFailed => {
            i18n_embed_fl::fl!(loader, "built-in-modules-failed")
        }
        Phrase::RulesReloaded => i18n_embed_fl::fl!(loader, "rules-reloaded"),
        Phrase::ModuleReloaded(module) => {
            i18n_embed_fl::fl!(loader, "module-reloaded", module = module.as_str())
        }
        Phrase::ModuleReloadFailed { module, reason } => i18n_embed_fl::fl!(
            loader,
            "module-reload-failed",
            module = module.as_str(),
            reason = reason.as_str()
        ),
        Phrase::ReloadFailed(reason) => {
            i18n_embed_fl::fl!(loader, "reload-failed", reason = reason.as_str())
        }
        Phrase::SynthSetting { id, value } => i18n_embed_fl::fl!(
            loader,
            "phrase-synth-setting",
            name = setting_name(loader, id),
            value = shown_value(loader, value)
        ),
    }
}

/// The name the ring gives the setting `id`: NVDA's `displayName` of it
/// (`synthDriverHandler.py` 119 to 222). One Verbatim has no name for is said
/// as written.
fn setting_name(loader: &FluentLanguageLoader, id: &SettingId) -> String {
    match id.0.as_str() {
        "voice" => i18n_embed_fl::fl!(loader, "synth-ring-voice"),
        "variant" => i18n_embed_fl::fl!(loader, "synth-ring-variant"),
        "rate" => i18n_embed_fl::fl!(loader, "synth-ring-rate"),
        "rate-boost" => i18n_embed_fl::fl!(loader, "synth-ring-rate-boost"),
        "pitch" => i18n_embed_fl::fl!(loader, "synth-ring-pitch"),
        "inflection" => i18n_embed_fl::fl!(loader, "synth-ring-inflection"),
        "volume" => i18n_embed_fl::fl!(loader, "synth-ring-volume"),
        written => written.to_owned(),
    }
}

fn shown_value(loader: &FluentLanguageLoader, value: &ShownValue) -> String {
    match value {
        ShownValue::Number(number) => number.to_string(),
        ShownValue::Named(name) => name.clone(),
        ShownValue::Switch(true) => i18n_embed_fl::fl!(loader, "synth-ring-on"),
        ShownValue::Switch(false) => i18n_embed_fl::fl!(loader, "synth-ring-off"),
    }
}

/// The name of the synthesizer `id`; one Verbatim has not is said as the
/// settings write it.
fn synthesizer_name(loader: &FluentLanguageLoader, id: &SynthId) -> String {
    ids::message(&id.0).map_or_else(|| id.0.clone(), |message| loader.get(message))
}

/// How far through a text of `length` units `offset` is, as a whole
/// percentage: computed in floating point and rounded half to even, as
/// NVDA words the place, and an empty text taken as one unit long.
fn offset_percent(offset: u32, length: u32) -> String {
    let percent = f64::from(offset) / f64::from(length.max(1)) * 100.0;
    format!("{percent:.0}")
}

/// The spoken form of text named in a selection announcement: the text, a
/// lone character by its name, or a count of characters.
fn selection_text(loader: &FluentLanguageLoader, text: &verbatim_model::SelectionText) -> String {
    use verbatim_model::SelectionText;
    match text {
        SelectionText::Text(text) => text.clone(),
        SelectionText::Character(character) => {
            character_name(loader, character, None).unwrap_or_else(|| character.clone())
        }
        SelectionText::Characters(count) => {
            i18n_embed_fl::fl!(loader, "phrase-characters", count = count.to_string())
        }
    }
}

/// The localized name of a typing echo choice, as its toggle announces it.
#[must_use]
pub fn typing_echo_name(loader: &FluentLanguageLoader, mode: verbatim_model::TypingEcho) -> String {
    use verbatim_model::TypingEcho;
    match mode {
        TypingEcho::Off => i18n_embed_fl::fl!(loader, "typing-echo-off"),
        TypingEcho::EditControls => i18n_embed_fl::fl!(loader, "typing-echo-edit-controls"),
        TypingEcho::Always => i18n_embed_fl::fl!(loader, "typing-echo-always"),
    }
}
