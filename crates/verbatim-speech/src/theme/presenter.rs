//! The theme over an utterance: each segment's words, sounds and voice.

use std::sync::Arc;

use verbatim_audio::Sound;
use verbatim_config::{Indication, SoundVolume, SpellingConfig};
use verbatim_i18n::{
    FluentLanguageLoader, capital_letter, cell_column, cell_row, character_description,
    character_name, format_text, level, message_text, negated_state_name, phrase_text,
    position_in_set, role_name, state_name,
};
use verbatim_model::{Phrase, SegmentContent, SelectionText, TextFormat, Utterance, UtteranceId};
use verbatim_text::{composed, is_capital, is_letter_or_digit};

use super::ActiveTheme;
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
    /// where it stands followed by its words, or the sound alone. A character
    /// spoken on its own is spoken by its name from the character table of its
    /// segment's language ("comma"), or, with no name, as itself; its
    /// description replaces it where one is asked for and the table has one. A
    /// capital letter is told of as [`Output::capital`] says, but for a
    /// shortcut's key. An index mark becomes a mark item where it stands.
    ///
    /// A delayed description is a pause and then the description, or nothing.
    ///
    /// The sequence is text items, or none when nothing is spoken; a
    /// character item for a character spoken as itself, unless `spelling` or
    /// its place has it said as text; a sound item before the words of an
    /// indication that plays one; a raised capital stands between two pitch
    /// changes, the second back to the configured pitch, as do the words of an
    /// indication spoken in a voice style that changes the pitch; an index mark
    /// is a mark item.
    /// The language tag is taken from the first segment that overrides it,
    /// if any.
    #[must_use]
    pub(crate) fn flatten(
        &self,
        utterance: &Utterance,
        id: UtteranceId,
        spelling: SpellingConfig,
        voice: Option<SoundVolume>,
        loader: &FluentLanguageLoader,
    ) -> SpeechSequence {
        let mut out = Output {
            sounds: !utterance.say_all || self.options().sounds_during_say_all,
            items: Vec::new(),
            parts: Vec::new(),
            spelling,
            voice,
            loader,
        };
        for segment in &utterance.segments {
            let language = segment.language.as_deref();
            if let Some((letter, case)) = letter_of(&segment.content, language, loader) {
                match case {
                    Case::Capital => out.capital(self, letter, Mode::Character),
                    Case::Other => out.letter(letter, Mode::Character),
                }
            } else if let Some((before, letter, after)) = selected_capital(&segment.content, loader)
            {
                // `useCharMode=False`, `nvda/source/speech/speech.py` 1390 to
                // 1412.
                out.words(before);
                out.capital(self, letter, Mode::Text);
                out.words(after);
            } else if let SegmentContent::DelayedDescription(text) = &segment.content {
                out.delayed_description(self, text, language);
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
    spelling: SpellingConfig,
    /// The synthesizer's volume, which sounds may follow.
    voice: Option<SoundVolume>,
    /// The words' language.
    loader: &'a FluentLanguageLoader,
}

impl Output<'_> {
    /// Ends a run of spoken groups as one text item. The space that parts them
    /// from a character item before them is in it, since a character has none,
    /// unless they begin with one.
    fn flush(&mut self) {
        let mut text = self.parts.join(" ");
        self.parts.clear();
        if !text.is_empty() {
            if self.after_a_character() && !text.starts_with(char::is_whitespace) {
                text.insert(0, ' ');
            }
            self.items.push(SpeechItem::Text(text));
        }
    }

    fn after_a_character(&self) -> bool {
        matches!(self.items.last(), Some(SpeechItem::Character(_)))
    }

    /// Speaks `letter`, a character's name or itself: as a character item where
    /// it is one letter or digit, `mode` allows it and the user has not turned
    /// it off (`_getSpellingSpeechAddCharMode`, `nvda/source/speech/speech.py`
    /// 367 to 386), and as text otherwise. NVDA has any one character said so.
    /// Here an emoji would lose all but the first word of its name, which NVDA
    /// takes from its own list and Verbatim leaves to the synthesizer. The
    /// space before a character item is in the text beside it.
    fn letter(&mut self, letter: String, mode: Mode) {
        let mut characters = letter.chars();
        match (characters.next(), characters.next(), mode) {
            (Some(one), None, Mode::Character)
                if self.spelling.use_spelling_functionality && is_letter_or_digit(one) =>
            {
                if self.parts.is_empty() {
                    if self.after_a_character() {
                        self.items.push(SpeechItem::Text(" ".to_owned()));
                    }
                } else {
                    let last = self.parts.last_mut();
                    if let Some(last) = last.filter(|last| !last.ends_with(char::is_whitespace)) {
                        last.push(' ');
                    }
                    self.flush();
                }
                self.items.push(SpeechItem::Character(one));
            }
            _ => self.parts.push(letter),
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

    /// Speaks what `say` adds with the pitch changed by `pitch`, or as it is
    /// for 0.
    fn pitched(&mut self, pitch: i32, say: impl FnOnce(&mut Self)) {
        if pitch == 0 {
            say(self);
        } else {
            self.flush();
            self.items.push(SpeechItem::Pitch(pitch));
            say(self);
            self.flush();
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
            self.pitched(active.voice_pitch(&decision.setting), |out| {
                out.words(words);
            });
        }
    }

    /// Speaks a capital letter spoken on its own. The theme's capital
    /// indication says whether speech tells of it, a sound before it does, or
    /// nothing does; the letter itself is content, so it is always spoken.
    /// Where speech does, the letter's pitch is changed by the user's amount,
    /// and it follows the theme's own words for a capital, or else "cap" where
    /// the user has that said, both at the changed pitch
    /// (`_getSpellingCharAddCapNotification`,
    /// `nvda/source/speech/speech.py` 389 to 434).
    fn capital(&mut self, active: &ActiveTheme, letter: String, mode: Mode) {
        let decision = active.decide(Indication::Capital, self.sounds, self.voice);
        if let Some((_, sound)) = decision.sound {
            self.sound(Indication::Capital, sound, decision.gain);
        }
        if !decision.speaks(decision.sound.is_some()) {
            return self.letter(letter, mode);
        }
        let (before, after) = match &decision.setting.words {
            Some(words) => (words.clone(), String::new()),
            None if self.spelling.say_cap_for_capitals => {
                around(&capital_letter(self.loader, PLACE)).unwrap_or_default()
            }
            None => Default::default(),
        };
        let pitch = self.spelling.capital_pitch_change.get().into();
        self.pitched(pitch, |out| {
            out.words(before);
            out.letter(letter, mode);
            out.words(after);
        });
    }

    /// Speaks the description of a character that was just said, after a pause;
    /// one with no description says nothing, the pause neither. A capital's is
    /// at the pitch the letter was said at, where the theme has speech tell of
    /// one, and it is not told of again (`getSingleCharDescription`,
    /// `nvda/source/speech/speech.py` 558 to 594).
    fn delayed_description(&mut self, active: &ActiveTheme, text: &str, language: Option<&str>) {
        let Some(description) = character_description(self.loader, text, language) else {
            return;
        };
        self.flush();
        self.items.push(SpeechItem::Break {
            milliseconds: DESCRIPTION_DELAY_MS,
        });
        let capital = active.decide(Indication::Capital, self.sounds, self.voice);
        let raised = is_capital(text) && capital.speaks(capital.sound.is_some());
        let pitch = self.spelling.capital_pitch_change.get().into();
        self.pitched(if raised { pitch } else { 0 }, |out| out.words(description));
    }
}

/// How long the synthesizer is silent between a character and its description
/// (`getSingleCharDescriptionDelayMS`, `nvda/source/speech/speech.py` 549 to
/// 555).
const DESCRIPTION_DELAY_MS: u32 = 1000;

/// Whether a character's place has it said in the synthesizer's spelling mode,
/// where it has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Character,
    Text,
}

/// Whether a character is told of as a capital.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Capital,
    Other,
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
    let (before, after) = around(&message)?;
    Some((before, composed(letter).into_owned(), after))
}

/// The words of `message` before and after [`PLACE`], without the spaces beside
/// it.
fn around(message: &str) -> Option<(String, String)> {
    let (before, after) = message.split_once(PLACE)?;
    Some((before.trim().to_owned(), after.trim().to_owned()))
}

/// What a span that is one character says, and whether it is told of as a
/// capital: a capital character with no name of its own is, and a capital's
/// description (the description is what is spoken), and a shortcut's key never
/// (`nvda/source/speech/shortcutKeys.py` 86 to 105, `_getKeySpeech`). A
/// character is judged and spoken in its composed form, so "E" with a combining
/// acute accent is the capital "É" (`verbatim_text::is_capital`).
fn letter_of(
    content: &SegmentContent,
    language: Option<&str>,
    loader: &FluentLanguageLoader,
) -> Option<(String, Case)> {
    let case = match content {
        SegmentContent::SpelledCapital(text) => return Some((text.clone(), Case::Capital)),
        SegmentContent::Character(text) => {
            let named = character_name(loader, text, language).is_some();
            let capital = is_capital(text) && !named;
            if capital { Case::Capital } else { Case::Other }
        }
        SegmentContent::CharacterDescription(text) if is_capital(text) => Case::Capital,
        SegmentContent::CharacterDescription(_) | SegmentContent::ShortcutKey(_) => Case::Other,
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
        | SegmentContent::DelayedDescription(_)
        | SegmentContent::Mark(_)
        | SegmentContent::Phrase(_)
        | SegmentContent::Format(_) => return None,
    };
    let words = spoken_form(content, language, loader)?;
    Some((composed(&words).into_owned(), case))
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
        SegmentContent::ShortcutKey(key) => {
            let key = key.to_string();
            Some(character_name(loader, &key, language).unwrap_or(key))
        }
        SegmentContent::CharacterDescription(text) => character_description(loader, text, language)
            .or_else(|| character_name(loader, text, language))
            .or_else(|| (!text.is_empty()).then(|| text.clone())),
        SegmentContent::Mark(_)
        | SegmentContent::SpelledCapital(_)
        | SegmentContent::DelayedDescription(_) => None,
    }
}
