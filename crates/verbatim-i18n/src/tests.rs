//! Every message is there and worded, as NVDA words it where it has one.

use std::path::Path;

use unic_langid::LanguageIdentifier;
use verbatim_model::synth::SynthId;

use super::*;
use crate::locale_tests::Folders;

#[test]
fn locale_dir_overrides_language_and_keeps_fallback() {
    let dir = Path::new("locale");
    let mut files = Folders::one_language(dir, "de", "startup-message = Verbatim startet.\n");

    let loader = new_loader();
    let german: LanguageIdentifier = "de".parse().expect("valid language id");
    Language::read(&mut files, dir, &german.to_string())
        .and_then(|language| language.load_into(&loader))
        .expect("locale dir loads");

    assert_eq!(
        loader.get("startup-message"),
        "Verbatim startet.",
        "requested language wins for translated messages"
    );
    assert_eq!(
        loader.get("menu-exit"),
        "E&xit",
        "embedded English serves what the translation lacks"
    );
}

#[test]
fn missing_translation_falls_back_to_embedded_english() {
    let dir = Path::new("locale");
    let mut files = Folders::default().folder(dir, &[]);

    let loader = new_loader();
    let untranslated: LanguageIdentifier = "fr".parse().expect("valid language id");
    Language::read(&mut files, dir, &untranslated.to_string())
        .and_then(|language| language.load_into(&loader))
        .expect("locale dir loads");

    assert_eq!(
        loader.get("startup-message"),
        "Verbatim is starting.",
        "embedded English serves messages the requested language lacks"
    );
}

/// Core and the phrases name a synthesizer by the message its id has.
#[test]
fn each_synthesizer_s_message_is_there() {
    for id in verbatim_model::synth::ids::ALL {
        let named = verbatim_model::synth::ids::message(id).and_then(message);
        assert!(named.is_some_and(|name| name != id), "{id}");
    }
    assert_eq!(verbatim_model::synth::ids::message("gone"), None);
}

/// The English source of every message, for tests that enumerate ids.
const ENGLISH_FTL: &str = include_str!("../i18n/en/verbatim.ftl");

/// Message ids parsed from the embedded English resources. Assumes the
/// single-line message convention documented at the top of the file.
fn english_message_ids() -> Vec<&'static str> {
    ENGLISH_FTL
        .lines()
        .filter(|line| line.starts_with(|c: char| c.is_ascii_alphanumeric()) && line.contains('='))
        .filter_map(|line| line.split_once('=').map(|(id, _)| id.trim()))
        .collect()
}

/// The pseudo-locale test: every message resolves through a generated
/// pseudo-locale, proving no string bypasses the loader and every id is
/// translatable. Each resolves to exactly its English text, as the embedded
/// English resolves it, inside the pseudo-locale's brackets: no argument is
/// dropped, no isolation mark added, and no message takes another's text.
#[test]
fn pseudo_locale_covers_every_message() {
    let ids = english_message_ids();
    assert_eq!(ids.first(), Some(&"startup-message"), "the ids are read");

    // Generate the pseudo-locale: every message value wrapped in
    // distinctive brackets.
    let pseudo: String = ENGLISH_FTL
        .lines()
        .map(|line| {
            let is_message =
                line.starts_with(|c: char| c.is_ascii_alphanumeric()) && line.contains('=');
            if is_message {
                let (id, value) = line.split_once('=').expect("message line has =");
                format!("{id}= [!! {} !!]\n", value.trim())
            } else {
                format!("{line}\n")
            }
        })
        .collect();

    let dir = Path::new("locale");
    let mut files = Folders::one_language(dir, "en-XA", &pseudo);

    let loader = new_loader();
    let pseudo_locale: LanguageIdentifier = "en-XA".parse().expect("valid language id");
    Language::read(&mut files, dir, &pseudo_locale.to_string())
        .and_then(|language| language.load_into(&loader))
        .expect("pseudo locale loads");

    let english = new_loader();
    for id in ids {
        assert_eq!(
            loader.get(id),
            format!("[!! {} !!]", english.get(id)),
            "message {id} resolves through the pseudo-locale"
        );
    }
}

