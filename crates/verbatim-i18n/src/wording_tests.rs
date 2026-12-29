//! The English wording of the messages, formats and sounds, each against its
//! line of `i18n/en/verbatim.ftl`.

use verbatim_model::{Earcon, Landmark, Message, Phrase, State, TextFormat, TypingEcho};

use crate::{
    earcon_text, format_text, loader, message_text, phrase_text, state_name, typing_echo_name,
};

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

/// The macro that words a row checks a text's variables only where the row has values, so
/// a variable in the text of a row with none would be said as it is written.
#[test]
fn a_row_with_no_values_has_a_text_with_no_variables() {
    macro_rules! rows {
        ($(
            $(#[$doc:meta])*
            $row:ident
            $(($($value:ident: $of:ty),+))?
            $({$($(#[$field_doc:meta])* $field:ident: $field_of:ty,)+})?
            $text:literal,
        )+) => {
            [$((
                $text,
                &[$($(stringify!($value),)+)? $($(stringify!($field),)+)?] as &[&str],
            ),)+]
        };
    }
    let phrases = verbatim_model::worded_phrases!(rows);
    let messages = verbatim_model::fixed_messages!(rows);
    for (text, values) in phrases.into_iter().chain(messages) {
        let said = loader().get(text);
        assert!(!values.is_empty() || !said.contains("{$"), "{text}: {said}");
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
fn each_typing_echo_and_hidden_state_is_worded() {
    assert_eq!(typing_echo_name(loader(), TypingEcho::Off), "off");
    assert_eq!(
        typing_echo_name(loader(), TypingEcho::EditControls),
        "only in edit controls"
    );
    assert_eq!(typing_echo_name(loader(), TypingEcho::Always), "always");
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
