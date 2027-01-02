//! Text segmentation for Verbatim's text model.
//!
//! A vocabulary crate of original code: the rules are Unicode's (UAX 29 for
//! characters, words, and sentences; UAX 11 for terminal cell widths), as
//! ICU4X implements them.
//!
//! - A character is a grapheme cluster ([`graphemes`]): an emoji sequence,
//!   a letter with combining accents, a Hangul syllable, or an Indic
//!   conjunct is one character, and a surrogate pair is never split.
//! - Words ([`Segmenter::words`]) follow Unicode's word rules with ICU's
//!   dictionaries for scripts that do not separate words with spaces
//!   (Chinese, Japanese, Thai, Lao, Khmer, Burmese); the runs of Chinese
//!   characters in Chinese text are divided by the jieba dictionary
//!   segmenter, as NVDA uses cppjieba
//!   (`nvda/source/textUtils/_wordSeg/wordSegStrategy.py` 67 to 95,
//!   `_loadCppJiebaLib`). A run of spaces and
//!   tabs is one segment, so a position anywhere in it belongs to the same
//!   word, as in NVDA.
//! - Sentences ([`Segmenter::sentences`]) follow Unicode's sentence rules.
//! - Speech without pauses ([`last_pause`]) splits text after its last
//!   sentence end, as say-all speaks it.
//! - Pieces ([`Segmenter::piece_end`]) are what a text too long for a
//!   synthesizer is cut into, at the best end within a limit. Their words are
//!   ICU's in Chinese too.
//! - Lines ([`lines`]) end at any line break
//!   ([`is_line_break`]), a carriage return and line feed together being one.
//! - [`cell_width`] is how many terminal cells text takes; [`trim_padding`]
//!   removes a terminal line's trailing padding, whatever whitespace it is.
//! - [`terminal_rows`] is a terminal's memory of its rows and the
//!   alignment of each read against it: what each row of the read is, and
//!   where each row of the last read went.
//! - [`terminal_reading`] is the reading rules on that memory: what is
//!   spoken of each read, each key and the quiet period, as a state machine
//!   driven by inputs with times.
//!
//! Offsets are byte offsets into the UTF-8 string given. Positions in a
//! provider's own units (UTF-16 code units, text ranges) are converted at
//! the outpost, never here.
//!
//! Tier: vocabulary, of original code; it never touches a Windows API. Start reading at `lib.rs`'s module list, then `terminal_rows` and `terminal_reading`.
//!
//! - ICU4X's compiled data is built into the binary; the jieba dictionary is loaded the first time `WordRules::Chinese` meets two Chinese characters together, and kept for the life of the process.
//! - The terminal reading rules are a state machine driven by inputs with times, so a replay reproduces every decision.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

use std::borrow::Cow;
use std::ops::Range;
use std::sync::OnceLock;

use icu_locale_core::LanguageIdentifier;
use icu_normalizer::ComposingNormalizerBorrowed;
use icu_properties::CodePointMapData;
use icu_properties::props::{GeneralCategory, GeneralCategoryGroup, Script};
use icu_segmenter::options::{
    SentenceBreakInvariantOptions, WordBreakInvariantOptions, WordBreakOptions,
};
use icu_segmenter::{GraphemeClusterSegmenter, SentenceSegmenter, WordSegmenter};
use jieba_rs::Jieba;

mod pieces;
pub mod terminal_reading;
pub mod terminal_rows;

/// The characters just before and at the byte offset `offset` of `line`,
/// each a grapheme cluster: what a caret key's wait compares before and
/// after the key, so that a key that changes only the characters beside the
/// caret counts as its effect (`docs/parity/text.md`, "What counts as a caret key's evidence").
#[must_use]
pub fn beside(line: &str, offset: u32) -> (Option<&str>, Option<&str>) {
    // An offset past what a string can hold is past the line's end.
    let offset = usize::try_from(offset).unwrap_or(usize::MAX);
    let offset = floor_boundary(line, offset);
    let (before, after) = line.split_at(offset);
    let last = graphemes(before).pop();
    let next = graphemes(after).into_iter().next();
    (
        last.and_then(|range| before.get(range)),
        next.and_then(|range| after.get(range)),
    )
}

/// The grapheme clusters of `text`, each as its byte range, in order.
#[must_use]
pub fn graphemes(text: &str) -> Vec<Range<usize>> {
    ranges(GraphemeClusterSegmenter::new().segment_str(text))
}

/// The byte range of the grapheme cluster containing `offset`, or `None`
/// when `offset` is at or past the end.
#[must_use]
pub fn grapheme_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let mut start = 0;
    for end in GraphemeClusterSegmenter::new().segment_str(text) {
        if end > offset {
            return Some(start..end);
        }
        start = end;
    }
    None
}