/// The box shown when the settings file fails to load is worded as
/// NVDA's, as a capture of NVDA speaking it shows: its title, then its
/// text, line breaks not being speech.
#[test]
fn the_configuration_error_box_is_nvdas() {
    let capture = include_str!("../tests/captures/configuration-file-error.txt");
    let spoken = capture.replace("\\n", " ");
    let title = crate::t!("config-error-title");
    let text = crate::t!("config-error-text");
    assert!(
        spoken.contains(&format!("'{title}', 'dialog', '{text}'")),
        "{spoken}"
    );
}

#[test]
fn an_unknown_id_is_none() {
    assert_eq!(message("setting-voice").as_deref(), Some("&Voice"));
    assert_eq!(message("setting-no-such-thing"), None);
}

#[test]
fn the_clipboard_confirmation_is_nvdas() {
    assert_eq!(
        messages::clipboard_copied(loader(), "Name Ann"),
        "Copied to clipboard: Name Ann"
    );
    assert_eq!(
        messages::clipboard_copied(loader(), &"x".repeat(1500)),
        "Copied to clipboard: 1500 characters"
    );
    assert_eq!(crate::t!("clipboard-copy-failed"), "Unable to copy");
}

/// The caret and cursor roles are named as NVDA names them
/// (`controlTypes/role.py` 408 and 414).
#[test]
fn caret_and_cursor_are_named_as_nvda_names_them() {
    assert_eq!(role_name(loader(), verbatim_model::Role::Caret), "caret");
    assert_eq!(role_name(loader(), verbatim_model::Role::Cursor), "cursor");
}

#[test]
fn role_and_state_names_resolve() {
    assert_eq!(role_name(loader(), verbatim_model::Role::Slider), "slider");
    assert_eq!(role_name(loader(), verbatim_model::Role::Tree), "tree view");
    assert_eq!(
        role_name(loader(), verbatim_model::Role::TreeItem),
        "tree view item"
    );
    assert_eq!(
        role_name(loader(), verbatim_model::Role::ToggleButton),
        "toggle button"
    );
    assert_eq!(
        state_name(loader(), verbatim_model::State::Checked).as_deref(),
        Some("checked")
    );
    assert_eq!(
        negated_state_name(loader(), verbatim_model::State::Checked).as_deref(),
        Some("not checked")
    );
    assert_eq!(
        state_name(loader(), verbatim_model::State::Pressed).as_deref(),
        Some("pressed")
    );
    assert_eq!(
        negated_state_name(loader(), verbatim_model::State::Pressed).as_deref(),
        Some("not pressed")
    );
    assert_eq!(state_name(loader(), verbatim_model::State::Focusable), None);
    assert_eq!(
        state_name(loader(), verbatim_model::State::Focused).as_deref(),
        Some("focused")
    );
    assert_eq!(
        crate::t!("settings-title-with-category", category = "Speech"),
        "Verbatim Settings: Speech",
        "no bidi isolation marks: the loader disables Fluent's argument \
             isolation because this output is primarily spoken (see new_loader)"
    );
}

