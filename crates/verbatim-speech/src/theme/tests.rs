//! The theme's presenting of segments and events.

use std::num::{NonZeroU32, NonZeroU64};
use verbatim_audio::PcmFormat;
use verbatim_config::{SpellingConfig, Tone, VoiceStyle};
use verbatim_model::{
    BulletStyle, LineStyle, Message, Origin, Role, SegmentContent, SpeechPriority, State,
    TextFormat, TraceId, Utterance, UtteranceId, UtteranceSegment,
};

use super::*;
use crate::render::Renderer;

mod spelling;

/// Sounds as loud as their theme has them.
const FULL: SoundSettings = at(100);

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);
use crate::driver::{IndexMark, SpeechItem, SpeechSequence};

/// The WAV file at `path`, read with `std` as a test's fixture.
fn decode(path: &std::path::Path) -> Result<Sound, AudioError> {
    let file = std::fs::read(path).map_err(|error| AudioError::Stream(error.to_string()))?;
    Sound::from_wav(&file)
}

fn utterance_of(segments: Vec<UtteranceSegment>) -> Utterance {
    Utterance {
        trace_id: TRACE,
        priority: SpeechPriority::Queued,
        segments,
        source: None,
        say_all: false,
    }
}

/// Sounds at `volume`, which follow no voice.
const fn at(volume: i64) -> SoundSettings {
    SoundSettings {
        volume: SoundVolume::new(volume),
        follows_voice: false,
    }
}

/// The built-in default theme with no sound files: every indication
/// whose sound is a file is spoken.
fn without_sounds() -> ActiveTheme {
    ActiveTheme::new(
        Theme::builtin_default(),
        |_| None,
        ThemeOptions::default(),
        FULL,
    )
}

fn plain() -> Renderer {
    Renderer::new(without_sounds(), None)
}

/// A presenter of `theme`, with every sound file it names present as a
/// short WAV.
fn presenter_of(theme: Theme, options: ThemeOptions) -> Renderer {
    presenter_at(theme, options, FULL)
}

