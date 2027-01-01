//! How a character is said, and a capital told of. The cases named after
//! NVDA's are ported from `nvda/tests/unit/test_speech.py`:
//! `Test_getSpellingSpeechAddCharMode` (36 to 129) and
//! `Test_getSpellingCharAddCapNotification` (131 to 262).
//! Copyright (C) 2021-2024 NV Access Limited, Cyrille Bougot, Leonard de Ruijter.

use verbatim_model::{Phrase, SelectionText, SpeechMark};
use verbatim_settings::{PitchChange, SpellingConfig};

use super::*;

/// A capital's pitch changed by `pitch`, with "cap" said or not.
fn told(pitch: i64, say_cap: bool) -> SpellingConfig {
    SpellingConfig {
        capital_pitch_change: PitchChange::new(pitch),
        say_cap_for_capitals: say_cap,
        ..SpellingConfig::default()
    }
}

/// The same, with no spelling mode.
fn as_text(spelling: SpellingConfig) -> SpellingConfig {
    SpellingConfig {
        use_spelling_functionality: false,
        ..spelling
    }
}

/// Rendered with characters said as `spelling` says.
fn spelt(spelling: SpellingConfig) -> Rendering {
    Rendering {
        spelling,
        ..Rendering::fixture()
    }
}

fn character(text: &str) -> SegmentContent {
    SegmentContent::Character(text.to_owned())
}

/// The [`shape`] of what `renderer` makes of `contents`.
fn said(
    renderer: &Renderer,
    spelling: SpellingConfig,
    contents: impl IntoIterator<Item = SegmentContent>,
) -> Vec<String> {
    let segments = contents.into_iter().map(UtteranceSegment::new).collect();
    let utterance = utterance_of(segments);
    shape(&renderer.flatten(&utterance, UtteranceId(1), spelt(spelling)))
}

/// The capital A, told of as `spelling` says.
fn capital_a(spelling: SpellingConfig) -> Vec<String> {
    said(&plain(), spelling, [character("A")])
}

/// The built-in theme but for its capital indication.
fn capitals_by(setting: IndicationSetting) -> Renderer {
    let mut theme = Theme::builtin_default();
    theme.indications.insert(Indication::Capital, setting);
    presenter_of(theme)
}

/// `test_noNotifications`, `test_pitchNotifications`, `test_capNotifications`
/// and `test_allNotifications`, with "cap" at the changed pitch, and a change
/// that lowers the pitch.
#[test]
fn a_capital_s_pitch_is_changed_by_the_amount_and_cap_is_said_within_it() {
    assert_eq!(capital_a(told(0, false)), ["character A"]);
    assert_eq!(
        capital_a(told(30, false)),
        ["Pitch(30)", "character A", "Pitch(0)"]
    );
    assert_eq!(
        capital_a(told(-20, false)),
        ["Pitch(-20)", "character A", "Pitch(0)"]
    );
    assert_eq!(capital_a(told(0, true)), ["cap ", "character A"]);
    assert_eq!(
        capital_a(told(30, true)),
        ["Pitch(30)", "cap ", "character A", "Pitch(0)"]
    );
    assert_eq!(
        said(&plain(), told(30, true), [character("a")]),
        ["character a"]
    );
}

/// `test_beepNotifications`: the theme's sound is NVDA's beep. It comes alone,
/// or with what speech tells.
#[test]
fn a_theme_says_whether_a_capital_is_told_of_by_a_sound_by_speech_or_by_neither() {
    let sound = "sound: capital";
    for (report, says) in [
        (Presentation::Sound, vec![sound, "character A"]),
        (
            Presentation::SpeechAndSound,
            vec![sound, "Pitch(30)", "cap ", "character A", "Pitch(0)"],
        ),
        (Presentation::Off, vec!["character A"]),
    ] {
        let renderer = capitals_by(setting(report, Some("capital.wav")));
        assert_eq!(said(&renderer, told(30, true), [character("A")]), says);
    }
}

/// A theme's own words for a capital are said in place of "cap", and whether or
/// not that is said.
#[test]
fn a_theme_s_words_for_a_capital_are_said_in_place_of_cap() {
    let renderer = capitals_by(IndicationSetting {
        report: Presentation::Speech,
        words: Some("big".to_owned()),
        ..IndicationSetting::default()
    });
    for say_cap in [true, false] {
        assert_eq!(
            said(&renderer, told(30, say_cap), [character("A")]),
            ["Pitch(30)", "big ", "character A", "Pitch(0)"]
        );
    }
}