#[test]
fn every_indication_and_category_has_a_name() {
    use verbatim_config::{Indication, IndicationCategory, Presentation};
    use verbatim_model::{Role, State};
    // A role or state is named as it is spoken, never by the id it would
    // fall back to; every other indication has a name of its own.
    let own_names = [
        (Indication::Description, "description"),
        (Indication::Shortcut, "shortcut key"),
        (Indication::Position, "position"),
        (Indication::Level, "level"),
        (Indication::CellCoordinates, "cell coordinates"),
        (Indication::SpellingError, "spelling error"),
        (Indication::GrammarError, "grammar error"),
        (Indication::FontName, "font name"),
        (Indication::FontSize, "font size"),
        (Indication::Color, "color"),
        (Indication::BackgroundColor, "background color"),
        (Indication::FontAttributes, "font attributes"),
        (Indication::Strikethrough, "strikethrough"),
        (Indication::UnderlineStyle, "underline style"),
        (Indication::BulletStyle, "bullet style"),
        (Indication::Link, "link in text"),
        (Indication::Capital, "capital letter"),
        (Indication::Blank, "blank"),
        (Indication::SkippedLines, "skipped lines"),
        (Indication::AppNotResponding, "application not responding"),
        (Indication::Start, "start"),
        (Indication::Exit, "exit"),
        (Indication::Error, "error"),
        (Indication::BrowseMode, "browse mode"),
        (Indication::FocusMode, "focus mode"),
        (Indication::SuggestionsOpened, "suggestions opened"),
        (Indication::SuggestionsClosed, "suggestions closed"),
        (Indication::Progress, "progress bar"),
    ];
    let mut named_own = Vec::new();
    for indication in Indication::catalogue() {
        let expected = match indication {
            Indication::Role(role) => role_name(loader(), role),
            Indication::State(state) => state_name(loader(), state).expect("a spoken state"),
            Indication::NegatedState(state) => {
                negated_state_name(loader(), state).expect("a negated state")
            }
            other @ (Indication::Description
            | Indication::Shortcut
            | Indication::Position
            | Indication::Level
            | Indication::CellCoordinates
            | Indication::SpellingError
            | Indication::GrammarError
            | Indication::FontName
            | Indication::FontSize
            | Indication::Color
            | Indication::BackgroundColor
            | Indication::FontAttributes
            | Indication::Strikethrough
            | Indication::UnderlineStyle
            | Indication::BulletStyle
            | Indication::Link
            | Indication::Capital
            | Indication::Blank
            | Indication::SkippedLines
            | Indication::AppNotResponding
            | Indication::Start
            | Indication::Exit
            | Indication::Error
            | Indication::BrowseMode
            | Indication::FocusMode
            | Indication::SuggestionsOpened
            | Indication::SuggestionsClosed
            | Indication::Progress) => {
                named_own.push(other);
                own_names
                    .iter()
                    .find(|(own, _)| *own == other)
                    .unwrap_or_else(|| panic!("{other} has a name in this test"))
                    .1
                    .to_owned()
            }
        };
        assert_eq!(indication_name(indication), expected, "{indication}");
    }
    assert_eq!(
        named_own,
        own_names.map(|(indication, _)| indication),
        "each of the catalogue's own indications once"
    );
    let categories: Vec<String> = IndicationCategory::ALL
        .into_iter()
        .map(indication_category_name)
        .collect();
    assert_eq!(
        categories,
        [
            "Roles",
            "States",
            "Properties",
            "Text formatting",
            "Structure",
            "Events"
        ]
    );
    assert_eq!(
        presentation_name(Presentation::SpeechAndSound),
        "speech and sound"
    );
    assert_eq!(indication_name(Indication::Role(Role::Link)), "link");
    assert_eq!(
        indication_name(Indication::NegatedState(State::Checked)),
        "not checked"
    );
}

#[test]
fn theme_words_are_worded() {
    use verbatim_model::{Earcon, TextFormat};
    assert_eq!(
        format_text(loader(), &TextFormat::SpellingError),
        "spelling error"
    );
    assert_eq!(
        format_text(loader(), &TextFormat::NotSpellingError),
        "out of spelling error"
    );
    assert_eq!(format_text(loader(), &TextFormat::NotBold), "no bold");
    assert_eq!(format_text(loader(), &TextFormat::Underline), "underlined");
    assert_eq!(earcon_text(loader(), Earcon::Progress(40)), "40 percent");
}

