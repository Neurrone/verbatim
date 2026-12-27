//! The theme over an utterance: each segment's words, sounds and voice.

use std::sync::Arc;

use verbatim_audio::Sound;
use verbatim_config::{Indication, SoundVolume};
use verbatim_i18n::{
    FluentLanguageLoader, cell_column, cell_row, character_description, character_name,
    format_text, level, message_text, negated_state_name, phrase_text, position_in_set, role_name,
    state_name,
};
use verbatim_model::{Phrase, SegmentContent, SelectionText, TextFormat, Utterance, UtteranceId};
use verbatim_text::{composed, is_capital};

use super::{ActiveTheme, CAPITAL_PITCH_OFFSET};
use crate::driver::{IndexMark, SoundCue, SpeechItem, SpeechSequence};

impl ActiveTheme {
    /// Flattens one structured utterance, numbered `id`, to the sequence
    /// handed to the synthesizer, in `loader`'s words. It runs on Core's
    /// thread as Core says it, so it must be cheap.
    ///
    /// Content (literal text, labels, values, characters, and messages) is
    /// spoken as its localized words; roles and states resolve through
    /// `verbatim-i18n`; states that are never announced contribute nothing; a
    /// position within a set becomes the localized "2 of 5" (and contributes
    /// nothing without a set size); a level becomes the localized "level 3".
    /// The words are joined with single spaces. Every span that is an
    /// indication is reported as the theme says: off, its words, a sound item
    /// where it stands followed by its words, or the sound alone. A capital
    /// letter spoken on its own is raised in pitch by `CAPITAL_PITCH_OFFSET`
    /// (30) when the capital indication is spoken, as NVDA raises it by
    /// default, and preceded by its sound when it plays one. A character spoken
    /// on its own is spoken by its name from the character table of its
    /// segment's language ("comma"), or, with no name, as itself; its
    /// description replaces it where one is asked for and the table has one. An
    /// index mark becomes a mark item where it stands.
    ///
    /// The sequence is text items, or none when nothing is spoken; a sound
    /// item before the words of an indication that plays one; a raised
    /// capital is a text item between two pitch changes, the second back to
    /// the configured pitch, as is the words of an indication spoken in a
    /// voice style that changes the pitch; an index mark is a mark item.
    /// The language tag is taken from the first segment that overrides it,
    /// if any.
    #[must_use]
    pub(crate) fn flatten(
        &self,
        utterance: &Utterance,
        id: UtteranceId,
        voice: Option<SoundVolume>,
        loader: &FluentLanguageLoader,
    ) -> SpeechSequence {
        let mut out = Output {
            sounds: !utterance.say_all || self.options().sounds_during_say_all,
            items: Vec::new(),
            parts: Vec::new(),
            voice,
            loader,
        };
        for segment in &utterance.segments {
            let language = segment.language.as_deref();
            if let Some(capital) = capital_of(&segment.content, language, loader) {
                out.capital(self, capital);
            } else if let Some((before, letter, after)) = selected_capital(&segment.content, loader)
            {
                out.words(before);
                out.capital(self, letter);
                out.words(after);
            } else if let SegmentContent::Mark(mark) = &segment.content {
                out.flush();
                out.items.push(SpeechItem::Mark(IndexMark::Speech(*mark)));
            } else if let Some(indication) = Indication::of_segment(&segment.content) {
                out.indication(self, indication, &segment.content, language);
            } else if let Some(part) = spoken_form(&segment.content, language, loader) {
                out.parts.push(part);
            }
        }
        out.flush();

        let language = utterance
            .segments
            .iter()
            .find_map(|segment| segment.language.clone());

        SpeechSequence {
            utterance: id,
            trace_id: utterance.trace_id,
            language,
            items: out.items,
        }
    }
}

/// The sequence being built: items, and words not yet made a text item.
struct Output<'a> {
    items: Vec<SpeechItem>,
    parts: Vec<String>,
    /// Whether indications may play their sounds: not while say-all reads
    /// with "play sounds during say all" off.
    sounds: bool,
    /// The synthesizer's volume, which sounds may follow.
    voice: Option<SoundVolume>,
    /// The words' language.
    loader: &'a FluentLanguageLoader,
}