/// How many terminal cells `text` takes: two for each wide character (East
/// Asian Width wide or fullwidth, such as Chinese, Japanese, and Korean
/// characters), none for combining marks, one otherwise.
#[must_use]
pub fn cell_width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// `line` without its trailing padding: every trailing character with
/// Unicode's `White_Space` property, whatever the language, so a terminal
/// line padded to the window's width reads as its text. Spaces inside the
/// line are kept.
#[must_use]
pub fn trim_padding(line: &str) -> &str {
    // A terminal pads with ASCII spaces, so those are dropped eight bytes at
    // a time and other ASCII white space a byte at a time; only a
    // non-ASCII character then needs its property looked up.
    let mut bytes = line.as_bytes();
    while let Some(head) = bytes.strip_suffix(&[b' '; 8]) {
        bytes = head;
    }
    while let [head @ .., b' ' | b'\t'..=b'\r'] = bytes {
        bytes = head;
    }
    // Only ASCII bytes went, so what is left ends at a character boundary.
    let rest = line.get(..bytes.len()).unwrap_or(line);
    match bytes.last() {
        None => "",
        Some(last) if last.is_ascii() => rest,
        Some(_) => rest.trim_end_matches(char::is_whitespace),
    }
}

/// `text` without white space, as a terminal's lines are compared.
pub(crate) fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Whether a terminal line `new` only lost text from `old`: compared
/// without spaces, `old` contains it and is longer.
pub(crate) fn lost_text(old: &str, new: &str) -> bool {
    let (old, new) = (squeezed(old), squeezed(new));
    old.len() > new.len() && old.contains(&new)
}

/// `text` in Unicode's composed normal form (NFC): a letter typed or
/// stored as a base letter and a combining accent ("E" and U+0301) becomes
/// the precomposed letter ("É") where Unicode has one, so a character is
/// named and its case found the same way however it was written.
#[must_use]
pub fn composed(text: &str) -> Cow<'_, str> {
    ComposingNormalizerBorrowed::new_nfc().normalize(text)
}

/// The one character `text` is said as, if it is one: as it is written, or once
/// composed in the compatibility form (NFKC), so that a letter and the accent
/// after it are one. It is NVDA's test of what is spelled
/// (`nvda/source/speech/speech.py` 1755 to 1762), and the character it then
/// spells (487 to 492).
#[must_use]
pub fn one_character(text: &str) -> Option<char> {
    let only = |text: &str| {
        let mut characters = text.chars();
        characters.next().filter(|_| characters.next().is_none())
    };
    only(text).or_else(|| only(&ComposingNormalizerBorrowed::new_nfkc().normalize(text)))
}

/// Whether the grapheme cluster `grapheme` is a capital, raised in pitch
/// when it is spoken on its own: in its composed form ([`composed`]) some
/// code point is uppercase and none is lowercase, so a capital with
/// accents that have no precomposed form is still a capital.
#[must_use]
pub fn is_capital(grapheme: &str) -> bool {
    let grapheme = composed(grapheme);
    grapheme.chars().any(char::is_uppercase) && !grapheme.chars().any(char::is_lowercase)
}

/// Whether the grapheme cluster `grapheme` belongs in a word: every code
/// point in it is a letter, a mark, or a number by its general category,
/// or the zero-width non-joiner or joiner, which shape the letters around
/// them. So a virama, a Thai tone mark, or a Persian zero-width non-joiner
/// typed on its own continues the word it is typed into.
#[must_use]
pub fn is_word_grapheme(grapheme: &str) -> bool {
    let categories = CodePointMapData::<GeneralCategory>::new();
    let word = GeneralCategoryGroup::Letter
        .union(GeneralCategoryGroup::Mark)
        .union(GeneralCategoryGroup::Number);
    !grapheme.is_empty()
        && grapheme
            .chars()
            .all(|c| matches!(c, '\u{200C}' | '\u{200D}') || word.contains(categories.get(c)))
}

/// Whether `c` is a letter, a mark or a number by its Unicode general
/// category.
#[must_use]
pub fn is_letter_mark_or_number(c: char) -> bool {
    let word = GeneralCategoryGroup::Letter
        .union(GeneralCategoryGroup::Mark)
        .union(GeneralCategoryGroup::Number);
    word.contains(CodePointMapData::<GeneralCategory>::new().get(c))
}