#[test]
fn every_new_format_is_worded() {
    use verbatim_model::{BulletStyle, LineStyle, TextFormat};
    let grey = || "light grey".to_owned();
    let worded = [
        (TextFormat::BackgroundColor(grey()), "light grey background"),
        (TextFormat::OnBackgroundColor(grey()), "on light grey"),
        (
            TextFormat::Strikethrough(LineStyle::Single),
            "strikethrough",
        ),
        (TextFormat::Strikethrough(LineStyle::Wavy), "strikethrough"),
        (
            TextFormat::Strikethrough(LineStyle::Double),
            "double strikethrough",
        ),
        (
            TextFormat::Strikethrough(LineStyle::None),
            "no strikethrough",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::None),
            "not underlined",
        ),
        (TextFormat::UnderlineStyle(LineStyle::Single), "underlined"),
        (TextFormat::UnderlineStyle(LineStyle::Other), "underlined"),
        (
            TextFormat::UnderlineStyle(LineStyle::WordsOnly),
            "words only underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::Double),
            "double underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::Dotted),
            "dotted underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::Dashed),
            "dash underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::DotDash),
            "dot dash underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::DotDotDash),
            "dot dot dash underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::Wavy),
            "wave underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::Thick),
            "thick underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::DoubleWavy),
            "wave double underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::ThickWavy),
            "wave heavy underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::LongDash),
            "dashed long underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::ThickDashed),
            "dashed heavy underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::ThickDotDash),
            "dot dash heavy underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::ThickDotDotDash),
            "dot dot dash heavy underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::ThickDotted),
            "dotted heavy underline",
        ),
        (
            TextFormat::UnderlineStyle(LineStyle::ThickLongDash),
            "dashed long heavy underline",
        ),
        (TextFormat::Bullet(BulletStyle::FilledRound), "bullet"),
        (TextFormat::Bullet(BulletStyle::Other), "bullet"),
        (TextFormat::Bullet(BulletStyle::HollowRound), "white bullet"),
        (
            TextFormat::Bullet(BulletStyle::FilledSquare),
            "black square",
        ),
        (
            TextFormat::Bullet(BulletStyle::HollowSquare),
            "white square",
        ),
        (TextFormat::Bullet(BulletStyle::Dash), "dash"),
        (TextFormat::Link, "link"),
        (TextFormat::NotLink, "out of link"),
    ];
    for (format, words) in worded {
        assert_eq!(format_text(loader(), &format), words, "{format:?}");
    }
}

/// The words of what the reducer says of what the shell learns, the
/// same as the shell spoke them before.
#[test]
fn shell_phrases_are_worded() {
    use verbatim_model::{LockKey, Message, Phrase};
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::LockKeyState {
                key: LockKey::CapsLock,
                on: true
            }
        ),
        "caps lock on"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::LockKeyState {
                key: LockKey::ScrollLock,
                on: false
            }
        ),
        "scroll lock off"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::LockKeyState {
                key: LockKey::NumLock,
                on: true
            }
        ),
        "num lock on"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::CopiedToClipboard("Name".to_owned())),
        "Copied to clipboard: Name"
    );
    assert_eq!(
        message_text(loader(), Message::UnableToCopy),
        "Unable to copy"
    );
    assert_eq!(
        message_text(loader(), Message::CaretMovesReview),
        "caret moves review cursor on"
    );
    assert_eq!(
        message_text(loader(), Message::CaretDoesNotMoveReview),
        "caret moves review cursor off"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::ShellItemGone("Clock".to_owned())),
        "Clock is no longer there"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::ShellItemUnclickable("Clock".to_owned())),
        "Clock cannot be clicked"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::ShellItemClickFailed("Clock".to_owned())),
        "Could not click Clock, try again"
    );
    for (chosen, used, said) in [
        (
            "onecore",
            "espeak",
            "Windows OneCore voices could not be started. Using eSpeak NG.",
        ),
        (
            "espeak",
            "onecore",
            "eSpeak NG could not be started. Using Windows OneCore voices.",
        ),
        // One Verbatim has not is said as written.
        (
            "absent",
            "espeak",
            "absent could not be started. Using eSpeak NG.",
        ),
    ] {
        let (chosen, used) = (SynthId::new(chosen), SynthId::new(used));
        assert_eq!(
            phrase_text(loader(), &Phrase::SynthesizerNotStarted { chosen, used }),
            said
        );
    }
}

