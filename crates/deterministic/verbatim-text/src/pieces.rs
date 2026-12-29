//! Where a text too long for a synthesizer to be given whole is cut.

use std::num::NonZeroUsize;

use crate::{Segmenter, WordRules, graphemes, is_letter_mark_or_number, is_space};

impl Segmenter {
    /// The byte offset at which the first piece of `text`, of at most
    /// `limit` characters (Unicode scalar values), ends, or `None` where
    /// `text` is no longer than that. `language` is its BCP 47 tag, when
    /// known.
    ///
    /// The piece ends at the last sentence end within the limit, else the
    /// last clause end, else the last word's, else at the limit, moved back
    /// to a character's boundary ([`graphemes`]); a character longer than the
    /// limit is cut there, so a piece is never empty. The spaces after a
    /// cut go with the piece before. A clause ends at a comma, semicolon or
    /// colon followed by white space, or at its full-width form.
    ///
    /// Only the characters up to the limit are looked at, and the one after
    /// it, which says whether a character ends there. What the last sentence
    /// or word range among them is ends with them and not in the text, so it
    /// gives no cut.
    #[must_use]
    pub fn piece_end(
        &self,
        text: &str,
        limit: NonZeroUsize,
        language: Option<&str>,
    ) -> Option<usize> {
        let (end, next) = text.char_indices().nth(limit.get())?;
        let window = text.get(..end)?;
        let through_next = text.get(..end.saturating_add(next.len_utf8()))?;
        self.sentence_cut(window)
            .or_else(|| clause_cut(window))
            .or_else(|| self.word_cut(window, language))
            .or_else(|| character_cut(through_next, end))
            .or(Some(end))
    }

    /// Past the last sentence end in `window` and the spaces after it.
    fn sentence_cut(&self, window: &str) -> Option<usize> {
        let last = self.sentences(window).pop()?;
        (last.start > 0).then(|| past_spaces(window, last.start))
    }

    /// The last start of a word in `window` that follows white space or
    /// another word directly, as in Chinese; else the last that follows
    /// punctuation, as in a path or a time. The words are ICU's in Chinese
    /// too, where they are elsewhere jieba's: its dictionary took 80 ms to
    /// load, on the thread that speaks (Claude, 2026-12-23).
    fn word_cut(&self, window: &str, language: Option<&str>) -> Option<usize> {
        let words = self.words_in(window, WordRules::Unicode, language);
        let last = |follows: fn(char) -> bool| {
            words.iter().rev().map(|word| word.start).find(|&at| {
                let before = window.get(..at).and_then(|text| text.chars().next_back());
                let after = window.get(at..).and_then(|text| text.chars().next());
                matches!((before, after), (Some(before), Some(after)) if !is_space(after)
                    && (is_space(before) || (is_letter_mark_or_number(after) && follows(before))))
            })
        };
        last(is_letter_mark_or_number).or_else(|| last(|_| true))
    }
}

/// Past the last clause end in `window` and the spaces after it.
fn clause_cut(window: &str) -> Option<usize> {
    window.char_indices().rev().find_map(|(at, mark)| {
        let after = at.saturating_add(mark.len_utf8());
        let ends = match mark {
            ',' | ';' | ':' => window.get(after..)?.starts_with(is_space),
            '\u{FF0C}' | '\u{FF1B}' | '\u{FF1A}' => true,
            _ => false,
        };
        ends.then(|| past_spaces(window, after))
    })
}

/// The last boundary between characters of `text` at or before `end`, and
/// after its start.
fn character_cut(text: &str, end: usize) -> Option<usize> {
    let ends = graphemes(text).into_iter().map(|character| character.end);
    ends.take_while(|at| *at <= end).last()
}