impl Output<'_> {
    /// Ends a run of spoken groups as one text item.
    fn flush(&mut self) {
        let text = self.parts.join(" ");
        self.parts.clear();
        if !text.is_empty() {
            self.items.push(SpeechItem::Text(text));
        }
    }

    /// Adds a group of words, if it has any.
    fn words(&mut self, words: String) {
        if !words.is_empty() {
            self.parts.push(words);
        }
    }

    /// Places a sound item here.
    fn sound(&mut self, indication: Indication, sound: &Arc<Sound>, gain: f32) {
        self.flush();
        self.items.push(SpeechItem::Sound(SoundCue {
            indication: indication.id(),
            sound: Arc::clone(sound),
            gain,
        }));
    }

    /// Speaks `text` with the pitch changed by `pitch`, or as it is for 0.
    fn pitched(&mut self, pitch: i32, text: String) {
        if pitch == 0 {
            self.parts.push(text);
        } else {
            self.flush();
            self.items.push(SpeechItem::Pitch(pitch));
            self.items.push(SpeechItem::Text(text));
            self.items.push(SpeechItem::Pitch(0));
        }
    }

    /// Reports a span that is an indication, as the theme says. A span
    /// with nothing to say (a state never announced, a position without a
    /// set size) says nothing and plays nothing.
    fn indication(
        &mut self,
        active: &ActiveTheme,
        indication: Indication,
        content: &SegmentContent,
        language: Option<&str>,
    ) {
        let Some(own) = spoken_form(content, language, self.loader) else {
            return;
        };
        let decision = active.decide(indication, self.sounds, self.voice);
        // An error's or a link's sound marks where it starts, not where it
        // ends.
        let ending = matches!(
            content,
            SegmentContent::Format(
                TextFormat::NotSpellingError | TextFormat::NotGrammarError | TextFormat::NotLink
            )
        );
        if let Some((_, sound)) = decision.sound
            && !ending
        {
            self.sound(indication, sound, decision.gain);
        }
        if decision.speaks(decision.sound.is_some())
            && let Some(words) = words_with(
                decision.setting.words.as_deref(),
                Some(own),
                carries_content(indication),
            )
        {
            self.pitched(active.voice_pitch(&decision.setting), words);
        }
    }

    /// Speaks a capital letter spoken on its own, as the capital indication
    /// says: raised in pitch when it is spoken (after its replacement words,
    /// if any), preceded by its sound when it plays one, and as it is
    /// otherwise. The letter itself is content, so it is always spoken.
    fn capital(&mut self, active: &ActiveTheme, letter: String) {
        let decision = active.decide(Indication::Capital, self.sounds, self.voice);
        if let Some((_, sound)) = decision.sound {
            self.sound(Indication::Capital, sound, decision.gain);
        }
        if decision.speaks(decision.sound.is_some()) {
            if let Some(words) = &decision.setting.words {
                self.parts.push(words.clone());
            }
            self.flush();
            self.items.push(SpeechItem::Pitch(CAPITAL_PITCH_OFFSET));
            self.items.push(SpeechItem::Text(letter));
            self.items.push(SpeechItem::Pitch(0));
        } else {
            self.parts.push(letter);
        }
    }
}

/// The words for an indication: its own, or the replacement words, which
/// replace its own wording, or come before it when the indication carries
/// content of its own (`with_content`).
pub(super) fn words_with(
    replacement: Option<&str>,
    own: Option<String>,
    with_content: bool,
) -> Option<String> {
    match (replacement, own) {
        (None, own) => own,
        (Some(words), Some(own)) if with_content => Some(format!("{words} {own}")),
        (Some(words), _) => Some(words.to_owned()),
    }
}

/// Whether an indication's words carry content of its own (a description,
/// a position, a font), which replacement words come before rather than
/// replace.
fn carries_content(indication: Indication) -> bool {
    matches!(
        indication,
        Indication::Description
            | Indication::Shortcut
            | Indication::Position
            | Indication::Level
            | Indication::CellCoordinates
            | Indication::FontName
            | Indication::FontSize
            | Indication::Color
            | Indication::BackgroundColor
            | Indication::SkippedLines
            | Indication::Progress
    )
}

/// Stands for the letter in a message, to find where the language puts it: a
/// character no message has.
const PLACE: &str = "\u{FFFC}";

/// The capital letter that a message of a changed selection names, between the
/// message's words before and after it, which are not raised, as NVDA keeps them
/// outside the letter's pitch commands (`_getSelectionMessageSpeech`,
/// `nvda/source/speech/speech.py` 1310 to 1326); `None` for any other content.
fn selected_capital(
    content: &SegmentContent,
    loader: &FluentLanguageLoader,
) -> Option<(String, String, String)> {
    let SegmentContent::Phrase(phrase) = content else {
        return None;
    };
    let (of, text): (fn(SelectionText) -> Phrase, _) = if let Phrase::Selected(text) = phrase {
        (Phrase::Selected, text)
    } else if let Phrase::Unselected(text) = phrase {
        (Phrase::Unselected, text)
    } else if let Phrase::SelectedInstead(text) = phrase {
        (Phrase::SelectedInstead, text)
    } else {
        return None;
    };
    let SelectionText::Character(letter) = text else {
        return None;
    };
    if !is_capital(letter) || character_name(loader, letter, None).is_some() {
        return None;
    }
    let message = phrase_text(loader, &of(SelectionText::Text(PLACE.to_owned())));
    let (before, after) = message.split_once(PLACE)?;
    let words = |words: &str| words.trim().to_owned();
    Some((words(before), composed(letter).into_owned(), words(after)))
}

