//! A read's text: one allocation, and each row's and line's part of it.

use std::ops::Range;
use std::sync::Arc;

use super::splitting::crlf_lines;

/// A read's text without the spaces that pad its lines, and how long each
/// line was with them, in characters, as runs of lines of one length: how
/// many lines, and their length ("Rows"). Splitting a read into rows
/// ([`TerminalMemory::read`](super::memory::TerminalMemory::read)) takes each line's padding as that many
/// spaces after its text, which it never copies, so a read of a full
/// history of short lines is split from its text alone, about a tenth of
/// the padded size. A line with no length given has no padding.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadText {
    /// The text, lines parted by a carriage return and line feed, each
    /// without the spaces at its end.
    pub text: String,
    /// Each line's length with its padding, in characters, as runs of
    /// lines of one length: how many lines, and their length.
    pub lengths: Vec<(u32, u32)>,
}

impl ReadText {
    /// `padded` without the spaces at the end of each of its lines.
    #[must_use]
    pub fn unpadded(padded: &str) -> Self {
        let mut text = String::with_capacity(padded.len());
        let mut lengths: Vec<(u32, u32)> = Vec::new();
        for (index, line) in padded.split("\r\n").enumerate() {
            if index > 0 {
                text.push_str("\r\n");
            }
            let length = u32::try_from(characters(line)).unwrap_or(u32::MAX);
            text.push_str(line.trim_end_matches(' '));
            match lengths.last_mut() {
                Some((count, last)) if *last == length => *count = count.saturating_add(1),
                _ => lengths.push((1, length)),
            }
        }
        Self { text, lengths }
    }

    /// The text with each line padded again to its length.
    #[must_use]
    pub fn padded(&self) -> String {
        let mut padded = String::new();
        for (index, (line, spaces)) in self.lines().enumerate() {
            if index > 0 {
                padded.push_str("\r\n");
            }
            padded.push_str(line);
            padded.extend(std::iter::repeat_n(' ', spaces));
        }
        padded
    }

    /// Each line, split at line breaks as `str::split("\r\n")` splits it,
    /// with how many spaces padded it.
    pub(super) fn lines(&self) -> impl Iterator<Item = (&str, usize)> {
        let mut lengths = self.lengths.iter().flat_map(|&(count, length)| {
            std::iter::repeat_n(
                usize::try_from(length).unwrap_or(usize::MAX),
                usize::try_from(count).unwrap_or(usize::MAX),
            )
        });
        crlf_lines(&self.text).map(move |line| {
            let length = lengths.next().unwrap_or(0);
            (line, length.saturating_sub(characters(line)))
        })
    }
}

/// How many characters `line` holds: its bytes when it is ASCII.
fn characters(line: &str) -> usize {
    if line.is_ascii() {
        line.len()
    } else {
        line.chars().count()
    }
}

/// The text of a row or a line: a stretch of a shared string, compared,
/// shown and read as that stretch alone ([`Text::as_str`], and through
/// `Deref` to `str`). The rows of one read share one string, so splitting a
/// read allocates once however many rows it holds, and a wrapped line's
/// text is the stretch its rows make up together. The rows the memory
/// keeps after a read, and the text the reading rules keep of their lines,
/// hold strings of their own ([`Text::owned`]), so nothing kept holds a
/// whole read.
#[derive(Clone, Default)]
pub struct Text {
    whole: Arc<str>,
    start: usize,
    end: usize,
}

impl Text {
    /// The stretch `range` of `whole`.
    pub(super) fn within(whole: &Arc<str>, range: Range<usize>) -> Self {
        Self {
            whole: Arc::clone(whole),
            start: range.start,
            end: range.end,
        }
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // `Text`'s one checked slice (`docs/design/lints-and-unsafe.md`,
        // section 3): a string and a range into it cannot be one type in
        // safe Rust, so each constructor makes `start..end` a range of
        // `whole` on character boundaries instead, and none is changed
        // after.
        let Some(text) = self.whole.get(self.start..self.end) else {
            debug_assert!(
                false,
                "range {}..{} outside a text of {} bytes, or off its character boundaries",
                self.start,
                self.end,
                self.whole.len()
            );
            return "";
        };
        text
    }

    /// Its length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Whether it is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Its first `length` bytes, or as many fewer as end on a character
    /// boundary, sharing its string.
    #[must_use]
    pub(crate) fn prefix(&self, length: usize) -> Self {
        Self {
            whole: Arc::clone(&self.whole),
            start: self.start,
            end: self
                .start
                .saturating_add(self.as_str().floor_char_boundary(length)),
        }
    }

    /// Its text from byte `at` on, or from as many more as start on a
    /// character boundary, sharing its string.
    #[must_use]
    pub(crate) fn after(&self, at: usize) -> Self {
        Self {
            whole: Arc::clone(&self.whole),
            start: self
                .start
                .saturating_add(self.as_str().ceil_char_boundary(at)),
            end: self.end,
        }
    }

    /// The same text in a string of its own, unless it already is all of
    /// the string it is in.
    #[must_use]
    pub(crate) fn owned(&self) -> Self {
        if self.start == 0 && self.end == self.whole.len() {
            self.clone()
        } else {
            Self::from(self.as_str())
        }
    }

    /// The text from this one's start to `last`'s end, when `last` and the
    /// texts between are the stretches that follow this one in the same
    /// string, as a wrapped line's rows split from one read are.
    pub(super) fn through<'a>(&self, rest: impl IntoIterator<Item = &'a Self>) -> Option<Self> {
        let mut end = self.end;
        for text in rest {
            if !Arc::ptr_eq(&text.whole, &self.whole) || text.start != end {
                return None;
            }
            end = text.end;
        }
        Some(Self {
            whole: Arc::clone(&self.whole),
            start: self.start,
            end,
        })
    }
}

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Text {}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), f)
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self.as_str(), f)
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self {
            whole: Arc::from(text),
            start: 0,
            end: text.len(),
        }
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        let end = text.len();
        Self {
            whole: Arc::from(text),
            start: 0,
            end,
        }
    }
}

/// Written as its text alone, so a row restored holds a string of its own.
#[cfg(feature = "serde")]
impl serde::Serialize for Text {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Text {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}
