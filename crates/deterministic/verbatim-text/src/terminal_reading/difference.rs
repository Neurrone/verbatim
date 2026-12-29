//! What changed between two texts of a line, and between two reads' rows.

use std::borrow::Cow;

use super::line_state::LineState;
use super::{Caret, Screen};
use crate::{graphemes, squeezed};

/// Puts `state` on the first of `rows`, unless the line is above the rows
/// kept once the read is handled, `keep_from` on, and holds nothing: its
/// history would be dropped unused.
pub(super) fn put(
    screen: &mut Screen,
    rows: &std::ops::Range<usize>,
    keep_from: usize,
    state: LineState,
) {
    if (rows.end > keep_from || state.hold.holds())
        && let Some(row) = screen.rows.get_mut(rows.start)
    {
        row.line = Some(Box::new(state));
    }
}

/// How many graphemes `old` and `new`, each with its graphemes, share at
/// their start, and the bytes they make up.
fn shared_start(
    (old, old_graphemes): (&str, &[std::ops::Range<usize>]),
    (new, new_graphemes): (&str, &[std::ops::Range<usize>]),
) -> (usize, usize) {
    let shared = old_graphemes
        .iter()
        .zip(new_graphemes)
        .take_while(|(a, b)| old.get((*a).clone()) == new.get((*b).clone()))
        .count();
    let start = new_graphemes
        .get(..shared)
        .and_then(<[_]>::last)
        .map_or(0, |last| last.end);
    (shared, start)
}

/// The rest of `new` from where it first differs from `old`, by whole
/// graphemes: empty when it only lost text at its end.
pub(super) fn changed_from<'a>(old: &str, new: &'a str) -> &'a str {
    let (_, start) = shared_start((old, &graphemes(old)), (new, &graphemes(new)));
    // The end of a grapheme of `new`, so on its character boundary.
    let (_, rest) = new.split_at(new.floor_char_boundary(start));
    rest
}

/// `part`, the rest of a line's text from some place in it, or `below`,
/// the rest of it below its cut, when `part` starts above the cut: a line
/// speaks nothing above the read.
pub(super) fn below_cut<'a>(part: &'a str, below: &'a str) -> &'a str {
    if part.len() < below.len() {
        part
    } else {
        below
    }
}

/// How a line's text changed from `old` to `new`, computed once for a
/// rewritten line ("Changed rows", "The caret's line"): the start they
/// share, by whole graphemes; the end they share after it; what `old` had
/// between and what `new` has there; and, compared without spaces, whether
/// `new` gained text other than at its end and whether it only lost text.
pub(super) struct Difference<'a> {
    old: Cow<'a, str>,
    new: Cow<'a, str>,
    /// The characters the two share at their start, by whole graphemes.
    start_chars: usize,
    /// What `old` had between the start and the end they share, by whole
    /// graphemes, the end not overlapping the start.
    removed: String,
    /// What `new` has there.
    inserted: String,
    /// Compared without spaces, `old` is a part of `new` in order and
    /// `new` adds more, not only after it: "[x]" for "[ ]", a marker before
    /// an entry ("Rows the keys own").
    pub(super) gained: bool,
    /// Compared without spaces, `old` contains `new` and is longer: `new`
    /// only lost text ("New text").
    pub(super) lost: bool,
}

impl<'a> Difference<'a> {
    /// The difference from `old` to `new`.
    pub(super) fn new(old: &'a str, new: &'a str) -> Self {
        Self::of(Cow::Borrowed(old), Cow::Borrowed(new)).0
    }

    /// The difference from `old` to `new`, and the rest of `new` from
    /// where it first differs, as [`changed_from`] gives it.
    pub(super) fn with_changed(old: &'a str, new: &'a str) -> (Self, &'a str) {
        let (difference, start) = Self::of(Cow::Borrowed(old), Cow::Borrowed(new));
        // The end of a grapheme of `new`, so on its character boundary.
        let (_, rest) = new.split_at(new.floor_char_boundary(start));
        (difference, rest)
    }

    /// The difference between the caret's line before and after keys, each
    /// with spaces after it up to its caret's column, so a caret past its
    /// end has its place.
    pub(super) fn at_caret(
        (old, old_column): (&str, usize),
        (new, new_column): (&str, usize),
    ) -> Self {
        let padded = |text: &str, column: usize| {
            let length = text.chars().count();
            let mut padded = text.to_owned();
            padded.extend(std::iter::repeat_n(' ', column.saturating_sub(length)));
            padded
        };
        Self::of(
            Cow::Owned(padded(old, old_column)),
            Cow::Owned(padded(new, new_column)),
        )
        .0
    }