/// Whether `c` is a letter or a decimal digit by its Unicode general category.
/// So "ª" and an ideograph are, and "²", "①", a mark on its own and an emoji
/// are not.
#[must_use]
pub fn is_letter_or_digit(c: char) -> bool {
    let category = CodePointMapData::<GeneralCategory>::new().get(c);
    category == GeneralCategory::DecimalNumber || GeneralCategoryGroup::Letter.contains(category)
}

/// Whether `c` is a bidirectional formatting character: the left-to-right
/// and right-to-left marks, the embeddings and overrides with the pop that
/// ends them, and the isolates with theirs. They order text on screen and
/// have nothing to say.
#[must_use]
pub fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// The largest character boundary of `text` at or before `offset`: where a
/// position held from an earlier read of a text that may have changed
/// since falls in the text read now.
#[must_use]
pub fn floor_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        // Never below 0, which is always a boundary.
        offset = offset.saturating_sub(1);
    }
    offset
}

/// Removes every bidirectional formatting character ([`is_bidi_control`])
/// from `text`, as an application's names and values are read: File
/// Explorer's dates and the clock put left-to-right marks between their
/// numbers.
pub fn strip_bidi_controls(text: &mut String) {
    if text.contains(is_bidi_control) {
        text.retain(|c| !is_bidi_control(c));
    }
}

/// Whether `c` separates words as white space does: a character with
/// Unicode's `White_Space` property, or the zero-width space or the
/// zero-width no-break space (the byte order mark), which have no width but
/// mark a word break, as Khmer, Thai, and Burmese text uses them.
#[must_use]
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200B}' | '\u{FEFF}')
}

/// Whether `c` ends a line: a carriage return, a line feed, the vertical
/// tab, the form feed, the next-line control, or Unicode's line or
/// paragraph separator. A carriage return on its own is a line break, as
/// Windows 11 Notepad's text gives it; a carriage return followed by a line
/// feed is one break ([`lines`]).
#[must_use]
pub fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\r' | '\n' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

/// The lines of `text`, each as the byte range of its content without the
/// break that ends it, in order. A carriage return followed by a line feed
/// is one break; any other [`is_line_break`] character is a break of its
/// own, so two in a row end an empty line. Text that ends with a break has
/// an empty last line after it, and empty text is one empty line.
#[must_use]
pub fn lines(text: &str) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if !is_line_break(c) {
            continue;
        }
        lines.push(start..index);
        start = index.saturating_add(c.len_utf8());
        if c == '\r' && chars.next_if(|&(_, next)| next == '\n').is_some() {
            start = start.saturating_add(1);
        }
    }
    lines.push(start..text.len());
    lines
}

/// Which word segmentation to use for a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordRules {
    /// Unicode's word rules with ICU's dictionaries for scripts written
    /// without spaces.
    Unicode,
    /// Unicode's word rules, with each run of Chinese characters divided by
    /// the jieba dictionary segmenter.
    Chinese,
}

impl WordRules {
    /// The rules for text in `language` (a BCP 47 tag such as `zh-CN`, or
    /// `None` when unknown): Chinese for Chinese, and for unknown text that
    /// contains Chinese characters and no Japanese kana; Unicode otherwise.
    /// Japanese written with kanji has kana too, so it stays with Unicode's
    /// rules and ICU's Japanese dictionary.
    #[must_use]
    pub fn for_text(text: &str, language: Option<&str>) -> Self {
        let chinese = if let Some(tag) = language {
            let primary = tag.split(['-', '_']).next().unwrap_or("");
            primary.eq_ignore_ascii_case("zh")
        } else {
            text.chars().any(is_han) && !text.chars().any(is_kana)
        };
        if chinese {
            Self::Chinese
        } else {
            Self::Unicode
        }
    }
}

/// Word and sentence segmentation. Building it is cheap; the jieba
/// dictionary is loaded the first time a run of Chinese characters is
/// divided, and kept for the life of the process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Segmenter {
    _private: (),
}

impl Segmenter {
    /// A segmenter.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The segments of `text` by `rules`, each as its byte range, in order,
    /// covering the whole text: words, the punctuation between them, and
    /// whitespace, with each run of whitespace merged into one segment. None
    /// starts inside a grapheme cluster.
    #[must_use]
    pub fn words(&self, text: &str, rules: WordRules) -> Vec<Range<usize>> {
        self.words_in(text, rules, None)
    }

