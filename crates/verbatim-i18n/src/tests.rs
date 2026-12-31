//! Every message is there and worded, as NVDA words it where it has one.

use std::path::Path;

use unic_langid::LanguageIdentifier;
use verbatim_model::Phrase;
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
        .and_then(|(language, _)| language.load_into(&loader))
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

/// How `phrase` is said in English.
fn said(phrase: &Phrase) -> String {
    phrase_text(loader(), phrase)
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
/// pseudo-locale, so every id is translatable. A string of the product that is not
/// in the file is not found here. Each resolves to exactly its English text, as the embedded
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
        .and_then(|(language, _)| language.load_into(&loader))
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
    let title = crate::t!("settings-file-failed-title");
    let text = crate::t!("settings-file-failed");
    let log = crate::t!("settings-file-failed-log");
    assert!(
        spoken.contains(&format!("'{title}', 'dialog', '{text} {log}'")),
        "{spoken}"
    );
}

#[test]
fn an_unknown_id_is_none() {
    assert_eq!(message("setting-voice").as_deref(), Some("&Voice"));
    assert_eq!(message("setting-no-such-thing"), None);
}

/// NVDA says a text of 1024 characters or more by its length, in characters, not bytes.
#[test]
fn the_clipboard_confirmation_is_nvdas() {
    let short = "é".repeat(1023);
    assert_eq!(
        messages::clipboard_copied(loader(), &short),
        format!("Copied to clipboard: {short}")
    );
    assert_eq!(
        messages::clipboard_copied(loader(), &"é".repeat(1024)),
        "Copied to clipboard: 1024 characters"
    );
}

/// The caret and cursor roles are named as NVDA names them
/// (`controlTypes/role.py` 408 and 414).
#[test]
fn caret_and_cursor_are_named_as_nvda_names_them() {
    assert_eq!(role_name(loader(), verbatim_model::Role::Caret), "caret");
    assert_eq!(role_name(loader(), verbatim_model::Role::Cursor), "cursor");
}

#[test]
fn a_state_is_named_with_its_absence_unless_it_is_never_said() {
    use verbatim_model::State;
    let named = |state| {
        let names = [
            state_name(loader(), state),
            negated_state_name(loader(), state),
        ];
        names.map(Option::unwrap_or_default)
    };
    assert_eq!(named(State::Checked), ["checked", "not checked"]);
    assert_eq!(named(State::Focusable), ["", ""]);
}

#[test]
fn format_and_sound_words_are_worded() {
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

/// A style with no words of its own shares another's.
#[test]
fn styles_that_share_words_are_worded_alike() {
    use verbatim_model::{BulletStyle, LineStyle, TextFormat};
    let (strikethrough, underline) = (TextFormat::Strikethrough, TextFormat::UnderlineStyle);
    for (format, words) in [
        (strikethrough(LineStyle::Single), "strikethrough"),
        (strikethrough(LineStyle::Wavy), "strikethrough"),
        (strikethrough(LineStyle::Double), "double strikethrough"),
        (strikethrough(LineStyle::None), "no strikethrough"),
        (underline(LineStyle::None), "not underlined"),
        (underline(LineStyle::Single), "underlined"),
        (underline(LineStyle::Other), "underlined"),
        (TextFormat::Bullet(BulletStyle::FilledRound), "bullet"),
        (TextFormat::Bullet(BulletStyle::Other), "bullet"),
    ] {
        assert_eq!(format_text(loader(), &format), words, "{format:?}");
    }
}

#[test]
fn a_lock_key_is_said_with_its_state() {
    use verbatim_model::LockKey;
    let state = |key, on| said(&Phrase::LockKeyState { key, on });
    assert_eq!(state(LockKey::CapsLock, true), "caps lock on");
    assert_eq!(state(LockKey::ScrollLock, false), "scroll lock off");
}

/// Both synthesizers are said by name, the one that failed first, and one Verbatim has
/// not as it is written.
#[test]
fn a_synthesizer_that_did_not_start_is_said_with_the_one_used() {
    for (chosen, used, words) in [
        (
            "onecore",
            "espeak",
            "Windows OneCore voices could not be started. Using eSpeak NG.",
        ),
        (
            "absent",
            "espeak",
            "absent could not be started. Using eSpeak NG.",
        ),
    ] {
        let (chosen, used) = (SynthId::new(chosen), SynthId::new(used));
        assert_eq!(said(&Phrase::SynthesizerNotStarted { chosen, used }), words);
    }
}

/// The words of `docs/design/extensions.md`, "Loading".
#[test]
fn a_built_in_module_that_failed_is_said_by_its_name() {
    let one = Phrase::BuiltInModuleFailed("Excel".to_owned());
    assert_eq!(
        phrase_text(loader(), &one),
        "Built-in module Excel failed to load"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::BuiltInModulesFailed),
        "Built-in modules failed to load"
    );
}

