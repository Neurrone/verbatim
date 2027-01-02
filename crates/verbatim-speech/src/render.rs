//! What speech says and plays of what Core tells it, decided on Core's own
//! thread: the words, the voice, the sounds and their volume, by the theme and
//! the language that a [`Renderer`] holds. Core's shell owns it, and the live
//! shell and the replay of its recording render by it alone, so that what is
//! handed to speech's thread is the finished sequence, which the replay holds
//! whole against the recorded one.
//!
//! It takes no lock another thread holds, reads no file and calls nothing of
//! Windows once it is made: its loader is its own, not the process's.

use std::path::Path;

use serde::{Deserialize, Serialize, Serializer};
use verbatim_i18n::{FluentLanguageLoader, Language};
use verbatim_log::{self as log, Category};
use verbatim_model::{
    CallerUtteranceId, Earcon, KeySeq, Piece, SegmentContent, SpeechPriority, TraceId, Utterance,
    UtteranceId, UtteranceSegment,
};
use verbatim_settings::{Rendering, Settings};
use verbatim_themes::{Indication, LoadedTheme, SOUNDS_DIR, THEMES_DIR, find_theme};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{FilesApi, HandOff, Hands};
use verbatim_windows_calls::utf16::under;

use crate::driver::{SoundCue, SpeechSequence};
use crate::theme::ActiveTheme;

/// The locale folder's name, beside the executable.
const LOCALE_DIR: &str = "locale";

/// The theme and the language that Core's words are rendered with, and the
/// number of the next utterance that Core does not number itself.
///
/// It holds none of the user's settings: Core has them, and gives a
/// [`Rendering`] of them with each thing to render.
pub struct Renderer {
    theme: ActiveTheme,
    loader: FluentLanguageLoader,
    /// What `loader` was given beside English; none for English alone.
    language: Option<Language>,
    /// From [`UtteranceId::PIPELINE_FIRST`], so that it never meets a number
    /// of Core's, a [`CallerUtteranceId`], below it.
    next: UtteranceId,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Renderer")
            .field("next", &self.next)
            .finish_non_exhaustive()
    }
}

/// An utterance as it is handed to speech's thread: the finished sequence, its
/// sounds in it, beside the parts it was made from. Only a [`Renderer`] makes
/// one, and nothing else reaches the synthesizer or the sounds in speech: its
/// line is written as it is handed on.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    /// What was to be said, for whoever reads the recording. Speech reads none
    /// of it yet: its priority is for interrupting announcements
    /// (`docs/design/interrupting-announcements.md`).
    pub(crate) utterance: Utterance,
    /// The newest key press as it was said, which a later one's cut fences
    /// off; none for what no key press caused.
    pub(crate) key: Option<KeySeq>,
    pub(crate) sequence: SpeechSequence,
}

impl Handed {
    /// The utterance `id` of `segments` with the built-in theme in English, as
    /// Core has it said on a trace while a key was the newest, for a test of
    /// what is done with one.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn fixture(
        id: CallerUtteranceId,
        segments: Vec<UtteranceSegment>,
        (key, trace): (KeySeq, TraceId),
    ) -> Self {
        let rendering = Rendering::fixture();
        let utterance = queued(segments, trace, rendering);
        Renderer::builtin().handed(id.id(), utterance, Some(key), rendering)
    }

    /// The same, said while `key` was the newest key press, where one was.
    #[must_use]
    pub fn said_at(self, key: Option<KeySeq>) -> Self {
        Self { key, ..self }
    }

    /// Its number.
    #[must_use]
    pub const fn id(&self) -> UtteranceId {
        self.sequence.utterance
    }

    /// Its trace.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.sequence.trace_id
    }

    /// Its text, as a speech frame gives it.
    #[must_use]
    pub fn text(&self) -> String {
        self.sequence.text()
    }

    /// What the synthesizer is given, for a test that speaks it with a real
    /// one: only a dev-dependency turns the `test-support` feature on.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn into_sequence(self) -> SpeechSequence {
        self.sequence
    }
}

/// An event as the theme reports it: a sound to play at once, words to say,
/// both or neither. Its line is written by the time there is one.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "its line says that it is played and said"]
pub struct Event {
    /// Its sound.
    pub sound: Option<EventSound>,
    /// Its words.
    pub words: Option<Handed>,
}

/// The one right to play a sound outside an utterance, once: only
/// [`Renderer::event`] makes it, writing the line the replay holds it against.
/// A sound inside an utterance has none, since the utterance's own line holds
/// it ([`Handed`]).
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct EventSound {
    #[serde(flatten)]
    pub(crate) told: SoundTold,
    /// The catalogue's entry of the event.
    #[serde(skip)]
    pub(crate) indication: Indication,
    #[serde(skip)]
    pub(crate) trace: TraceId,
}