/// The same, with sounds as loud as `volume` says.
fn presenter_at(theme: Theme, options: ThemeOptions, volume: SoundSettings) -> Renderer {
    // A folder of its own for each presenter, removed once the theme
    // has decoded its sounds.
    let dir = verbatim_test_temp::TempFolder::new("speech-theme");
    let wav = dir.join("short.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&wav, spec).expect("create the WAV");
    writer.write_sample(1_000_i16).expect("write a sample");
    writer.finalize().expect("finish the WAV");
    let active = ActiveTheme::new(
        theme,
        |file| (file != "absent.wav").then(|| decode(&wav)),
        options,
        volume,
    );
    drop(dir);
    Renderer::new(active, None)
}

fn setting(report: Presentation, sound: Option<&str>) -> IndicationSetting {
    IndicationSetting {
        report,
        sound: sound.map(|file| SoundSource::File(file.to_owned())),
        ..IndicationSetting::default()
    }
}

/// The items of a sequence with each sound as its indication's id.
fn shape(sequence: &SpeechSequence) -> Vec<String> {
    sequence
        .items
        .iter()
        .map(|item| match item {
            SpeechItem::Text(text) => text.clone(),
            SpeechItem::Character(character) => format!("character {character}"),
            SpeechItem::Break { milliseconds } => format!("break {milliseconds}"),
            SpeechItem::Sound(cue) => format!("sound: {}", cue.indication),
            SpeechItem::Mark(mark) => format!("mark {}", mark.number()),
            SpeechItem::Pitch(pitch) => format!("pitch {pitch}"),
        })
        .collect()
}

#[test]
fn a_spelled_capital_is_raised_in_pitch_and_the_pitch_restored() {
    let utterance = utterance_of(vec![
        UtteranceSegment::text("a"),
        UtteranceSegment::new(SegmentContent::SpelledCapital("B".to_owned())),
        UtteranceSegment::text("c"),
    ]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(
        sequence.items,
        vec![
            SpeechItem::Text("a".to_owned()),
            SpeechItem::Pitch(30),
            SpeechItem::Character('B'),
            SpeechItem::Pitch(0),
            SpeechItem::Text("c".to_owned()),
        ]
    );
    assert_eq!(sequence.text(), "a B c");
}

#[test]
fn characters_are_spoken_by_name_description_or_raised_pitch() {
    use verbatim_model::SpeechMark;
    let utterance = utterance_of(vec![
        UtteranceSegment::new(SegmentContent::Character(",".to_owned())),
        UtteranceSegment::new(SegmentContent::Character("x".to_owned())),
        UtteranceSegment::new(SegmentContent::Mark(SpeechMark(4))),
        UtteranceSegment::new(SegmentContent::CharacterDescription("b".to_owned())),
        UtteranceSegment::new(SegmentContent::Character("Q".to_owned())),
    ]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(
        sequence.items,
        vec![
            SpeechItem::Text("comma ".to_owned()),
            SpeechItem::Character('x'),
            SpeechItem::Mark(IndexMark::Speech(SpeechMark(4))),
            SpeechItem::Text("Bravo".to_owned()),
            SpeechItem::Pitch(30),
            SpeechItem::Character('Q'),
            SpeechItem::Pitch(0),
        ]
    );
    assert!(sequence.has_marks());
}

/// A lone capital selected is raised as a spelled one, and the message's own
/// words are not; any other character is named.
#[test]
fn a_selected_capital_is_raised_in_pitch_alone() {
    use verbatim_model::{Phrase, SelectionText};
    let said = |phrase| {
        let content = SegmentContent::Phrase(phrase);
        let utterance = utterance_of(vec![UtteranceSegment::new(content)]);
        plain()
            .flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None)
            .items
    };
    let character = |text: &str| SelectionText::Character(text.to_owned());
    let raised = |after: &str| {
        vec![
            SpeechItem::Pitch(30),
            SpeechItem::Text("A".to_owned()),
            SpeechItem::Pitch(0),
            SpeechItem::Text(after.to_owned()),
        ]
    };
    assert_eq!(said(Phrase::Selected(character("A"))), raised("selected"));
    assert_eq!(
        said(Phrase::Unselected(character("A"))),
        raised("unselected")
    );
    assert_eq!(
        said(Phrase::SelectedInstead(character("A"))),
        raised("selected instead")
    );
    for (text, words) in [
        (character(" "), "space selected"),
        (character("a"), "a selected"),
        (SelectionText::Text("A".to_owned()), "A selected"),
    ] {
        assert_eq!(
            said(Phrase::Selected(text)),
            [SpeechItem::Text(words.to_owned())]
        );
    }
}

#[test]
fn a_decomposed_capital_is_raised_in_pitch_composed() {
    let utterance = utterance_of(vec![UtteranceSegment::new(SegmentContent::Character(
        "E\u{301}".to_owned(),
    ))]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(
        sequence.items,
        vec![
            SpeechItem::Pitch(30),
            SpeechItem::Character('\u{C9}'),
            SpeechItem::Pitch(0),
        ]
    );
}

#[test]
fn renders_text_and_role_joined_with_spaces() {
    let utterance = utterance_of(vec![
        UtteranceSegment::text("Settings"),
        UtteranceSegment::new(SegmentContent::Role(Role::MenuItem)),
    ]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(sequence.text(), "Settings menu item");
    assert!(!sequence.has_marks());
}

#[test]
fn line_breaks_inside_text_are_spoken_as_spaces() {
    let utterance = utterance_of(vec![
        UtteranceSegment::text("gamma\rdelta\r\nepsilon\u{2028}zeta"),
        UtteranceSegment::value("one\ntwo"),
    ]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(sequence.text(), "gamma delta  epsilon zeta one two");
}

#[test]
fn labels_values_and_descriptions_render_as_their_text() {
    let utterance = utterance_of(vec![
        UtteranceSegment::label("Rate"),
        UtteranceSegment::new(SegmentContent::Role(Role::Slider)),
        UtteranceSegment::value("50"),
        UtteranceSegment::new(SegmentContent::Description("Speech rate".to_owned())),
    ]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(sequence.text(), "Rate slider 50 Speech rate");
}

#[test]
fn drops_silent_states_and_keeps_announced_ones() {
    let utterance = utterance_of(vec![
        UtteranceSegment::text("Bold"),
        // Focusable is never announced and must contribute nothing.
        UtteranceSegment::new(SegmentContent::State(State::Focusable)),
        UtteranceSegment::new(SegmentContent::NegatedState(State::Checked)),
    ]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(sequence.text(), "Bold not checked");
}

#[test]
fn position_renders_with_a_set_size_and_not_without() {
    let with_size = utterance_of(vec![UtteranceSegment::new(SegmentContent::Position {
        position: 2,
        set_size: Some(5),
    })]);
    assert_eq!(
        plain()
            .flatten(&with_size, UtteranceId(1), SpellingConfig::default(), None)
            .text(),
        "2 of 5"
    );

    let without_size = utterance_of(vec![UtteranceSegment::new(SegmentContent::Position {
        position: 2,
        set_size: None,
    })]);
    assert_eq!(
        plain()
            .flatten(
                &without_size,
                UtteranceId(1),
                SpellingConfig::default(),
                None
            )
            .text(),
        ""
    );
}

#[test]
fn a_cells_row_and_column_render_their_localized_phrases() {
    let utterance = utterance_of(vec![
        UtteranceSegment::label("Nvda Sw B"),
        UtteranceSegment::new(SegmentContent::Row(1)),
        UtteranceSegment::new(SegmentContent::Column(2)),
    ]);
    assert_eq!(
        plain()
            .flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None)
            .text(),
        "Nvda Sw B row 1 column 2"
    );
}

#[test]
fn level_renders_its_localized_phrase() {
    let utterance = utterance_of(vec![UtteranceSegment::new(SegmentContent::Level(3))]);
    assert_eq!(
        plain()
            .flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None)
            .text(),
        "level 3"
    );
}

#[test]
fn language_override_flows_from_first_tagged_segment() {
    let mut segment = UtteranceSegment::text("hola");
    segment.language = Some("es".to_owned());
    let utterance = utterance_of(vec![segment]);
    let sequence = plain().flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(sequence.language.as_deref(), Some("es"));
}

/// A misspelled word read as the default theme reads it: the sound where
/// the error starts, then its words, and only words where it ends.
fn misspelled() -> Utterance {
    utterance_of(vec![
        UtteranceSegment::text("the"),
        UtteranceSegment::new(SegmentContent::Format(TextFormat::SpellingError)),
        UtteranceSegment::text("wrold"),
        UtteranceSegment::new(SegmentContent::Format(TextFormat::NotSpellingError)),
        UtteranceSegment::text("turns"),
    ])
}

#[test]
fn the_default_theme_plays_the_spelling_sound_at_its_place() {
    let presenter = presenter_of(Theme::builtin_default(), ThemeOptions::default());
    let sequence = presenter.flatten(
        &misspelled(),
        UtteranceId(1),
        SpellingConfig::default(),
        None,
    );
    assert_eq!(
        shape(&sequence),
        [
            "the",
            "sound: spelling-error",
            "spelling error wrold out of spelling error turns"
        ]
    );
    assert_eq!(
        sequence.text(),
        "the sound: spelling-error spelling error wrold out of spelling error turns"
    );
}

/// A link in colored text whose background changes, struck through,
/// with a double underline, in a list item.
fn formatted() -> Utterance {
    let format = |format| UtteranceSegment::new(SegmentContent::Format(format));
    utterance_of(vec![
        format(TextFormat::Color("dark red".to_owned())),
        format(TextFormat::OnBackgroundColor("light grey".to_owned())),
        format(TextFormat::Strikethrough(LineStyle::Single)),
        format(TextFormat::UnderlineStyle(LineStyle::Double)),
        format(TextFormat::Link),
        format(TextFormat::Bullet(BulletStyle::FilledRound)),
        UtteranceSegment::text("home"),
        format(TextFormat::NotLink),
        format(TextFormat::BackgroundColor("white".to_owned())),
        UtteranceSegment::text("page"),
    ])
}

#[test]
fn the_default_theme_speaks_links_and_leaves_the_new_formatting_off() {
    let presenter = presenter_of(Theme::builtin_default(), ThemeOptions::default());
    let sequence = presenter.flatten(
        &formatted(),
        UtteranceId(1),
        SpellingConfig::default(),
        None,
    );
    assert_eq!(shape(&sequence), ["link home out of link page"]);
}

#[test]
fn every_new_formatting_indication_is_spoken_when_on() {
    let mut theme = Theme::new("formatting", "Formatting");
    for indication in [
        Indication::Color,
        Indication::BackgroundColor,
        Indication::Strikethrough,
        Indication::UnderlineStyle,
        Indication::BulletStyle,
    ] {
        theme
            .indications
            .insert(indication, setting(Presentation::Speech, None));
    }
    let presenter = presenter_of(theme, ThemeOptions::default());
    let sequence = presenter.flatten(
        &formatted(),
        UtteranceId(1),
        SpellingConfig::default(),
        None,
    );
    assert_eq!(
        shape(&sequence),
        [
            "dark red on light grey strikethrough double underline link bullet home \
                 out of link white background page"
        ]
    );
}

#[test]
fn a_link_sounds_where_it_starts_and_not_where_it_ends() {
    let mut theme = Theme::new("sounded", "Sounded");
    theme.indications.insert(
        Indication::Link,
        setting(Presentation::SpeechAndSound, Some("textError.wav")),
    );
    let presenter = presenter_of(theme, ThemeOptions::default());
    let sequence = presenter.flatten(
        &formatted(),
        UtteranceId(1),
        SpellingConfig::default(),
        None,
    );
    assert_eq!(
        shape(&sequence),
        ["sound: link", "link home out of link page"]
    );
}

#[test]
fn a_missing_sound_is_spoken_instead() {
    let mut theme = Theme::new("quiet", "Quiet");
    theme.indications.insert(
        Indication::SpellingError,
        setting(Presentation::Sound, Some("absent.wav")),
    );
    let presenter = presenter_of(theme, ThemeOptions::default());
    assert_eq!(
        presenter.theme().problems(),
        [ThemeProblem::MissingSound {
            indication: Indication::SpellingError,
            file: "absent.wav".to_owned()
        }]
    );
    let sequence = presenter.flatten(
        &misspelled(),
        UtteranceId(1),
        SpellingConfig::default(),
        None,
    );
    assert_eq!(
        shape(&sequence),
        ["the spelling error wrold out of spelling error turns"]
    );
}

#[test]
fn say_all_plays_sounds_only_when_the_option_allows() {
    let mut theme = Theme::new("sounded", "Sounded");
    theme.indications.insert(
        Indication::SpellingError,
        setting(Presentation::Sound, Some("textError.wav")),
    );
    let read_by_say_all = Utterance {
        say_all: true,
        ..misspelled()
    };
    let allowed = presenter_of(theme.clone(), ThemeOptions::default());
    assert_eq!(
        shape(&allowed.flatten(
            &read_by_say_all,
            UtteranceId(1),
            SpellingConfig::default(),
            None
        )),
        ["the", "sound: spelling-error", "wrold turns"]
    );
    let options = ThemeOptions {
        sounds_during_say_all: false,
        ..ThemeOptions::default()
    };
    let silenced = presenter_of(theme, options);
    assert_eq!(
        shape(&silenced.flatten(
            &read_by_say_all,
            UtteranceId(1),
            SpellingConfig::default(),
            None
        )),
        ["the spelling error wrold out of spelling error turns"],
        "with sounds off during say-all, a sounded indication is spoken"
    );
    assert_eq!(
        shape(&silenced.flatten(
            &misspelled(),
            UtteranceId(1),
            SpellingConfig::default(),
            None
        )),
        ["the", "sound: spelling-error", "wrold turns"],
        "outside say-all the sound still plays"
    );
}

#[test]
fn sound_alone_off_and_speech_alone_are_each_honoured() {
    let mut theme = Theme::new("mixed", "Mixed");
    theme.indications.insert(
        Indication::Role(Role::Link),
        setting(Presentation::Sound, Some("link.wav")),
    );
    theme
        .indications
        .insert(Indication::Description, setting(Presentation::Off, None));
    theme.indications.insert(
        Indication::SpellingError,
        setting(Presentation::Speech, Some("textError.wav")),
    );
    let presenter = presenter_of(theme.clone(), ThemeOptions::default());
    let utterance = utterance_of(vec![
        UtteranceSegment::label("Home"),
        UtteranceSegment::new(SegmentContent::Role(Role::Link)),
        UtteranceSegment::new(SegmentContent::Description("Go home".to_owned())),
        UtteranceSegment::new(SegmentContent::Format(TextFormat::SpellingError)),
    ]);
    assert_eq!(
        shape(&presenter.flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None)),
        ["Home", "sound: role-link", "spelling error"]
    );

    // Learning a theme: sounded indications are spoken as well.
    let learning = presenter_of(
        theme,
        ThemeOptions {
            speak_sounded_indications: true,
            ..ThemeOptions::default()
        },
    );
    assert_eq!(
        shape(&learning.flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None)),
        ["Home", "sound: role-link", "link spelling error"]
    );
}

#[test]
fn words_replace_or_precede_and_a_voice_style_changes_the_pitch() {
    let mut theme = Theme::new("worded", "Worded");
    theme.voice_styles.insert(
        "low".to_owned(),
        VoiceStyle {
            pitch: -20,
            ..VoiceStyle::default()
        },
    );
    theme.indications.insert(
        Indication::Role(Role::Button),
        IndicationSetting {
            words: Some("btn".to_owned()),
            voice: Some("low".to_owned()),
            ..IndicationSetting::default()
        },
    );
    theme.indications.insert(
        Indication::Position,
        IndicationSetting {
            words: Some("item".to_owned()),
            ..IndicationSetting::default()
        },
    );
    let presenter = presenter_of(theme, ThemeOptions::default());
    let utterance = utterance_of(vec![
        UtteranceSegment::label("OK"),
        UtteranceSegment::new(SegmentContent::Role(Role::Button)),
        UtteranceSegment::new(SegmentContent::Position {
            position: 1,
            set_size: Some(2),
        }),
    ]);
    assert_eq!(
        shape(&presenter.flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None)),
        ["OK", "pitch -20", "btn", "pitch 0", "item 1 of 2"]
    );
}

#[test]
fn a_capital_can_beep_instead_of_rising() {
    let mut theme = Theme::new("beeps", "Beeps");
    theme.indications.insert(
        Indication::Capital,
        IndicationSetting {
            report: Presentation::Sound,
            sound: Some(SoundSource::Tone(Tone {
                frequency_hz: 1_760,
                duration_ms: 40,
            })),
            ..IndicationSetting::default()
        },
    );
    let presenter = presenter_of(theme, ThemeOptions::default());
    let utterance = utterance_of(vec![UtteranceSegment::new(SegmentContent::SpelledCapital(
        "B".to_owned(),
    ))]);
    assert_eq!(
        shape(&presenter.flatten(&utterance, UtteranceId(1), SpellingConfig::default(), None)),
        ["sound: capital", "character B"]
    );
}

#[test]
fn gains_multiply_and_switching_themes_applies_at_once() {
    let mut theme = Theme::new("loud", "Loud");
    theme.gain = 200;
    theme.indications.insert(
        Indication::Blank,
        IndicationSetting {
            report: Presentation::Sound,
            sound: Some(SoundSource::File("blank.wav".to_owned())),
            gain: 50,
            ..IndicationSetting::default()
        },
    );
    let mut presenter = presenter_at(theme, ThemeOptions::default(), at(40));
    let blank = utterance_of(vec![UtteranceSegment::new(SegmentContent::Message(
        Message::Blank,
    ))]);
    let sequence = presenter.flatten(&blank, UtteranceId(1), SpellingConfig::default(), None);
    assert_eq!(shape(&sequence), ["sound: blank"]);
    let [SpeechItem::Sound(cue)] = sequence.items.as_slice() else {
        panic!("the sound alone: {sequence:?}");
    };
    assert!((cue.gain - 0.4).abs() < 1e-6, "{}", cue.gain);
    assert_eq!(
        cue.sound.format(),
        PcmFormat::parse(8_000, 1).expect("a usable format")
    );
    assert_eq!(cue.sound.samples(), [1_000]);

    presenter.switch(without_sounds());
    assert_eq!(
        shape(&presenter.flatten(&blank, UtteranceId(2), SpellingConfig::default(), None)),
        ["blank"]
    );
}

/// The samples of the progress tone at `frequency_hz`, as the default
/// theme's 40 ms tone.
fn progress_tone(frequency_hz: u32) -> Vec<i16> {
    Sound::tone(frequency_hz, 40)
        .expect("a tone")
        .samples()
        .to_vec()
}

#[test]
fn an_event_is_reported_by_its_sound_or_its_words() {
    let presenter = presenter_of(Theme::builtin_default(), ThemeOptions::default());
    let active = presenter.theme();
    let loader = &verbatim_i18n::new_loader();
    // Browse mode plays the theme's own decoded file, at full gain, and
    // says nothing.
    let (sound, words) = active.earcon(Earcon::BrowseMode, None, loader);
    let (sound, gain) = sound.expect("browse mode has a sound");
    let decoded = active
        .sounds
        .get(&SoundSource::File("browseMode.wav".to_owned()))
        .expect("the browse mode file was decoded");
    assert!(Arc::ptr_eq(&sound, decoded));
    assert!((gain - 1.0).abs() < 1e-6, "{gain}");
    assert_eq!(words, None);
    // A progress tone rises three octaves from 220 Hz at 0 percent.
    let tone_of = |active: &ActiveTheme, percent| {
        let (sound, words) = active.earcon(Earcon::Progress(percent), None, loader);
        assert_eq!(words, None);
        sound.expect("a progress tone").0.samples().to_vec()
    };
    assert_eq!(tone_of(active, 100), progress_tone(1_760));
    assert_eq!(tone_of(active, 0), progress_tone(220));

    // With no sound files loaded, an event whose sound is a file is
    // spoken; tones need no files.
    let silent = without_sounds();
    let (sound, words) = silent.earcon(Earcon::BrowseMode, None, loader);
    assert!(sound.is_none());
    assert_eq!(words.as_deref(), Some("browse mode"));
    // 40 percent is 1.2 octaves up: 220 Hz times 2 to the 1.2, 505 Hz.
    assert_eq!(tone_of(&silent, 40), progress_tone(505));

    let mut spoken = Theme::new("spoken", "Spoken");
    spoken
        .indications
        .insert(Indication::Progress, setting(Presentation::Speech, None));
    let spoken = ActiveTheme::new(spoken, |_| None, ThemeOptions::default(), FULL);
    let (sound, words) = spoken.earcon(Earcon::Progress(40), None, loader);
    assert!(sound.is_none());
    assert_eq!(words.as_deref(), Some("40 percent"));
}

/// A theme's progress tone that rises past what a tone may be is
/// spoken, judged on the tone actually built.
#[test]
fn a_progress_tone_too_high_to_sound_is_spoken() {
    let mut high = Theme::new("high", "High");
    high.indications.insert(
        Indication::Progress,
        IndicationSetting {
            report: Presentation::Sound,
            sound: Some(SoundSource::Tone(Tone {
                frequency_hz: 3_000,
                duration_ms: 40,
            })),
            ..IndicationSetting::default()
        },
    );
    let high = ActiveTheme::new(high, |_| None, ThemeOptions::default(), FULL);
    let loader = &verbatim_i18n::new_loader();
    let (sound, words) = high.earcon(Earcon::Progress(0), None, loader);
    assert!(sound.is_some());
    assert_eq!(words, None);
    let (sound, words) = high.earcon(Earcon::Progress(100), None, loader);
    assert!(sound.is_none());
    assert_eq!(words.as_deref(), Some("100 percent"));
}

#[test]
fn the_shipped_sounds_all_decode() {
    let sounds = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sounds");
    let active = ActiveTheme::new(
        Theme::builtin_default(),
        |file| {
            Some(sounds.join(file))
                .filter(|path| path.is_file())
                .map(|path| decode(&path))
        },
        ThemeOptions::default(),
        FULL,
    );
    assert_eq!(active.problems(), []);
}

#[test]
fn progress_rises_three_octaves() {
    assert_eq!(progress_frequency(220, 0), 220);
    assert_eq!(progress_frequency(220, 100), 1_760);
    assert_eq!(progress_frequency(220, 200), 1_760);
}
