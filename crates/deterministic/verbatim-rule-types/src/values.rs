//! The tests of one value: a text, a number or a version.

use serde::{Deserialize, Serialize};
use verbatim_model::ProgramVersion;
use verbatim_model::class::NonEmptyString;

use crate::list::OneOrMore;

/// A test of a text; letters' case counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextTest {
    /// It is one of these, of which one may be empty.
    Is(OneOrMore<String>),
    /// It starts with one of these.
    Prefix(OneOrMore<NonEmptyString>),
    /// It has one of these somewhere.
    Contains(OneOrMore<NonEmptyString>),
    /// One of these is one of its words, which single spaces part.
    HasWord(OneOrMore<Word>),
}

/// A test of a whole number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NumberTest {
    /// It is one of these.
    Is(OneOrMore<i64>),
    /// It is no less than this.
    AtLeast(i64),
    /// It is less than this.
    Below(i64),
}

/// A test of a program's version. None asks for one version, which its next
/// repair would no longer pass.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VersionTest {
    /// It is no less than this.
    AtLeast(ProgramVersion),
    /// It is less than this.
    Below(ProgramVersion),
}

/// A text that is not empty and has no space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "NonEmptyString", into = "NonEmptyString")]
pub struct Word(NonEmptyString);

impl Word {
    /// `text` as a word, or `None` if it has a space.
    #[must_use]
    pub fn new(text: NonEmptyString) -> Option<Self> {
        (!text.as_str().contains(' ')).then_some(Self(text))
    }

    /// The word.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<NonEmptyString> for Word {
    type Error = &'static str;

    fn try_from(text: NonEmptyString) -> Result<Self, Self::Error> {
        Self::new(text).ok_or("several words where one is required")
    }
}

impl From<Word> for NonEmptyString {
    fn from(word: Word) -> Self {
        word.0
    }
}
