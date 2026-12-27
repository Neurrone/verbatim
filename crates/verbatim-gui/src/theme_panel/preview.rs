//! An event or a piece of text as the edited theme would present it.

use verbatim_audio::Sound;
use verbatim_config::{Indication, SoundSource, SoundVolume, Tone};
use verbatim_i18n::messages;
use verbatim_log::{self as log, Category};
use verbatim_model::{
    BulletStyle, Earcon, LineStyle, Message, Phrase, SegmentContent, SpeechPriority, TextFormat,
    Utterance, UtteranceSegment,
};
use verbatim_recording::files::Disk;

use super::ThemePanel;

impl ThemePanel {
    /// Preview: a sample of the selected indication, through the theme.
    pub(crate) fn preview(&self) {
        let Some(indication) = self.indication else {
            return;
        };
        let trace_id = self.host.begin_trace();
        match preview_of(indication) {
            Preview::Speech(segments) => self.host.speak(Utterance {
                trace_id,
                priority: SpeechPriority::Interrupt,
                segments,
                source: None,
                say_all: false,
            }),
            Preview::Event(earcon) => self.host.play_earcon(earcon, trace_id),
        }
    }

    /// How loud a sound is by the page's settings as edited, saved or not.
    pub(super) fn loudness(&self) -> SoundVolume {
        self.settings.sounds.heard_at(self.host.voice_volume())
    }

    /// Plays the selected indication's sound, as the sound choice shows
    /// it.
    pub(crate) fn play_sound(&self) {
        let Some(indication) = self.indication else {
            return;
        };
        let current = self.current();
        let setting = current.theme.setting(indication);
        let Some(source) = &setting.sound else {
            return;
        };
        let sound = match source {
            SoundSource::Tone(tone) => Sound::tone(tone.frequency_hz, tone.duration_ms),
            SoundSource::File(file) => {
                let sound =
                    current.read_sound(&mut Disk, &self.sounds_dir(), file, Sound::from_wav_file);
                match sound {
                    Some(sound) => sound,
                    None => return,
                }
            }
        };
        match sound {
            Ok(sound) => self.host.play(
                &sound,
                verbatim_config::sound_gain(&current.theme, &setting, self.loudness()),
            ),
            Err(error) => log::warning!(Category::Gui, %error, "a theme sound cannot be played"),
        }
    }
}

/// A short tone played as the sound volume changes.
pub(super) const SAMPLE_TONE: Tone = Tone {
    frequency_hz: 880,
    duration_ms: 60,
};

/// What Preview does for an indication.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Preview {
    /// Speaks a sample with the indication in it.
    Speech(Vec<UtteranceSegment>),
    /// Reports the event the indication is.
    Event(Earcon),
}

/// A sample of `indication`: a sample object with the role, state, or
/// property, misspelled sample text, a capital letter, and so on, spoken
/// through the theme so its sound is heard in context; an event is
/// reported as itself.
pub(super) fn preview_of(indication: Indication) -> Preview {
    let [sample, description, font, size, color] = messages::theme_preview_samples();
    let label = || UtteranceSegment::label(sample.clone());
    let span = |content| UtteranceSegment::new(content);
    let segments = match indication {
        Indication::Role(role) => vec![label(), span(SegmentContent::Role(role))],
        Indication::State(state) => vec![label(), span(SegmentContent::State(state))],
        Indication::NegatedState(state) => {
            vec![label(), span(SegmentContent::NegatedState(state))]
        }
        Indication::Description => vec![label(), span(SegmentContent::Description(description))],
        Indication::Shortcut => vec![label(), span(SegmentContent::Shortcut("Alt+S".to_owned()))],
        Indication::Position => vec![
            label(),
            span(SegmentContent::Position {
                position: 2,
                set_size: Some(5),
            }),
        ],
        Indication::Level => vec![label(), span(SegmentContent::Level(2))],
        Indication::CellCoordinates => vec![
            label(),
            span(SegmentContent::Row(3)),
            span(SegmentContent::Column(2)),
        ],
        Indication::SpellingError => vec![
            span(SegmentContent::Format(TextFormat::SpellingError)),
            UtteranceSegment::text(sample),
            span(SegmentContent::Format(TextFormat::NotSpellingError)),
        ],
        Indication::GrammarError => vec![
            span(SegmentContent::Format(TextFormat::GrammarError)),
            UtteranceSegment::text(sample),
            span(SegmentContent::Format(TextFormat::NotGrammarError)),
        ],
        Indication::FontName => vec![
            span(SegmentContent::Format(TextFormat::FontName(font))),
            UtteranceSegment::text(sample),
        ],
        Indication::FontSize => vec![
            span(SegmentContent::Format(TextFormat::FontSize(size))),
            UtteranceSegment::text(sample),
        ],
        Indication::Color => vec![
            span(SegmentContent::Format(TextFormat::Color(color))),
            UtteranceSegment::text(sample),
        ],
        Indication::BackgroundColor => vec![
            span(SegmentContent::Format(TextFormat::BackgroundColor(color))),
            UtteranceSegment::text(sample),
        ],
        Indication::FontAttributes => vec![
            span(SegmentContent::Format(TextFormat::Bold)),
            UtteranceSegment::text(sample),
            span(SegmentContent::Format(TextFormat::NotBold)),
        ],
        Indication::Strikethrough => vec![
            span(SegmentContent::Format(TextFormat::Strikethrough(
                LineStyle::Single,
            ))),
            UtteranceSegment::text(sample),
            span(SegmentContent::Format(TextFormat::Strikethrough(
                LineStyle::None,
            ))),
        ],
        Indication::UnderlineStyle => vec![
            span(SegmentContent::Format(TextFormat::UnderlineStyle(
                LineStyle::Double,
            ))),
            UtteranceSegment::text(sample),
            span(SegmentContent::Format(TextFormat::UnderlineStyle(
                LineStyle::None,
            ))),
        ],
        Indication::BulletStyle => vec![
            span(SegmentContent::Format(TextFormat::Bullet(
                BulletStyle::FilledRound,
            ))),
            UtteranceSegment::text(sample),
        ],
        Indication::Link => vec![
            span(SegmentContent::Format(TextFormat::Link)),
            UtteranceSegment::text(sample),
            span(SegmentContent::Format(TextFormat::NotLink)),
        ],
        Indication::Capital => vec![span(SegmentContent::SpelledCapital("A".to_owned()))],
        Indication::Blank => vec![span(SegmentContent::Message(Message::Blank))],
        Indication::SkippedLines => vec![span(SegmentContent::Phrase(Phrase::SkippedLines(12)))],
        other @ (Indication::AppNotResponding
        | Indication::Start
        | Indication::Exit
        | Indication::Error
        | Indication::BrowseMode
        | Indication::FocusMode
        | Indication::SuggestionsOpened
        | Indication::SuggestionsClosed
        | Indication::Progress) => {
            return earcon_of(other).map_or_else(|| Preview::Speech(vec![label()]), Preview::Event);
        }
    };
    Preview::Speech(segments)
}

/// The event an Events indication reports.
fn earcon_of(indication: Indication) -> Option<Earcon> {
    [
        Earcon::AppNotResponding,
        Earcon::Start,
        Earcon::Exit,
        Earcon::Error,
        Earcon::BrowseMode,
        Earcon::FocusMode,
        Earcon::SuggestionsOpened,
        Earcon::SuggestionsClosed,
        Earcon::Progress(50),
    ]
    .into_iter()
    .find(|earcon| Indication::of_earcon(*earcon) == indication)
}
