//! Whether one value passes its tests.

use verbatim_model::ProgramVersion;
use verbatim_rule_types::{NumberTest, OneOrMore, OrMissing, TextTest, VersionTest};

/// A test of a `T`.
pub(super) trait Passes<T: ?Sized> {
    fn passes(&self, value: &T) -> bool;
}

/// Every one of them.
impl<T: ?Sized, P: Passes<T>> Passes<T> for OneOrMore<P> {
    fn passes(&self, value: &T) -> bool {
        self.iter().all(|test| test.passes(value))
    }
}

impl Passes<str> for TextTest {
    fn passes(&self, text: &str) -> bool {
        match self {
            Self::Is(names) => names.iter().any(|name| name == text),
            Self::Prefix(starts) => starts.iter().any(|start| text.starts_with(start.as_str())),
            Self::Contains(parts) => parts.iter().any(|part| text.contains(part.as_str())),
            Self::HasWord(words) => words
                .iter()
                .any(|word| text.split(' ').any(|one| one == word.as_str())),
        }
    }
}

impl Passes<i64> for NumberTest {
    fn passes(&self, number: &i64) -> bool {
        match self {
            Self::Is(numbers) => numbers.iter().any(|one| one == number),
            Self::AtLeast(least) => number >= least,
            Self::Below(end) => number < end,
        }
    }
}

impl Passes<i32> for NumberTest {
    fn passes(&self, number: &i32) -> bool {
        self.passes(&i64::from(*number))
    }
}

impl Passes<u32> for NumberTest {
    fn passes(&self, number: &u32) -> bool {
        self.passes(&i64::from(*number))
    }
}

/// None passes no test but that there is none.
impl<T, P: Passes<T>> Passes<Option<T>> for OrMissing<P> {
    fn passes(&self, value: &Option<T>) -> bool {
        match self {
            Self::Is(tests) => value.as_ref().is_some_and(|value| tests.passes(value)),
            Self::Missing => value.is_none(),
        }
    }
}

impl Passes<ProgramVersion> for VersionTest {
    fn passes(&self, version: &ProgramVersion) -> bool {
        match self {
            Self::AtLeast(least) => version >= least,
            Self::Below(end) => version < end,
        }
    }
}

/// Whether a text is empty or only Unicode white space.
pub(super) fn is_blank(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}
