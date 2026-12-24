//! The English wording of the Theme and Terminal pages, the messages,
//! formats, sounds and theme problems, each against its line of
//! `i18n/en/verbatim.ftl`.

use verbatim_config::{Indication, Presentation, ThemeProblem};
use verbatim_model::{Earcon, Landmark, Message, Phrase, State, TextFormat, TypingEcho};

use crate::messages::{
    TerminalLabels, ThemeLabels, terminal_labels, theme_indication_summary, theme_labels,
    theme_preview_samples,
};
use crate::{
    earcon_text, format_text, loader, message_text, phrase_text, presentation_name, state_name,
    theme_default_description, theme_default_name, theme_problem_text, typing_echo_name,
};

#[test]
fn the_theme_pages_labels_are_its_english_lines() {
    let words = |text: &str| text.to_owned();
    assert_eq!(
        theme_labels(),
        ThemeLabels {
            theme: words("&Theme:"),
            description: words("&Description:"),
            sound_volume: words("Sound vol&ume:"),
            sounds_during_say_all: words("Play sounds during say a&ll"),
            speak_sounded: words("Also &speak indications that play a sound"),
            find: words("&Find:"),
            indications: words("&Indications:"),
            report_as: words("&Report as:"),
            sound: words("S&ound:"),
            words: words("&Words:"),
            voice: words("&Voice:"),
            preview: words("&Preview"),
            reset: words("R&eset"),
            new_theme: words("&New theme based on this..."),
            rename: words("Rena&me..."),
            import: words("Import..."),
            export: words("E&xport..."),
            remove: words("Remove"),
            sound_none: words("none"),
            sound_browse: words("Browse..."),
            voice_default: words("default"),
            problems: words("Problems:"),
            no_problems: words("No problems found."),
            new_title: words("New Theme"),
            rename_title: words("Rename Theme"),
            import_title: words("Import a Theme"),
            package_filter: words("Theme packages (*.zip)|*.zip"),
            sound_file_title: words("Add a Sound"),
            sound_file_filter: words("Sound files (*.wav)|*.wav"),
            remove_title: words("Remove Theme"),
            error_title: words("Theme"),
            save_failed: words("Failed to save theme"),
        }
    );
    assert_eq!(
        theme_preview_samples(),
        [
            "Sample",
            "a sample description",
            "Arial",
            "12 point",
            "dark red"
        ]
    );
    assert_eq!(theme_default_name(), "Default");
    assert_eq!(
        theme_default_description(),
        "Matches NVDA's speech and sounds."
    );
}

#[test]
fn an_indications_summary_says_whether_it_changed() {
    assert_eq!(
        theme_indication_summary("description", "speech", false),
        "description: speech"
    );
    assert_eq!(
        theme_indication_summary("description", "speech", true),
        "description: speech, changed"
    );
}

#[test]
fn the_terminal_pages_labels_are_its_english_lines() {
    assert_eq!(
        terminal_labels(),
        TerminalLabels {
            report_output: "Report &new output".to_owned(),
            full_lines: "&Lines spoken in full:".to_owned(),
            last_lines: "Last lines to s&peak:".to_owned(),
            speak_passwords: "Speak passwords typed in &terminals".to_owned(),
        }
    );
}

#[test]
fn each_navigation_and_review_message_is_worded() {
    let cases = [
        (Message::NoNextObject, "No next"),
        (Message::NoPreviousObject, "No previous"),
        (Message::NoContainingObject, "No containing object"),
        (Message::NoObjectsInside, "No objects inside"),
        (Message::Desktop, "Desktop"),
        (Message::Landmark(Landmark::Banner), "banner"),
        (Message::Landmark(Landmark::Complementary), "complementary"),
        (Message::Landmark(Landmark::ContentInfo), "content info"),
        (Message::Landmark(Landmark::Main), "main"),
        (Message::Landmark(Landmark::Navigation), "navigation"),
        (Message::Landmark(Landmark::Search), "search"),
        (Message::Landmark(Landmark::Form), "form"),
        (Message::Top, "Top"),
        (Message::Bottom, "Bottom"),
        (Message::Left, "Left"),
        (Message::Right, "Right"),
        (Message::MoveToFocus, "Move to focus"),
        (Message::NoNavigatorObject, "No navigator object"),
        (Message::NoFocus, "No focus"),
        (Message::Activate, "Activate"),
        (Message::NoAction, "No action"),
        (Message::Invoke, "invoke"),
        (Message::Space, "space"),
        (Message::StartMarked, "Start marked"),
        (Message::NotSupported, "Not supported in this document"),
        (Message::NoCaret, "No caret"),
        (Message::SecureDesktop, "Secure Desktop"),
        (Message::ReportNewOutputOn, "report new output on"),
    ];
    for (message, text) in cases {
        assert_eq!(message_text(loader(), message), text, "{message:?}");
    }
}