/// The words of `docs/design/extensions.md`, "Loading".
#[test]
fn a_reload_is_said_by_what_it_came_to() {
    let (module, reason) = ("Excel".to_owned(), "line 2: no such key".to_owned());
    for (phrase, words) in [
        (Phrase::RulesReloaded, "Reloaded"),
        (Phrase::ModuleReloaded(module.clone()), "Reloaded Excel"),
        (
            Phrase::ModuleReloadFailed {
                module,
                reason: reason.clone(),
            },
            "Reload of Excel failed: line 2: no such key",
        ),
        (
            Phrase::ReloadFailed(reason),
            "Reload failed: line 2: no such key",
        ),
    ] {
        assert_eq!(said(&phrase), words);
    }
}

/// NVDA's words: `"%s %s"` of the setting's name in the ring and its value
/// (`globalCommands.py` 518 to 619). A setting Verbatim has no name for is said as
/// written.
#[test]
fn the_settings_rings_words_are_nvdas() {
    use verbatim_model::ShownValue;
    use verbatim_model::synth::SettingId;
    for (id, value, words) in [
        ("rate", ShownValue::Number(55), "Rate 55"),
        (
            "voice",
            ShownValue::Named("English (America)".to_owned()),
            "Voice English (America)",
        ),
        ("rate-boost", ShownValue::Switch(true), "Rate boost on"),
        ("rate-boost", ShownValue::Switch(false), "Rate boost off"),
        ("breath", ShownValue::Number(5), "breath 5"),
    ] {
        let id = SettingId::new(id);
        assert_eq!(said(&Phrase::SynthSetting { id, value }), words);
    }
}

#[test]
fn count_phrases_are_worded() {
    let table = |rows, columns| Phrase::TableCounts { rows, columns };
    for (phrase, words) in [
        (Phrase::SkippedLines(1), "skipped 1 line"),
        (Phrase::SkippedLines(120), "skipped 120 lines"),
        (Phrase::SkippedMoreThanLines(1), "skipped more than 1 line"),
        (
            Phrase::SkippedMoreThanLines(9001),
            "skipped more than 9001 lines",
        ),
        (Phrase::SkippedAboutLines(1941), "skipped about 1941 lines"),
        (table(3, 2), "with 3 rows and 2 columns"),
        (table(1, 0), "with 1 row"),
        (table(0, 4), "with 4 columns"),
        (Phrase::Items(0), "0 items"),
        (Phrase::Items(1), "1 item"),
        (Phrase::Items(52), "52 items"),
    ] {
        assert_eq!(said(&phrase), words);
    }
}

/// The table is looked up by a character's code in four digits or more; a letter has no
/// name, nor have two characters, and a language with no table falls back to English.
#[test]
fn the_character_table_names_symbols_and_not_letters() {
    for (character, language, name) in [
        (",", None, Some("comma")),
        ("\u{207B}", None, Some("superscript minus")),
        ("a", None, None),
        ("ab", None, None),
        (".", Some("fr"), Some("dot")),
    ] {
        let found = character_name(loader(), character, language);
        assert_eq!(found.as_deref(), name, "{character:?}");
    }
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

/// A selection is said by its text, a lone character by its name, and a long one by its
/// length.
#[test]
fn selection_phrases_are_nvdas() {
    use verbatim_model::SelectionText;
    let text = || SelectionText::Text("hello".to_owned());
    let comma = SelectionText::Character(",".to_owned());
    let long = SelectionText::Characters(600);
    for (phrase, words) in [
        (Phrase::Selected(text()), "hello selected"),
        (Phrase::Unselected(comma), "comma unselected"),
        (Phrase::Selected(long), "600 characters selected"),
        (Phrase::SelectedInstead(text()), "hello selected instead"),
        (Phrase::Preselected(text()), "selected hello"),
    ] {
        assert_eq!(said(&phrase), words);
    }
}

/// A half rounds to even, and an empty text is taken as one unit.
#[test]
fn a_place_in_a_text_is_said_as_nvdas_percentage() {
    for (offset, length, point, words) in [
        (42, 45, Some((608, 516)), "93%, at 608, 516"),
        (1, 8, None, "12%"),
        (0, 0, None, "0%"),
    ] {
        let place = Phrase::OffsetPositioned {
            offset,
            length,
            point,
        };
        assert_eq!(said(&place), words);
    }
}

#[test]
fn object_detail_phrases_resolve_without_isolation_marks() {
    assert_eq!(position_in_set(loader(), 2, 5), "2 of 5");
    assert_eq!(level(loader(), 3), "level 3");
}