/// What a line tells of an event's sound, which plays nothing by itself.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundTold {
    /// The number its end is told by, where its end is waited for.
    pub id: UtteranceId,
    /// The event's indication, its sound and its gain.
    #[serde(flatten)]
    pub cue: SoundCue,
}

impl EventSound {
    /// The number its end is told by.
    #[must_use]
    pub const fn id(&self) -> UtteranceId {
        self.told.id
    }

    /// Its indication, its sound and its gain.
    #[must_use]
    pub const fn cue(&self) -> &SoundCue {
        &self.told.cue
    }

    /// The catalogue's entry of its event.
    #[must_use]
    pub const fn indication(&self) -> Indication {
        self.indication
    }

    /// The trace its event is on.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.trace
    }
}

/// The line of an event reported, on whatever sound or words. No thread takes
/// it.
#[derive(Debug, Serialize, Deserialize)]
pub enum Reported<S> {
    /// The one kind there is.
    Sound {
        /// The event.
        earcon: Earcon,
        /// The trace it is on.
        trace: TraceId,
        /// The [`SoundTold`] played for it, null where the theme plays none.
        sound: S,
    },
}

/// Only of an [`EventSound`], so that no other crate can write a sound's line with no
/// sound behind it.
impl HandOff for Reported<Option<&EventSound>> {
    fn route(&self) -> Route {
        Route::CoreSound
    }
}

impl Renderer {
    /// A renderer of `theme` in `language`, English when there is none or it
    /// does not load, which is logged.
    #[must_use]
    pub fn new(theme: ActiveTheme, language: Option<Language>) -> Self {
        Self::numbering_from(UtteranceId::PIPELINE_FIRST, theme, language)
    }

    /// A renderer of the built-in default theme with none of its sound files, in
    /// English.
    #[must_use]
    pub fn builtin() -> Self {
        let LoadedTheme { theme, .. } = LoadedTheme::builtin();
        Self::new(ActiveTheme::new(theme, |_| None), None)
    }

    fn numbering_from(next: UtteranceId, theme: ActiveTheme, language: Option<Language>) -> Self {
        let loader = verbatim_i18n::new_loader();
        let language = language.filter(|language| match language.load_into(&loader) {
            Ok(languages) => {
                log::info!(Category::General, ?languages, "locales loaded");
                true
            }
            Err(error) => {
                log::warning!(
                    Category::General,
                    %error, "the locale's strings did not load; embedded English is used"
                );
                false
            }
        });
        Self {
            theme,
            loader,
            language,
            next,
        }
    }