    /// [`words`](Self::words) for text in `language` (a BCP 47 tag, or
    /// `None` when unknown): Unicode's rules take the language's tailoring
    /// where ICU has one, so in Finnish or Swedish a colon inside a word
    /// ("EU:n") does not break it.
    #[must_use]
    pub fn words_in(
        &self,
        text: &str,
        rules: WordRules,
        language: Option<&str>,
    ) -> Vec<Range<usize>> {
        let boundaries = match rules {
            WordRules::Unicode => unicode_boundaries(text, language),
            WordRules::Chinese => chinese_boundaries(text, language),
        };
        // Both dictionaries cut an ideograph from a mark on it, such as its
        // variation selector, which Unicode's rules keep together (UAX 29,
        // WB4).
        let clusters: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
        let whole = |offset: &usize| clusters.binary_search(offset).is_ok();
        merge_whitespace_runs(text, ranges(boundaries.into_iter().filter(whole)))
    }

    /// The byte range of the word segment containing `offset` ([`words`](Self::words)),
    /// or `None` when `offset` is at or past the end.
    #[must_use]
    pub fn word_at(&self, text: &str, offset: usize, rules: WordRules) -> Option<Range<usize>> {
        self.words(text, rules)
            .into_iter()
            .find(|range| range.contains(&offset))
    }

    /// The sentences of `text`, each as its byte range, in order.
    #[must_use]
    pub fn sentences(&self, text: &str) -> Vec<Range<usize>> {
        ranges(SentenceSegmenter::new(SentenceBreakInvariantOptions::default()).segment_str(text))
    }
}

/// Where `text` splits for speech without pauses: the byte offset just
/// past its last sentence end and the white space after it, or `None` when
/// it has no sentence end. Say-all speaks the text before the offset now and holds back
/// the rest to speak with what follows it, as NVDA's say-all does
/// (`nvda/source/speech/speechWithoutPauses.py` 32 to 35, `re_last_pause`,
/// and 139 to 178, `SpeechWithoutPauses._getSpeech`).
///
/// A sentence end is a full stop, exclamation mark or question mark that
/// directly follows a character that is neither white space nor one of
/// those marks, with at most one closing quotation mark, apostrophe or
/// parenthesis ([`is_closing`]) after it, and then white space or the end
/// of the text. No other script's mark ends a sentence, so Chinese text
/// with no space after its ideographic full stop does not split. There is
/// no list of abbreviations: "Dr. Smith" splits after "Dr. ". A decimal
/// point is followed by a numeral, and the last full stop of an ellipsis
/// follows another, so neither is a sentence end.
#[must_use]
pub fn last_pause(text: &str) -> Option<usize> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    (1..chars.len()).rev().find_map(|index| {
        let &(_, mark) = chars.get(index)?;
        let &(_, before) = chars.get(index.checked_sub(1)?)?;
        if !is_sentence_end(mark) || is_pause_space(before) || is_sentence_end(before) {
            return None;
        }
        let mut next = index.saturating_add(1);
        if chars.get(next).is_some_and(|&(_, c)| is_closing(c)) {
            next = next.saturating_add(1);
        }
        if chars.get(next).is_some_and(|&(_, c)| !is_pause_space(c)) {
            return None;
        }
        while chars.get(next).is_some_and(|&(_, c)| is_pause_space(c)) {
            next = next.saturating_add(1);
        }
        Some(chars.get(next).map_or(text.len(), |&(offset, _)| offset))
    })
}

/// Whether `c` ends a sentence: a full stop, exclamation mark, or question
/// mark.
fn is_sentence_end(c: char) -> bool {
    matches!(c, '.' | '!' | '?')
}

/// Whether `c` may close a sentence after its end: a straight or right
/// double quotation mark, a straight apostrophe or right single quotation
/// mark, or a closing parenthesis.
fn is_closing(c: char) -> bool {
    matches!(c, '"' | '\'' | '\u{201D}' | '\u{2019}' | ')')
}

/// Whether `c` is white space as speech without pauses counts it: Unicode's
/// white space and the four information separators, U+001C to U+001F,
/// which Python's `\s` also matches, so that the rule ends sentences where
/// NVDA's expression does.
fn is_pause_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1C}'..='\u{1F}')
}

/// The boundaries of `text` by Unicode's word rules with ICU's dictionaries,
/// tailored for `language` when the tag parses and ICU has a tailoring for
/// it.
fn unicode_boundaries(text: &str, language: Option<&str>) -> Vec<usize> {
    let locale =
        language.and_then(|tag| LanguageIdentifier::try_from_str(&tag.replace('_', "-")).ok());
    if let Some(locale) = &locale {
        let mut options = WordBreakOptions::default();
        options.content_locale = Some(locale);
        if let Ok(segmenter) = WordSegmenter::try_new_auto(options) {
            return segmenter.as_borrowed().segment_str(text).collect();
        }
    }
    WordSegmenter::new_auto(WordBreakInvariantOptions::default())
        .segment_str(text)
        .collect()
}