#[test]
fn a_count_of_one_is_singular() {
    assert_eq!(
        phrase_text(
            loader(),
            &Phrase::TableCounts {
                rows: 0,
                columns: 1
            }
        ),
        "with 1 column"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::SkippedAboutLines(1)),
        "skipped about 1 line"
    );
    assert_eq!(
        phrase_text(loader(), &Phrase::SpeakTypedWords(TypingEcho::Always)),
        "speak typed words always"
    );
}

#[test]
fn each_typing_echo_presentation_and_hidden_state_is_worded() {
    assert_eq!(typing_echo_name(loader(), TypingEcho::Off), "off");
    assert_eq!(
        typing_echo_name(loader(), TypingEcho::EditControls),
        "only in edit controls"
    );
    assert_eq!(typing_echo_name(loader(), TypingEcho::Always), "always");
    assert_eq!(presentation_name(Presentation::Off), "off");
    assert_eq!(presentation_name(Presentation::Speech), "speech");
    assert_eq!(presentation_name(Presentation::Sound), "sound");
    assert_eq!(
        state_name(loader(), State::Offscreen).as_deref(),
        Some("off screen")
    );
    assert_eq!(
        state_name(loader(), State::Invisible).as_deref(),
        Some("invisible")
    );
}

#[test]
fn each_format_and_sound_is_worded() {
    let formats = [
        (TextFormat::GrammarError, "grammar error"),
        (TextFormat::NotGrammarError, "out of grammar error"),
        (TextFormat::Bold, "bold"),
        (TextFormat::Italic, "italic"),
        (TextFormat::NotItalic, "no italic"),
        (TextFormat::NotUnderline, "not underlined"),
    ];
    for (format, text) in formats {
        assert_eq!(format_text(loader(), &format), text, "{format:?}");
    }
    let earcons = [
        (Earcon::AppNotResponding, "not responding"),
        (Earcon::Start, "Verbatim started"),
        (Earcon::Error, "error"),
        (Earcon::FocusMode, "focus mode"),
        (Earcon::SuggestionsOpened, "suggestions"),
        (Earcon::SuggestionsClosed, "suggestions closed"),
    ];
    for (earcon, text) in earcons {
        assert_eq!(earcon_text(loader(), earcon), text, "{earcon:?}");
    }
}

#[test]
fn each_theme_problem_names_its_indication_and_file() {
    let indication = Indication::Description;
    let file = || "click.wav".to_owned();
    let cases = [
        (
            ThemeProblem::UnknownIndication {
                id: "sparkle".to_owned(),
            },
            "Unknown indication sparkle",
        ),
        (
            ThemeProblem::SoundOnlyWithoutSound { indication },
            "description is reported by sound, but has no sound",
        ),
        (
            ThemeProblem::UnreadableSound {
                indication,
                file: file(),
                reason: "not PCM".to_owned(),
            },
            "description: the sound click.wav cannot be played: not PCM",
        ),
        (
            ThemeProblem::InvalidSoundName {
                indication,
                file: file(),
            },
            "description: click.wav is not a sound file name",
        ),
        (
            ThemeProblem::UnknownVoiceStyle {
                indication,
                style: "whisper".to_owned(),
            },
            "description: there is no voice style named whisper",
        ),
        (
            ThemeProblem::GainTooHigh {
                indication: Some(indication),
            },
            "description: the gain is above the most allowed",
        ),
        (
            ThemeProblem::GainTooHigh { indication: None },
            "The theme's gain is above the most allowed",
        ),
    ];
    for (problem, text) in cases {
        assert_eq!(theme_problem_text(&problem), text, "{problem:?}");
    }
}