    /// The difference, and the bytes the two share at their start.
    fn of(old: Cow<'a, str>, new: Cow<'a, str>) -> (Self, usize) {
        let (old_graphemes, new_graphemes) = (graphemes(&old), graphemes(&new));
        let (shared, start) = shared_start((&old, &old_graphemes), (&new, &new_graphemes));
        let longest = old_graphemes
            .len()
            .min(new_graphemes.len())
            .saturating_sub(shared);
        let end_graphemes = old_graphemes
            .iter()
            .rev()
            .zip(new_graphemes.iter().rev())
            .take(longest)
            .take_while(|(a, b)| old.get((*a).clone()) == new.get((*b).clone()))
            .count();
        let end = new_graphemes
            .get(new_graphemes.len().saturating_sub(end_graphemes)..)
            .and_then(<[_]>::first)
            .map_or(0, |first| new.len().saturating_sub(first.start));
        let (old_squeezed, new_squeezed) = (squeezed(&old), squeezed(&new));
        let gained = new_squeezed.len() > old_squeezed.len()
            && !new_squeezed.starts_with(&old_squeezed)
            && {
                let mut rest = new_squeezed.chars();
                old_squeezed.chars().all(|c| rest.any(|n| n == c))
            };
        let lost = old_squeezed.len() > new_squeezed.len() && old_squeezed.contains(&new_squeezed);
        // What each has between the start and the end they share: the same
        // graphemes, so the same bytes, are at both ends of each, and each
        // split falls on a character boundary of both.
        let between = |text: &str| {
            let (_, rest) = text.split_at(text.floor_char_boundary(start));
            let (part, _) = rest.split_at(rest.floor_char_boundary(rest.len().saturating_sub(end)));
            part.to_owned()
        };
        let (removed, inserted) = (between(&old), between(&new));
        let (head, _) = new.split_at(new.floor_char_boundary(start));
        let start_chars = head.chars().count();
        let difference = Self {
            old,
            new,
            start_chars,
            removed,
            inserted,
            gained,
            lost,
        };
        (difference, start)
    }

    /// What `old` had between the shared start and end.
    pub(super) fn removed(&self) -> &str {
        &self.removed
    }

    /// What `new` has there.
    pub(super) fn inserted(&self) -> &str {
        &self.inserted
    }

    /// The characters the two share at their start.
    pub(super) fn start_chars(&self) -> usize {
        self.start_chars
    }

    /// Whether exactly one character changed, neither a letter nor a
    /// digit: a spinner's step ("Changed rows").
    pub(super) fn spinner(&self) -> bool {
        let mut removed = self.removed().chars();
        let mut inserted = self.inserted().chars();
        matches!(
            (removed.next(), removed.next(), inserted.next(), inserted.next()),
            (Some(a), None, Some(b), None) if !a.is_alphanumeric() && !b.is_alphanumeric()
        )
    }

    /// The typing shown ("Typing echo"): `new` is `old` with the start of
    /// `typed` written at character `from`, inserted or over text that
    /// showed it already, and the caret moved to `to` past it. Returns the
    /// typing shown and any text gained after it.
    pub(super) fn typed(&self, from: usize, to: usize, typed: &str) -> Option<(String, String)> {
        let (old, new) = (&*self.old, &*self.new);
        if typed.is_empty() || to <= from {
            return None;
        }
        let count = to.saturating_sub(from);
        let typed: Vec<char> = typed.chars().collect();
        let old_chars: Vec<char> = old.chars().collect();
        let new_chars: Vec<char> = new.chars().collect();
        // The old line's characters before and from character `from`.
        let (old_head, old_tail) = old_chars.split_at(from.min(old_chars.len()));
        let shown: String = typed.iter().take(count).collect();
        if shown.chars().count() != count {
            // The caret moved past more than the typing: what follows it is
            // text gained.
            let all: String = typed.iter().collect();
            let mut expected: Vec<char> = old_head.to_vec();
            expected.extend(all.chars());
            if let Some(past) = new_chars.strip_prefix(expected.as_slice()) {
                // What follows the typing, to the caret and after it.
                let (rest, after) =
                    past.split_at(to.saturating_sub(expected.len()).min(past.len()));
                let rest: String = rest.iter().collect();
                let after: String = after.iter().collect();
                let old_after: String = old_tail.iter().collect();
                // Only a clean echo: text after the typing is not its echo,
                // so that a password prompt's reply beginning with the
                // character typed never speaks it.
                if after.trim_end() == old_after.trim_end() && rest.trim().is_empty() {
                    return Some((all, rest));
                }
            }
            return None;
        }
        let head: String = old_head.iter().collect();
        let tail: String = old_tail.iter().collect();
        let inserted = format!("{head}{shown}{tail}");
        let over: String = {
            let skip: String = tail.chars().skip(count).collect();
            format!("{head}{shown}{skip}")
        };
        (new.trim_end() == inserted.trim_end() || new.trim_end() == over.trim_end())
            .then(|| (shown, String::new()))
    }
}