/// The boundaries of `text` by Unicode's word rules, except between two
/// Chinese characters, where they are jieba's. jieba is given the Chinese
/// alone, because it cuts most other scripts into single characters.
fn chinese_boundaries(text: &str, language: Option<&str>) -> Vec<usize> {
    let between_chinese = |offset: usize| {
        text.split_at_checked(offset)
            .is_some_and(|(before, after)| before.ends_with(is_han) && after.starts_with(is_han))
    };
    let mut boundaries = unicode_boundaries(text, language);
    boundaries.retain(|&offset| !between_chinese(offset));
    let mut start: usize = 0;
    // Each part is a run of Chinese characters, which may be empty, and the
    // one other character after it.
    for part in text.split_inclusive(|c| !is_han(c)) {
        let run = part.trim_end_matches(|c| !is_han(c));
        if run.chars().nth(1).is_some() {
            let words = jieba().cut(run, true).into_iter().skip(1);
            boundaries.extend(words.map(|word| start.saturating_add(word.byte_start)));
        }
        start = start.saturating_add(part.len());
    }
    boundaries.sort_unstable();
    boundaries
}

/// The shared jieba segmenter, with its built-in dictionary.
fn jieba() -> &'static Jieba {
    static JIEBA: OnceLock<Jieba> = OnceLock::new();
    JIEBA.get_or_init(Jieba::new)
}

/// Consecutive boundaries as ranges: a segmenter's boundaries start at 0
/// and end at the text's length.
fn ranges(boundaries: impl Iterator<Item = usize>) -> Vec<Range<usize>> {
    let boundaries: Vec<usize> = boundaries.collect();
    boundaries
        .iter()
        .zip(boundaries.iter().skip(1))
        .map(|(&start, &end)| start..end)
        .filter(|range| !range.is_empty())
        .collect()
}

/// `segments` with each run of adjacent white-space-only segments
/// ([`is_space`]) merged into one, so spaces and tabs together are a
/// single segment.
fn merge_whitespace_runs(text: &str, segments: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let is_space = |range: &Range<usize>| {
        text.get(range.clone())
            .is_some_and(|segment| segment.chars().all(is_space))
    };
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(segments.len());
    for segment in segments {
        match merged.last_mut() {
            Some(last) if last.end == segment.start && is_space(last) && is_space(&segment) => {
                last.end = segment.end;
            }
            _ => merged.push(segment),
        }
    }
    merged
}

/// Whether `c` is a Han character, by its Unicode script: the CJK Unified
/// Ideographs and every extension, those outside the Basic Multilingual
/// Plane included, and the compatibility ideographs.
fn is_han(c: char) -> bool {
    CodePointMapData::<Script>::new().get(c) == Script::Han
}