/// `test_symbolNamesAtStartAndEnd` and `test_manySymbolNamesInARow`: a character is one to the synthesizer, and a
/// symbol's name is not. The space that parts them is in the text.
#[test]
fn a_character_is_one_to_the_synthesizer_and_a_symbol_s_name_is_text() {
    let line = |text: &str| -> Vec<_> {
        text.chars()
            .map(|one| character(&one.to_string()))
            .collect()
    };
    let spelling = SpellingConfig::default();
    assert_eq!(
        said(&plain(), spelling, line(",ho,")),
        ["comma ", "character h", " ", "character o", " comma"]
    );
    assert_eq!(
        said(&plain(), spelling, line("a,,b")),
        ["character a", " comma comma ", "character b"]
    );
}

/// Only a letter or a digit is a character item. The rest are text: an emoji
/// would be said by the first word of its name alone.
#[test]
fn only_a_letter_or_a_digit_is_a_character_to_the_synthesizer() {
    let spelling = SpellingConfig::default();
    for one in ['a', '7', '٣', 'ª', '中', '한'] {
        let item = [format!("character {one}")];
        assert_eq!(
            said(&plain(), spelling, [character(&one.to_string())]),
            item
        );
        let key = SegmentContent::ShortcutKey(one);
        assert_eq!(said(&plain(), spelling, [key]), item);
    }
    for one in ['😀', '❤', '👍', '①', '『', '\u{301}', '\u{200D}'] {
        let text = [one.to_string()];
        assert_eq!(
            said(&plain(), spelling, [character(&one.to_string())]),
            text
        );
        let key = SegmentContent::ShortcutKey(one);
        assert_eq!(said(&plain(), spelling, [key]), text);
    }
    assert_eq!(
        said(&plain(), spelling, [character("²")]),
        ["superscript 2"]
    );
}

/// `useSpellingFunctionality` off: every character is text, as it was said.
#[test]
fn without_the_spelling_functionality_a_character_is_text() {
    let spelling = as_text(told(30, true));
    assert_eq!(
        said(&plain(), spelling, [character("A")]),
        ["Pitch(30)", "cap A", "Pitch(0)"]
    );
    assert_eq!(
        said(&plain(), spelling, [character(","), character("x")]),
        ["comma x"]
    );
}

/// A character selected is told of as a capital, and is text (`useCharMode`,
/// `nvda/source/speech/speech.py` 1390 to 1412). The message's own words are not
/// raised with it, and any other character is named.
#[test]
fn a_selected_character_is_text_and_a_capital_among_them_is_told_of() {
    let says = |phrase, spelling| said(&plain(), spelling, [SegmentContent::Phrase(phrase)]);
    let character = |text: &str| SelectionText::Character(text.to_owned());
    for (phrase, after) in [
        (Phrase::Selected(character("A")), "selected"),
        (Phrase::Unselected(character("A")), "unselected"),
        (Phrase::SelectedInstead(character("A")), "selected instead"),
    ] {
        assert_eq!(
            says(phrase, told(30, true)),
            ["Pitch(30)", "cap A", "Pitch(0)", after]
        );
    }
    let unraised = says(Phrase::Selected(character("A")), told(0, false));
    assert_eq!(unraised, ["A selected"]);
    for (text, words) in [
        (character(" "), "space selected"),
        (character("a"), "a selected"),
        (SelectionText::Text("A".to_owned()), "A selected"),
    ] {
        assert_eq!(says(Phrase::Selected(text), told(30, true)), [words]);
    }
}

/// A shortcut's key is a character to the synthesizer, and its capital is told
/// of by nothing.
#[test]
fn a_shortcut_s_key_is_a_character_and_never_told_of_as_a_capital() {
    let shortcut = |key| {
        [
            SegmentContent::Shortcut("Alt+".to_owned()),
            SegmentContent::ShortcutKey(key),
            SegmentContent::Shortcut("  Ctrl+".to_owned()),
            SegmentContent::ShortcutKey(','),
        ]
    };
    let renderer = capitals_by(setting(Presentation::SpeechAndSound, Some("capital.wav")));
    assert_eq!(
        said(&renderer, told(30, true), shortcut('F')),
        ["Alt+ ", "character F", "  Ctrl+ comma"]
    );
    assert_eq!(
        said(&renderer, as_text(told(30, true)), shortcut('F')),
        ["Alt+ F   Ctrl+ comma"]
    );
}