/// How the caret's line, as the typing shows it, compares with the line
/// before the keys ("The caret's line").
pub(super) enum Compared {
    /// No text changed and the caret did not move.
    Unchanged,
    /// No text changed and the caret moved along the line.
    Moved,
    /// The typing shown, and any text gained after it.
    Echo { echoed: String, rest: String },
    /// The line changed some other way, and how.
    Other(Difference<'static>),
}

impl Compared {
    /// Whether the line is the typing or a move alone.
    pub(super) fn clean(&self) -> bool {
        match self {
            Self::Unchanged | Self::Moved => true,
            Self::Echo { rest, .. } => rest.trim().is_empty(),
            Self::Other(_) => false,
        }
    }
}

/// `shown`, the caret's line as the typing shows it with the caret at
/// `column`, against `before`, with `typed` not yet shown; and where the
/// next character typed goes: the caret, but for a caret held on the last
/// cell of a row the typing filled, its wrap pending, which the next
/// character follows ("Typing echo", typing past the margin).
pub(super) fn compare(
    before: &Caret,
    shown: &str,
    column: usize,
    typed: &str,
) -> (usize, Compared) {
    let difference = Difference::at_caret((&before.shown, before.typing), (shown, column));
    let (old, new) = (&*difference.old, &*difference.new);
    let mut at = column;
    // At the right margin the terminal writes the character at the caret
    // and keeps the caret there, its wrap pending: the typing went in at
    // the caret.
    if column == before.typing
        && !typed.is_empty()
        && shown.chars().count() == column.saturating_add(1)
        && before.shown.chars().count() <= column
    {
        at = column.saturating_add(1);
    }
    // A caret read past typing other than spaces that the line does not
    // show yet: the caret and its line are read after the screen's text,
    // by another call, and the terminal wrote between. Nothing changed
    // yet, and the typing still goes where it went ("Typing echo").
    if old.trim_end() == new.trim_end()
        && column > before.typing
        && new.chars().skip(before.typing).all(char::is_whitespace)
        && typed
            .chars()
            .take(column.saturating_sub(before.typing))
            .any(|c| !c.is_whitespace())
    {
        return (before.typing, Compared::Unchanged);
    }
    // Typing that moved the caret over text already shown is matched as
    // typing, below.
    let typing_over = at > before.typing && !typed.is_empty();
    let compared = if old.trim_end() == new.trim_end() && !typing_over {
        if column == before.typing {
            Compared::Unchanged
        } else {
            Compared::Moved
        }
    } else if let Some((echoed, rest)) = difference.typed(before.typing, at, typed) {
        Compared::Echo { echoed, rest }
    } else {
        Compared::Other(difference)
    };
    (at, compared)
}

/// `text` with `suggestion`, when there is one, blanked from character
/// `column` on, whatever follows it, and no spaces at its end.
pub(super) fn blanked(text: &str, column: usize, suggestion: Option<&str>) -> String {
    let Some(suggested) = suggestion else {
        return text.to_owned();
    };
    let chars: Vec<char> = text.chars().collect();
    let end = column
        .saturating_add(suggested.chars().count())
        .min(chars.len());
    let (head, _) = chars.split_at(column.min(chars.len()));
    let (_, tail) = chars.split_at(end);
    let mut shown: String = head.iter().collect();
    shown.extend(std::iter::repeat_n(' ', end.saturating_sub(column)));
    shown.extend(tail);
    shown.trim_end().to_owned()
}

/// `text` with its characters from `column` to `end` blanked, and those
/// characters without the spaces around them; `None` when they are all
/// spaces.
pub(super) fn cut_after(text: &str, column: usize, end: usize) -> Option<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let end = end.min(chars.len());
    let after: String = chars.get(column..end)?.iter().collect();
    let after = after.trim();
    if after.is_empty() {
        return None;
    }
    // `column..end` is within the characters, as `after` found.
    let (head, _) = chars.split_at(column);
    let (_, tail) = chars.split_at(end);
    let mut cut: String = head.iter().collect();
    cut.extend(std::iter::repeat_n(' ', end.saturating_sub(column)));
    cut.extend(tail);
    Some((cut.trim_end().to_owned(), after.to_owned()))
}

/// The byte offset of character `column` of `text`, or `None` past its
/// end.
pub(super) fn byte_offset(text: &str, column: usize) -> Option<usize> {
    text.char_indices().nth(column).map(|(at, _)| at)
}

/// The character at `column` of `text`, or empty past its end.
pub(super) fn character_at(text: &str, column: usize) -> String {
    byte_offset(text, column)
        .and_then(|at| crate::grapheme_at(text, at))
        .and_then(|range| text.get(range))
        .map_or_default(str::to_owned)
}