/// The capital letter a span speaks on its own, if it is one: a spelled
/// capital, a capital character with no name of its own, or a capital's
/// description (the description is what is spoken). A character is judged
/// and spoken in its composed form, so "E" with a combining acute accent is
/// the capital "É" (`verbatim_text::is_capital`).
fn capital_of(
    content: &SegmentContent,
    language: Option<&str>,
    loader: &FluentLanguageLoader,
) -> Option<String> {
    match content {
        SegmentContent::SpelledCapital(text) => Some(text.clone()),
        SegmentContent::Character(text) if character_name(loader, text, language).is_none() => {
            is_capital(text).then(|| composed(text).into_owned())
        }
        SegmentContent::CharacterDescription(text) if is_capital(text) => Some(
            character_description(loader, text, language)
                .unwrap_or_else(|| composed(text).into_owned()),
        ),
        SegmentContent::Text(_)
        | SegmentContent::Label(_)
        | SegmentContent::Value(_)
        | SegmentContent::Description(_)
        | SegmentContent::Shortcut(_)
        | SegmentContent::Role(_)
        | SegmentContent::State(_)
        | SegmentContent::NegatedState(_)
        | SegmentContent::Position { .. }
        | SegmentContent::Level(_)
        | SegmentContent::Row(_)
        | SegmentContent::Column(_)
        | SegmentContent::Message(_)
        | SegmentContent::Character(_)
        | SegmentContent::CharacterDescription(_)
        | SegmentContent::Mark(_)
        | SegmentContent::Phrase(_)
        | SegmentContent::Format(_) => None,
    }
}

/// The plain spoken form of one span, or `None` for spans with nothing to
/// say: empty text, states that are never announced, a bare position
/// without a set size (which has no useful spoken form), and any future
/// variant until it is given a spoken form here (`SegmentContent` is
/// non-exhaustive). `language` is the segment's language, for the
/// character table. A line break, or a null character, inside the text is
/// spoken as a space, as NVDA speaks it (`nvda/source/speech/speech.py`
/// 189 and 209, `processText`), so the last word of one line never runs into
/// the first of the next.
fn spoken_form(
    content: &SegmentContent,
    language: Option<&str>,
    loader: &FluentLanguageLoader,
) -> Option<String> {
    let mut text = words_of(content, language, loader)?;
    if text.contains(is_break) {
        text = text.replace(is_break, " ");
    }
    Some(text)
}

/// A character spoken as a space inside text: a line break of any kind, or
/// a null character.
fn is_break(c: char) -> bool {
    matches!(
        c,
        '\0' | '\r' | '\n' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

/// The words for one span, as [`spoken_form`] describes, before line breaks
/// become spaces.
fn words_of(
    content: &SegmentContent,
    language: Option<&str>,
    loader: &FluentLanguageLoader,
) -> Option<String> {
    match content {
        SegmentContent::Text(text)
        | SegmentContent::Label(text)
        | SegmentContent::Value(text)
        | SegmentContent::Description(text)
        | SegmentContent::Shortcut(text) => (!text.is_empty()).then(|| text.clone()),
        SegmentContent::Role(role) => Some(role_name(loader, *role)),
        SegmentContent::State(state) => state_name(loader, *state),
        SegmentContent::NegatedState(state) => negated_state_name(loader, *state),
        SegmentContent::Position { position, set_size } => {
            set_size.map(|set_size| position_in_set(loader, *position, set_size))
        }
        SegmentContent::Level(depth) => Some(level(loader, *depth)),
        SegmentContent::Row(row) => Some(cell_row(loader, *row)),
        SegmentContent::Column(column) => Some(cell_column(loader, *column)),
        SegmentContent::Message(message) => {
            let text = message_text(loader, *message);
            (!text.is_empty()).then_some(text)
        }
        SegmentContent::Phrase(phrase) => {
            let text = phrase_text(loader, phrase);
            (!text.is_empty()).then_some(text)
        }
        SegmentContent::Format(format) => {
            let text = format_text(loader, format);
            (!text.is_empty()).then_some(text)
        }
        SegmentContent::Character(text) => character_name(loader, text, language)
            .or_else(|| (!text.is_empty()).then(|| text.clone())),
        SegmentContent::CharacterDescription(text) => character_description(loader, text, language)
            .or_else(|| character_name(loader, text, language))
            .or_else(|| (!text.is_empty()).then(|| text.clone())),
        SegmentContent::Mark(_) | SegmentContent::SpelledCapital(_) => None,
    }
}