    /// The renderer `settings` ask for: the language of the locale folder and
    /// the theme with its sounds, each read through `files` from `folder`,
    /// where the executable is. What cannot be read is logged and English or
    /// the built-in default theme used in its place, so that speech never
    /// depends on a file. What else the locale folder holds that is not used,
    /// and the language asked for when only others are loaded, are one line. The
    /// live start and the replay's both make it by this, over the same reads.
    #[must_use]
    pub fn read<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        folder: &Path,
        settings: &Settings,
    ) -> Self {
        let locale = under(folder, LOCALE_DIR);
        let read = settings.global.locale.as_deref().and_then(|requested| {
            Language::read(files, &locale, requested)
                .inspect_err(|error| {
                    log::warning!(
                        Category::General,
                        %error, "the configured locale cannot be read; embedded English is used"
                    );
                })
                .ok()
        });
        let (language, left_out) = read.unzip();
        let id = &settings.per_profile.theme.id;
        let themes = under(folder, THEMES_DIR);
        let loaded = find_theme(files, &themes, id).unwrap_or_else(|error| {
            log::warning!(
                Category::Speech,
                %error, theme = id, "the configured theme cannot be loaded; using the default theme"
            );
            LoadedTheme::builtin()
        });
        for problem in &loaded.problems {
            log::warning!(Category::Speech, theme = %loaded.theme.id, %problem, "theme problem");
        }
        let sounds = under(folder, SOUNDS_DIR);
        let theme = ActiveTheme::load(files, &loaded, &sounds);
        let renderer = Self::new(theme, language);
        let loaded = renderer.loader.current_languages();
        let asked = renderer.language().and_then(|it| it.unless_among(&loaded));
        let left_out: Vec<String> = left_out
            .iter()
            .flatten()
            .chain(&asked)
            .map(ToString::to_string)
            .collect();
        if !left_out.is_empty() {
            log::warning!(
                Category::General,
                left_out = %left_out.join("; "), "part of what was asked of the locale folder is not used"
            );
        }
        renderer
    }

    /// The language it was given beside English, for the process's own loader.
    #[must_use]
    pub const fn language(&self) -> Option<&Language> {
        self.language.as_ref()
    }

    /// The theme it renders with.
    #[must_use]
    pub const fn theme(&self) -> &ActiveTheme {
        &self.theme
    }

    /// Renders with `theme` from now on.
    pub fn switch(&mut self, theme: ActiveTheme) {
        self.theme = theme;
    }

    /// Core's utterance `id` of `segments`, said on `trace` while `key` was the
    /// newest key press. It waits behind what is said, as NVDA's speech does
    /// unless it is cancelled. None where nothing is to be said: it only
    /// describes a character ([`SegmentContent::DelayedDescription`]) that has
    /// no description.
    #[must_use]
    pub fn say(
        &self,
        id: CallerUtteranceId,
        segments: Vec<UtteranceSegment>,
        rendering: Rendering,
        (key, trace): (KeySeq, TraceId),
    ) -> Option<Handed> {
        let describes = matches!(
            segments.as_slice(),
            [UtteranceSegment {
                content: Piece::Said(SegmentContent::DelayedDescription(_)),
                ..
            }]
        );
        let utterance = queued(segments, trace, rendering);
        let handed = self.handed(id.id(), utterance, Some(key), rendering);
        (!describes || handed.sequence.has_text()).then_some(handed)
    }

    /// `utterance`, which its caller does not number, caused by the key press
    /// `key` if one caused it.
    pub fn speak(
        &mut self,
        utterance: Utterance,
        key: Option<KeySeq>,
        rendering: Rendering,
    ) -> Handed {
        let id = self.mint();
        self.handed(id, utterance, key, rendering)
    }

    /// `earcon` as the theme reports it, on `trace`, its line written by `by`:
    /// its words' own line follows as they are said.
    pub fn event(
        &mut self,
        earcon: Earcon,
        trace: TraceId,
        rendering: Rendering,
        by: &impl Hands,
    ) -> Event {
        let (sound, words) = self.theme.earcon(earcon, rendering, &self.loader);
        let indication = Indication::of_earcon(earcon);
        let sound = sound.map(|(sound, gain)| EventSound {
            told: SoundTold {
                id: self.mint(),
                cue: SoundCue {
                    indication: indication.id(),
                    sound,
                    gain,
                },
            },
            indication,
            trace,
        });
        // Its line is all that is made of it: no channel carries it.
        let _ = by.send(Reported::Sound {
            earcon,
            trace,
            sound: sound.as_ref(),
        });
        let words = words.map(|words| {
            let words = queued(vec![UtteranceSegment::text(words)], trace, rendering);
            self.speak(words, None, rendering)
        });
        Event { sound, words }
    }

    /// The sequence of `utterance`, numbered `id`.
    pub(crate) fn flatten(
        &self,
        utterance: &Utterance,
        id: UtteranceId,
        rendering: Rendering,
    ) -> SpeechSequence {
        self.theme.flatten(utterance, id, rendering, &self.loader)
    }

    fn handed(
        &self,
        id: UtteranceId,
        utterance: Utterance,
        key: Option<KeySeq>,
        rendering: Rendering,
    ) -> Handed {
        Handed {
            sequence: self.flatten(&utterance, id, rendering),
            utterance,
            key,
        }
    }

    fn mint(&mut self) -> UtteranceId {
        let id = self.next;
        self.next = UtteranceId(id.0.saturating_add(1));
        id
    }
}

/// `segments` said on `trace`, behind what is said, by say-all or not as
/// `rendering` says.
fn queued(segments: Vec<UtteranceSegment>, trace_id: TraceId, rendering: Rendering) -> Utterance {
    Utterance {
        trace_id,
        priority: SpeechPriority::Queued,
        segments,
        source: None,
        say_all: rendering.say_all,
    }
}

/// A renderer as Core's root part holds it: all that a replay from there, which
/// makes no read of the start, renders by.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved<T, L> {
    theme: T,
    language: L,
    next: UtteranceId,
}

impl Serialize for Renderer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Saved {
            theme: &self.theme,
            language: &self.language,
            next: self.next,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Renderer {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Saved {
            theme,
            language,
            next,
        } = Saved::deserialize(deserializer)?;
        Ok(Self::numbering_from(next, theme, language))
    }
}

#[cfg(test)]
mod tests;