/// Whether `c` is Japanese kana: Hiragana or Katakana by its Unicode
/// script, or the prolonged sound mark and the other marks the two share.
fn is_kana(c: char) -> bool {
    matches!(
        CodePointMapData::<Script>::new().get(c),
        Script::Hiragana | Script::Katakana
    ) || matches!(c, '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts<'a>(text: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
        ranges.iter().map(|range| &text[range.clone()]).collect()
    }

    /// `text` split where speech without pauses splits it.
    fn split(text: &str) -> Option<(&str, &str)> {
        last_pause(text).map(|offset| text.split_at(offset))
    }

    #[test]
    fn a_line_splits_after_its_last_sentence_end() {
        assert_eq!(
            split("written in Rust. It is informed by NVDA"),
            Some(("written in Rust. ", "It is informed by NVDA"))
        );
        // Only the last sentence end splits; the whitespace after it,
        // however long, goes before the split.
        assert_eq!(split("One. Two!  Three"), Some(("One. Two!  ", "Three")));
        assert_eq!(split("Is it?\tYes"), Some(("Is it?\t", "Yes")));
        // A sentence end at the end of the text leaves nothing after it.
        assert_eq!(split("It ends here."), Some(("It ends here.", "")));
        assert_eq!(split("It ends here.  "), Some(("It ends here.  ", "")));
        assert_eq!(split("no sentence end"), None);
        assert_eq!(split(""), None);
    }

    #[test]
    fn abbreviations_split_and_decimals_do_not() {
        // No list of abbreviations: each is a sentence end.
        assert_eq!(split("Ask Dr. Smith"), Some(("Ask Dr. ", "Smith")));
        assert_eq!(split("say e.g. this"), Some(("say e.g. ", "this")));
        // A decimal point is followed by a numeral.
        assert_eq!(split("pi is 3.14 or so"), None);
        assert_eq!(split("It is 3.5. Then"), Some(("It is 3.5. ", "Then")));
    }

    #[test]
    fn a_mark_needs_a_word_before_it() {
        // An ellipsis's last full stop follows another.
        assert_eq!(split("wait... and see"), None);
        assert_eq!(split("Really?! Yes"), None);
        // A mark after whitespace, or opening the text, is no sentence end.
        assert_eq!(split("a . b"), None);
        assert_eq!(split(". b"), None);
    }

    #[test]
    fn one_closing_character_may_follow_the_mark() {
        assert_eq!(
            split("He said \"stop.\" Then"),
            Some(("He said \"stop.\" ", "Then"))
        );
        assert_eq!(split("(see above.) Then"), Some(("(see above.) ", "Then")));
        assert_eq!(
            split("It\u{2019}s \u{2018}done.\u{2019} Then"),
            Some(("It\u{2019}s \u{2018}done.\u{2019} ", "Then"))
        );
        // Two closing characters are not a sentence end.
        assert_eq!(split("(he said \"stop.\") Then"), None);
    }

    #[test]
    fn only_full_stops_exclamation_and_question_marks_end_sentences() {
        // The capture `tests/fixtures/captures/b12-say-all.jsonl`, step 2:
        // say-all by line speaks "你好。再见" and the next line, "谢谢", as one
        // utterance, since the ideographic full stop ends no sentence.
        assert_eq!(split("\u{4F60}\u{597D}\u{3002}\u{518D}\u{89C1}"), None);
        assert_eq!(split("\u{597D}\u{5417}\u{FF1F}\u{8C22}"), None);
        assert_eq!(split("\u{0939}\u{0948}\u{0964} \u{0905}\u{092C}"), None);
        // Guillemets and German quotation marks do not close a sentence.
        assert_eq!(split("\u{00AB}Oui.\u{00BB} Puis"), None);
    }

    #[test]
    fn an_information_separator_is_white_space() {
        // Python's `\s` matches U+001C to U+001F, Rust's `is_whitespace`
        // does not.
        assert_eq!(split("Done.\u{1F}Next"), Some(("Done.\u{1F}", "Next")));
        assert_eq!(split("a\u{1C}. b"), None);
    }

    /// A user-perceived character is one cluster, however many code points
    /// make it: an emoji sequence (a woman technologist with a skin tone,
    /// four joined), an emoji with a skin tone and the flag after it, a letter
    /// with a combining accent, a Hangul syllable of jamo, and a Devanagari
    /// conjunct ("ksha": ka, virama, ssa).
    #[test]
    fn a_character_of_several_code_points_is_one_cluster() {
        let emoji = "\u{1F469}\u{1F3FD}\u{200D}\u{1F4BB}";
        let hangul = "\u{1100}\u{1161}\u{11A8}";
        let ksha = "\u{915}\u{94D}\u{937}";
        let (thumb, flag) = ("\u{1F44D}\u{1F3FD}", "\u{1F1FA}\u{1F1F8}");
        let cases: [(String, Vec<&str>); 5] = [
            (format!("a{emoji}b"), vec!["a", emoji, "b"]),
            (format!("{thumb}{flag}"), vec![thumb, flag]),
            ("e\u{301}x".to_owned(), vec!["e\u{301}", "x"]),
            (hangul.to_owned(), vec![hangul]),
            (ksha.to_owned(), vec![ksha]),
        ];
        for (text, clusters) in cases {
            assert_eq!(texts(&text, &graphemes(&text)), clusters, "{text:?}");
        }
    }

    #[test]
    fn grapheme_at_finds_the_cluster_around_an_offset() {
        let text = "ae\u{301}b";
        assert_eq!(grapheme_at(text, 2), Some(1..4));
        assert_eq!(grapheme_at(text, text.len()), None);
    }

    #[test]
    fn every_kind_of_line_break_ends_a_line() {
        for text in [
            "alpha\r\nbeta",
            "alpha\rbeta",
            "alpha\nbeta",
            "alpha\u{B}beta",
            "alpha\u{C}beta",
            "alpha\u{85}beta",
            "alpha\u{2028}beta",
            "alpha\u{2029}beta",
        ] {
            assert_eq!(texts(text, &lines(text)), ["alpha", "beta"], "{text:?}");
        }
        // A carriage return and a line feed the other way round are two
        // breaks, with an empty line between them.
        let text = "a\n\rb";
        assert_eq!(texts(text, &lines(text)), ["a", "", "b"]);
        // Text ending in a break has an empty last line; empty text is one
        // empty line.
        let text = "gamma\rdelta\r";
        assert_eq!(texts(text, &lines(text)), ["gamma", "delta", ""]);
        assert_eq!(texts("", &lines("")), [""]);
    }

    #[test]
    fn a_run_of_spaces_and_tabs_is_one_segment() {
        let segmenter = Segmenter::new();
        let text = "a \t  b";
        let words = segmenter.words(text, WordRules::Unicode);
        assert_eq!(texts(text, &words), ["a", " \t  ", "b"]);
        // Every offset in the run gives the same segment.
        for offset in 1..5 {
            assert_eq!(
                segmenter.word_at(text, offset, WordRules::Unicode),
                Some(1..5)
            );
        }
    }

    #[test]
    fn chinese_words_come_from_the_dictionary() {
        let segmenter = Segmenter::new();
        let text = "我们中出了一个叛徒";
        let rules = WordRules::for_text(text, None);
        assert_eq!(rules, WordRules::Chinese);
        // The dictionary's words, with the two characters it has no word
        // for joined by jieba's hidden Markov model, which the segmenter
        // turns on.
        assert_eq!(
            texts(text, &segmenter.words(text, rules)),
            ["我们", "中出", "了", "一个", "叛徒"]
        );
    }

    #[test]
    fn only_the_chinese_of_a_mixed_line_comes_from_the_dictionary() {
        let segmenter = Segmenter::new();
        for (text, words) in [
            ("Привет мир 中国", &["Привет", " ", "мир", " ", "中国"][..]),
            ("café 你好 naïve", &["café", " ", "你好", " ", "naïve"]),
            ("don't 你好", &["don't", " ", "你好"]),
            ("3,000 元", &["3,000", " ", "元"]),
            (
                "서울에서 만나요 中國",
                &["서울에서", " ", "만나요", " ", "中國"],
            ),
            ("שלום 我们今天去", &["שלום", " ", "我们", "今天", "去"]),
            // Touching Chinese, with no space between.
            ("用Windows系统", &["用", "Windows", "系统"]),
            ("第3章", &["第", "3", "章"]),
            // A letter and its combining accent, an emoji of two joined, and
            // an ideograph with its variation selector stay whole.
            ("e\u{301}a 你好", &["e\u{301}a", " ", "你好"]),
            (
                "你好\u{1F469}\u{200D}\u{1F4BB}今天",
                &["你好", "\u{1F469}\u{200D}\u{1F4BB}", "今天"],
            ),
            ("葛\u{E0100}今天", &["葛\u{E0100}", "今天"]),
            // A tone mark, whose script is Chinese too.
            ("中\u{302A}国今天", &["中\u{302A}", "国", "今天"]),
            // An ideograph stays whole under Unicode's rules too, beside kana.
            ("葛\u{E0100}の", &["葛\u{E0100}", "の"]),
        ] {
            let rules = WordRules::for_text(text, None);
            assert_eq!(texts(text, &segmenter.words(text, rules)), words);
        }
    }

    #[test]
    fn thai_words_are_found_without_spaces() {
        let segmenter = Segmenter::new();
        // "Hello" and "world" in Thai, written without a space: "hello",
        // then "world" as "people" and "world".
        let text = "สวัสดีชาวโลก";
        assert_eq!(
            texts(text, &segmenter.words(text, WordRules::Unicode)),
            ["สวัสดี", "ชาว", "โลก"]
        );
    }

    #[test]
    fn japanese_with_kana_keeps_unicode_rules() {
        assert_eq!(
            WordRules::for_text("日本語を話す", None),
            WordRules::Unicode
        );
        assert_eq!(
            WordRules::for_text("anything", Some("zh-TW")),
            WordRules::Chinese
        );
        assert_eq!(WordRules::for_text("中文", Some("ja")), WordRules::Unicode);
        // Han outside the Basic Multilingual Plane (Extension B) is Han.
        assert_eq!(
            WordRules::for_text("\u{20000}\u{20001}", None),
            WordRules::Chinese
        );
        // Japanese kana outside the main blocks, half-width katakana.
        assert_eq!(
            WordRules::for_text("東京\u{FF83}\u{FF9E}", None),
            WordRules::Unicode
        );
    }

    #[test]
    fn a_language_tailors_the_word_rules() {
        let segmenter = Segmenter::new();
        let text = "EU:n";
        assert_eq!(
            texts(text, &segmenter.words_in(text, WordRules::Unicode, None)),
            ["EU", ":", "n"]
        );
        // In Finnish and Swedish a colon joins a word to its ending.
        for language in ["fi", "sv_SE"] {
            assert_eq!(
                texts(
                    text,
                    &segmenter.words_in(text, WordRules::Unicode, Some(language))
                ),
                ["EU:n"],
                "{language}"
            );
        }
        // A language with no tailoring, or a tag that does not parse,
        // takes Unicode's rules.
        for language in ["en", "not a tag"] {
            assert_eq!(
                texts(
                    text,
                    &segmenter.words_in(text, WordRules::Unicode, Some(language))
                ),
                ["EU", ":", "n"],
                "{language}"
            );
        }
    }

    #[test]
    fn wide_characters_take_two_cells() {
        assert_eq!(cell_width("ab"), 2);
        assert_eq!(cell_width("中文"), 4);
        assert_eq!(cell_width("e\u{301}"), 1);
    }

    #[test]
    fn capitals_are_found_in_composed_form() {
        assert_eq!(composed("E\u{301}"), "\u{C9}");
        assert!(is_capital("E\u{301}"));
        assert!(is_capital("\u{C9}"));
        // A capital A with a dot below and an acute: composed, the acute
        // stays a combining mark, which has no case.
        assert!(is_capital("A\u{323}\u{301}"));
        assert!(!is_capital("e\u{301}"));
        assert!(!is_capital("7"));
        assert!(!is_capital(","));
    }

    /// As it is written, or once composed: a letter and its accent, and a
    /// half-width kana and its voicing mark, which only the compatibility form
    /// makes one.
    #[test]
    fn a_text_is_one_character_as_written_or_once_composed() {
        for (text, one) in [
            ("a", Some('a')),
            ("\u{FB01}", Some('\u{FB01}')),
            ("E\u{301}", Some('\u{C9}')),
            ("\u{FF76}\u{FF9E}", Some('\u{30AC}')),
            ("x\u{302}", None),
            ("ab", None),
            ("", None),
        ] {
            assert_eq!(one_character(text), one, "{text:?}");
        }
    }

    #[test]
    fn a_zero_width_space_is_white_space() {
        let segmenter = Segmenter::new();
        let text = "ក\u{200B}ខ \u{FEFF}គ";
        assert_eq!(
            texts(text, &segmenter.words(text, WordRules::Unicode)),
            ["ក", "\u{200B}", "ខ", " \u{FEFF}", "គ"]
        );
    }

    #[test]
    fn letters_marks_numbers_and_joiners_are_word_characters() {
        for grapheme in [
            "a", "É", "7", "\u{94D}", "\u{E48}", "\u{200C}", "\u{200D}", "ก่",
        ] {
            assert!(is_word_grapheme(grapheme), "{grapheme:?}");
        }
        for grapheme in [" ", ",", "\t", "-", "😀", ""] {
            assert!(!is_word_grapheme(grapheme), "{grapheme:?}");
        }
    }

    #[test]
    fn a_letter_or_a_digit_is_one_by_its_general_category() {
        for c in ['a', 'É', '7', '٣', 'ª', 'ʰ', '中', '한', 'あ'] {
            assert!(is_letter_or_digit(c), "{c:?}");
        }
        for c in [
            '①', '²', '½', 'Ⅳ', 'Ⓐ', '\u{301}', '\u{200D}', '『', '™', '😀', '❤', '👍', ',', ' ',
        ] {
            assert!(!is_letter_or_digit(c), "{c:?}");
        }
    }

    /// A letter, a mark or a number is one by its general category, and a
    /// space or a punctuation mark is none.
    #[test]
    fn general_categories_class_letters_marks_and_numbers() {
        for c in ['a', '\u{301}', '7', '\u{0E01}'] {
            assert!(is_letter_mark_or_number(c), "{c:?}");
        }
        for c in [' ', '\u{A0}', '\u{2028}', '\u{2029}', '-', '\t', '\u{200D}'] {
            assert!(!is_letter_mark_or_number(c), "{c:?}");
        }
    }

    #[test]
    fn bidirectional_formatting_characters_are_stripped() {
        let mut date = "\u{200E}08/\u{200E}10/\u{200E}2026".to_owned();
        strip_bidi_controls(&mut date);
        assert_eq!(date, "08/10/2026");
        let mut text = "\u{202B}a\u{202C}\u{2067}b\u{2069}\u{200F}".to_owned();
        strip_bidi_controls(&mut text);
        assert_eq!(text, "ab");
    }

    #[test]
    fn padding_is_trimmed_whatever_its_whitespace() {
        assert_eq!(trim_padding("output line 13        "), "output line 13");
        assert_eq!(trim_padding("a b\u{3000}\u{3000}\t"), "a b");
        assert_eq!(trim_padding("   "), "");
    }
}