/// NVDA's words: `"%s %s"` of the setting's name in the ring and its value
/// (`globalCommands.py` 518 to 619).
#[test]
fn the_settings_rings_words_are_nvdas() {
    use verbatim_model::synth::SettingId;
    use verbatim_model::{Message, Phrase, ShownValue};
    for (id, value, said) in [
        ("rate", ShownValue::Number(55), "Rate 55"),
        ("pitch", ShownValue::Number(0), "Pitch 0"),
        ("inflection", ShownValue::Number(80), "Inflection 80"),
        ("volume", ShownValue::Number(100), "Volume 100"),
        (
            "voice",
            ShownValue::Named("English (America)".to_owned()),
            "Voice English (America)",
        ),
        (
            "variant",
            ShownValue::Named("Max".to_owned()),
            "Variant Max",
        ),
        ("rate-boost", ShownValue::Switch(true), "Rate boost on"),
        ("rate-boost", ShownValue::Switch(false), "Rate boost off"),
        // One Verbatim has no name for is said as written.
        ("breath", ShownValue::Number(5), "breath 5"),
    ] {
        let id = SettingId::new(id);
        let phrase = Phrase::SynthSetting { id, value };
        assert_eq!(phrase_text(loader(), &phrase), said);
    }
    assert_eq!(message_text(loader(), Message::NoSettings), "No settings");
    for (message, said) in [
        (
            Message::DelayedCharacterDescriptionsOn,
            "delayed character descriptions on",
        ),
        (
            Message::DelayedCharacterDescriptionsOff,
            "delayed character descriptions off",
        ),
    ] {
        assert_eq!(message_text(loader(), message), said);
    }
}

#[test]
fn theme_phrases_are_worded() {
    use verbatim_config::{Indication, ThemeProblem};
    use verbatim_model::Phrase;
    assert_eq!(
        phrase_text(loader(), &Phrase::SkippedLines(1)),
        "skipped 1 line"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::SkippedLines(120)),
        "skipped 120 lines"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::SkippedUncountedLines),
        "skipped lines"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::SkippedMoreThanLines(9001)),
        "skipped more than 9001 lines"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::SkippedMoreThanLines(1)),
        "skipped more than 1 line"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::TableCounts {
                rows: 3,
                columns: 2
            }
        ),
        "with 3 rows and 2 columns"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::TableCounts {
                rows: 1,
                columns: 0
            }
        ),
        "with 1 row"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::TableCounts {
                rows: 0,
                columns: 4
            }
        ),
        "with 4 columns"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::SkippedAboutLines(1941)),
        "skipped about 1941 lines"
    );
    assert_eq!(phrase_text(loader(), &Phrase::Items(1)), "1 item");
    assert_eq!(phrase_text(loader(), &Phrase::Items(0)), "0 items");
    assert_eq!(phrase_text(loader(), &Phrase::Items(52)), "52 items");
    assert_eq!(
        message_text(loader(), verbatim_model::Message::ReportNewOutputOff),
        "report new output off"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::TerminalLineCut),
        "line cut"
    );
    assert_eq!(
        theme_problem_text(&ThemeProblem::MissingSound {
            indication: Indication::SpellingError,
            file: "x.wav".to_owned()
        }),
        "spelling error: the sound x.wav is missing"
    );
}

#[test]
fn the_character_table_names_symbols_and_not_letters() {
    assert_eq!(
        character_name(loader(), ",", None).as_deref(),
        Some("comma")
    );
    assert_eq!(
        character_name(loader(), " ", None).as_deref(),
        Some("space")
    );
    assert_eq!(
        character_name(loader(), "\u{207B}", None).as_deref(),
        Some("superscript minus")
    );
    assert_eq!(
        character_name(loader(), "\u{215C}", None).as_deref(),
        Some("three eighths")
    );
    assert_eq!(
        character_name(loader(), "\u{200E}", None).as_deref(),
        Some("left to right mark")
    );
    assert_eq!(
        character_name(loader(), "\u{2068}", None).as_deref(),
        Some("first strong isolate")
    );
    assert_eq!(
        character_name(loader(), "\u{3000}", None).as_deref(),
        Some("ideographic space")
    );
    assert_eq!(character_name(loader(), "a", None), None);
    assert_eq!(character_name(loader(), "ab", None), None);
    // A language with no table of its own falls back to English.
    assert_eq!(
        character_name(loader(), ".", Some("fr")).as_deref(),
        Some("dot")
    );
}