/// `at`, moved past the white space there.
fn past_spaces(text: &str, at: usize) -> usize {
    let rest = text.get(at..).unwrap_or_default();
    let spaces = rest
        .len()
        .saturating_sub(rest.trim_start_matches(is_space).len());
    at.saturating_add(spaces)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` cut into pieces of at most `limit` characters.
    fn pieces(text: &str, limit: usize) -> Vec<&str> {
        let limit = NonZeroUsize::new(limit).unwrap();
        let mut rest = text;
        let mut pieces = Vec::new();
        while let Some(end) = Segmenter::new().piece_end(rest, limit, None) {
            let (piece, after) = rest.split_at(end);
            assert!(!piece.is_empty() && piece.chars().count() <= limit.get());
            pieces.push(piece);
            rest = after;
        }
        pieces.push(rest);
        assert_eq!(pieces.concat(), text);
        pieces
    }

    #[test]
    fn a_text_within_the_limit_is_one_piece() {
        assert_eq!(pieces("One. Two.", 9), ["One. Two."]);
        assert_eq!(pieces("", 9), [""]);
    }

    /// Each better end wins over a later worse one, and takes the spaces
    /// after it.
    #[test]
    fn a_cut_is_at_the_best_end_within_the_limit() {
        assert_eq!(
            pieces("One is.   Two, and more", 18),
            ["One is.   ", "Two, and more"]
        );
        assert_eq!(pieces("one,  two three", 13), ["one,  ", "two three"]);
        assert_eq!(pieces("one two  three", 12), ["one two  ", "three"]);
        assert_eq!(pieces("1,000 is 1:30 now", 12), ["1,000 is ", "1:30 now"]);
        assert_eq!(pieces("one two.", 7), ["one ", "two."]);
        assert_eq!(pieces("src/one/two", 9), ["src/one/", "two"]);
    }

    /// The clause's full-width marks need no white space after them, and win
    /// over the word that ends later.
    #[test]
    fn a_full_width_comma_ends_a_clause() {
        let (clause, rest) = (
            "\u{4F60}\u{597D}\u{FF0C}",
            "\u{518D}\u{89C1}\u{8C22}\u{8C22}",
        );
        assert_eq!(pieces(&format!("{clause}{rest}"), 6), [clause, rest]);
    }

    /// ICU's words: jieba's has the first piece's last two characters as one
    /// with the next.
    #[test]
    fn chinese_is_cut_between_icus_words() {
        assert_eq!(
            pieces("屏幕阅读器读出文件名", 5),
            ["屏幕阅读", "器读出", "文件名"]
        );
    }

    /// The range the limit ends is no sentence's or word's end: the text
    /// goes on past it.
    #[test]
    fn what_the_limit_cuts_off_is_no_end() {
        assert_eq!(
            pieces("It is 3.14159 or so", 8),
            ["It is ", "3.14159 ", "or so"]
        );
    }

    #[test]
    fn a_text_that_is_all_sentences_is_cut_only_at_their_ends() {
        let text = "This is a sentence of forty characters. ".repeat(60);
        let cut = pieces(&text, 1_000);
        assert_eq!(
            cut.iter().map(|piece| piece.len()).collect::<Vec<_>>(),
            [960, 960, 480]
        );
    }

    /// A text with no end of any kind is cut at the limit, on a boundary
    /// between characters, and one within a character longer than the limit.
    #[test]
    fn a_text_without_spaces_is_cut_at_the_limit_between_characters() {
        let long = "a".repeat(100_000);
        let cut = pieces(&long, 1_000);
        assert_eq!(cut.len(), 100);
        assert!(cut.iter().all(|piece| piece.len() == 1_000));

        // The letter's accent would be the first of the next piece.
        let accented = format!("{}e\u{301}bb", "a".repeat(9));
        assert_eq!(pieces(&accented, 10), ["aaaaaaaaa", "e\u{301}bb"]);
        // One that ends at the limit is whole.
        let accented = format!("{}e\u{301}bb", "a".repeat(8));
        assert_eq!(pieces(&accented, 10), ["aaaaaaaae\u{301}", "bb"]);

        let stacked = format!("a{}", "\u{301}".repeat(24));
        let lengths = pieces(&stacked, 10)
            .into_iter()
            .map(|piece| piece.chars().count());
        assert_eq!(lengths.collect::<Vec<_>>(), [10, 10, 5]);
    }
}