/// Text that ends in a space, as a ribbon's shortcut has it, gets no second one
/// before a key.
#[test]
fn one_space_parts_a_character_from_the_text_beside_it() {
    let shortcut = [
        SegmentContent::Shortcut("Alt, ".to_owned()),
        SegmentContent::ShortcutKey('F'),
        SegmentContent::Shortcut(", ".to_owned()),
        SegmentContent::ShortcutKey('L'),
    ];
    assert_eq!(
        said(&plain(), SpellingConfig::default(), shortcut),
        ["Alt, ", "character F", " , ", "character L"]
    );
}

/// Whether a character is an item of its own or text, the same words are
/// reported, a mark and a pitch change beside them or not.
#[test]
fn the_words_reported_are_the_same_with_and_without_a_character_s_item() {
    let segments = [
        UtteranceSegment::new(SegmentContent::Text("one".to_owned())),
        UtteranceSegment::new(character("a")),
        UtteranceSegment::new(character("B")),
        UtteranceSegment::new(character(",")),
        UtteranceSegment::new(SpeechMark(1)),
        UtteranceSegment::new(character("c")),
        UtteranceSegment::new(SegmentContent::Text("two".to_owned())),
        UtteranceSegment::new(SegmentContent::ShortcutKey('F')),
    ];
    let utterance = utterance_of(segments.into());
    let spelling = told(30, true);
    let text = |spelling| {
        let sequence = plain().flatten(&utterance, UtteranceId(1), spelt(spelling));
        assert!(sequence.has_text());
        sequence.text()
    };
    assert_eq!(text(spelling), "one a cap B comma c two F");
    assert_eq!(text(as_text(spelling)), text(spelling));
}

fn described(text: &str) -> SegmentContent {
    SegmentContent::DelayedDescription(text.to_owned())
}

/// `getSingleCharDescription` (`nvda/source/speech/speech.py` 558 to 594): a
/// pause and the description, a capital's at the letter's changed pitch with no
/// "cap" and no sound, and nothing where there is no description.
#[test]
fn a_delayed_description_is_a_pause_and_the_description_or_nothing() {
    let says = |spelling, text| said(&plain(), spelling, [described(text)]);
    assert_eq!(says(told(30, true), "b"), ["break 1000", "Bravo"]);
    assert_eq!(
        says(told(30, true), "B"),
        ["break 1000", "Pitch(30)", "Bravo", "Pitch(0)"]
    );
    assert_eq!(says(told(0, true), "B"), ["break 1000", "Bravo"]);
    for none in [",", " ", "\u{e9}", "\u{c9}", "5", "\u{1f600}"] {
        assert_eq!(says(told(30, true), none), [""; 0], "{none:?}");
    }
    let by_sound = capitals_by(setting(Presentation::Sound, Some("ding.wav")));
    assert_eq!(
        said(&by_sound, told(30, false), [described("B")]),
        ["break 1000", "Bravo"]
    );
}

/// A character with no description has no utterance for one, and one with a
/// description, or anything else said, has its own.
#[test]
fn a_description_there_is_none_of_is_not_handed_on() {
    let hands = |content| {
        plain()
            .say(
                verbatim_model::CallerUtteranceId::FIRST,
                vec![UtteranceSegment::new(content)],
                Rendering::fixture(),
                (
                    verbatim_model::KeySeq::new(1),
                    utterance_of(vec![]).trace_id,
                ),
            )
            .is_some()
    };
    assert!(hands(described("b")));
    assert!(!hands(described(",")));
    assert!(hands(character(",")));
    assert!(hands(SegmentContent::Text(String::new())));
}

/// A character described, as when it is asked for twice, is said by its
/// description, a capital's told of as the letter is, and as itself where it
/// has none.
#[test]
fn a_character_s_description_is_said_as_the_character_is() {
    let says = |text: &str| {
        let content = SegmentContent::CharacterDescription(text.to_owned());
        said(&plain(), told(30, true), [content])
    };
    assert_eq!(says("b"), ["Bravo"]);
    assert_eq!(says("B"), ["Pitch(30)", "cap Bravo", "Pitch(0)"]);
    assert_eq!(says("5"), ["character 5"]);
}