#[test]
fn character_descriptions_are_the_phonetic_alphabet() {
    assert_eq!(
        character_description(loader(), "a", None).as_deref(),
        Some("Alfa")
    );
    assert_eq!(
        character_description(loader(), "X", None).as_deref(),
        Some("Xray")
    );
    // Turkish casing: the small letter of I is the dotless ı, which the
    // table does not describe, and of the dotted İ is i.
    assert_eq!(
        character_description(loader(), "I", None).as_deref(),
        Some("India")
    );
    assert_eq!(character_description(loader(), "I", Some("tr-TR")), None);
    assert_eq!(
        character_description(loader(), "\u{130}", Some("tr")).as_deref(),
        Some("India")
    );
    assert_eq!(character_description(loader(), "\u{130}", None), None);
    assert_eq!(character_description(loader(), ",", None), None);
}

#[test]
fn selection_and_toggle_phrases_are_nvdas() {
    use verbatim_model::{Phrase, SelectionText, TypingEcho};
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::Selected(SelectionText::Text("hello".into()))
        ),
        "hello selected"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::Unselected(SelectionText::Character(",".into()))
        ),
        "comma unselected"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::Selected(SelectionText::Characters(600))),
        "600 characters selected"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::SelectedInstead(SelectionText::Text("hello".into()))
        ),
        "hello selected instead"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::Preselected(SelectionText::Text("hello".into()))
        ),
        "selected hello"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::Positioned { x: 10, y: 20 }),
        "Positioned at 10, 20"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::OffsetPositioned {
                offset: 42,
                length: 45,
                point: Some((608, 516)),
            }
        ),
        "93%, at 608, 516"
    );
    // A half rounds to even, and an empty text is taken as one unit.
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::OffsetPositioned {
                offset: 1,
                length: 8,
                point: None,
            }
        ),
        "12%"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::OffsetPositioned {
                offset: 0,
                length: 0,
                point: None,
            }
        ),
        "0%"
    );
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::SpeakTypedCharacters(TypingEcho::EditControls)
        ),
        "speak typed characters only in edit controls"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::NoStartMarker),
        "No start marker set"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::NoStatusBarInformation),
        "no status bar information"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::NoStatusLineFound),
        "No status line found"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::DialogRequiresResponse),
        "Action unavailable while a dialog requires a response"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::CannotSelect),
        "Can't select text, press twice to copy"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::SelectionRemoved),
        "selection removed"
    );
    assert_eq!(
        message_text(loader(), verbatim_model::Message::PressTwiceToCopy),
        "Press twice to copy or reset the start marker"
    );
    assert_eq!(
        role_name(loader(), verbatim_model::Role::Terminal),
        "terminal"
    );
    assert_eq!(
        role_name(loader(), verbatim_model::Role::IpAddress),
        "IP address"
    );
    assert_eq!(
        role_name(loader(), verbatim_model::Role::BusyIndicator),
        "busy indicator"
    );
    // NVDA's words where they are not the role's own name
    // (`controlTypes/role.py`).
    for (role, said) in [
        (verbatim_model::Role::Footnote, "foot note"),
        (verbatim_model::Role::DateEditor, "date edit"),
        (verbatim_model::Role::InternalFrame, "frame"),
        (verbatim_model::Role::InsertedContent, "inserted"),
        (verbatim_model::Role::MarkedContent, "highlighted"),
    ] {
        assert_eq!(role_name(loader(), role), said);
    }
}

#[test]
fn object_detail_phrases_resolve_without_isolation_marks() {
    assert_eq!(position_in_set(loader(), 2, 5), "2 of 5");
    assert_eq!(level(loader(), 3), "level 3");
}
