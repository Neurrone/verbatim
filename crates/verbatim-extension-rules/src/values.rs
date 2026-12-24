//! The tests of one value: texts, numbers, versions and names.

use toml::Value;
use verbatim_model::class::NonEmptyString;

use crate::names::{Fact, Vocabulary, names, near};
use crate::raw::shown;
use crate::refusal::{Check, Parsed, Refused, Report};
use crate::rule::{OneOrMore, SetTest};

names! {
    /// The word of a test.
    TestWord {
        AnyOf = "any-of",
        AllOf = "all-of",
        Prefix = "prefix",
        Contains = "contains",
        HasWord = "has-word",
        AtLeast = "at-least",
        Below = "below",
    }
}

/// A test of a text; letters' case counts.
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NumberTest {
    /// It is one of these.
    Is(OneOrMore<i64>),
    /// It is no less than one of these.
    AtLeast(OneOrMore<i64>),
    /// It is less than one of these.
    Below(OneOrMore<i64>),
}

/// A test of a program's version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionTest {
    /// It is one of these.
    Is(OneOrMore<Version>),
    /// It is no less than one of these.
    AtLeast(OneOrMore<Version>),
    /// It is less than one of these.
    Below(OneOrMore<Version>),
}

/// A text that is not empty and has no space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word(NonEmptyString);

impl Word {
    fn new(text: NonEmptyString) -> Option<Self> {
        (!text.as_str().contains(' ')).then_some(Self(text))
    }

    /// The word.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// A version, ordered part by part as numbers, an absent part counting
/// as 0.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(Vec<u64>);

impl Version {
    /// The version `text` writes: numbers with dots between them.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let part = |part: &str| {
            let is_number = part.bytes().all(|byte| byte.is_ascii_digit());
            if is_number { part.parse().ok() } else { None }
        };
        let mut parts: Vec<u64> = text.split('.').map(part).collect::<Option<_>>()?;
        // Without the zeros it ends with, "16.0" is "16", so that the
        // order of the lists is the versions' own.
        let kept = parts.iter().rposition(|part| *part != 0);
        parts.truncate(kept.map_or(0, |last| last.saturating_add(1)));
        Some(Self(parts))
    }
}

/// The tests of one type of fact, and how each is read.
pub(crate) trait Condition: Sized {
    type Item;
    /// Whether the fact holds several values at once, so that a plain list
    /// would not say which of two things it means.
    const HOLDS_SEVERAL: bool = false;
    fn takes(word: TestWord) -> bool;
    fn item(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<Self::Item>;
    /// The test, or its refusal if its items do not suit it.
    fn new(
        report: &mut Report,
        word: TestWord,
        items: OneOrMore<Self::Item>,
        path: &str,
    ) -> Parsed<Self>;
}

fn unsuited(report: &mut Report, path: &str) -> Refused {
    report.refuse(Check::TestType, path, "is not a test for this fact")
}

impl Condition for TextTest {
    type Item = String;

    fn takes(word: TestWord) -> bool {
        matches!(
            word,
            TestWord::AnyOf | TestWord::Prefix | TestWord::Contains | TestWord::HasWord
        )
    }

    fn item(report: &mut Report, _: Fact, value: &Value, path: &str) -> Parsed<String> {
        value.as_str().map(str::to_owned).ok_or_else(|| {
            let reason = format!("must be a text, not {}", shown(value));
            report.refuse(Check::WrongType, path, reason)
        })
    }

    fn new(
        report: &mut Report,
        word: TestWord,
        items: OneOrMore<String>,
        path: &str,
    ) -> Parsed<Self> {
        match word {
            TestWord::AnyOf => Ok(Self::Is(items)),
            TestWord::Prefix => items
                .parse(|text| part(report, text, path))
                .map(Self::Prefix),
            TestWord::Contains => items
                .parse(|text| part(report, text, path))
                .map(Self::Contains),
            TestWord::HasWord => items
                .parse(|text| {
                    let text = part(report, text, path)?;
                    Word::new(text)
                        .ok_or_else(|| report.refuse(Check::TextTest, path, "must be one word"))
                })
                .map(Self::HasWord),
            TestWord::AllOf | TestWord::AtLeast | TestWord::Below => Err(unsuited(report, path)),
        }
    }
}

/// A part of a text.
fn part(report: &mut Report, text: String, path: &str) -> Parsed<NonEmptyString> {
    NonEmptyString::new(text).ok_or_else(|| {
        let reason = "must not be empty, since every text would match";
        report.refuse(Check::TextTest, path, reason)
    })
}

impl Condition for NumberTest {
    type Item = i64;

    fn takes(word: TestWord) -> bool {
        is_of_numbers(word)
    }

    fn item(report: &mut Report, _: Fact, value: &Value, path: &str) -> Parsed<i64> {
        value.as_integer().ok_or_else(|| {
            let reason = format!("must be a whole number, not {}", shown(value));
            report.refuse(Check::WrongType, path, reason)
        })
    }

    fn new(report: &mut Report, word: TestWord, items: OneOrMore<i64>, path: &str) -> Parsed<Self> {
        match word {
            TestWord::AnyOf => Ok(Self::Is(items)),
            TestWord::AtLeast => Ok(Self::AtLeast(items)),
            TestWord::Below => Ok(Self::Below(items)),
            TestWord::AllOf | TestWord::Prefix | TestWord::Contains | TestWord::HasWord => {
                Err(unsuited(report, path))
            }
        }
    }
}

impl Condition for VersionTest {
    type Item = Version;

    fn takes(word: TestWord) -> bool {
        is_of_numbers(word)
    }

    fn item(report: &mut Report, _: Fact, value: &Value, path: &str) -> Parsed<Version> {
        value.as_str().and_then(Version::new).ok_or_else(|| {
            let reason = format!(
                "must be a text of numbers and dots, such as \"16\" or \"16.0.15000\", not {}",
                shown(value)
            );
            report.refuse(Check::WrongType, path, reason)
        })
    }

    fn new(
        report: &mut Report,
        word: TestWord,
        items: OneOrMore<Version>,
        path: &str,
    ) -> Parsed<Self> {
        match word {
            TestWord::AnyOf => Ok(Self::Is(items)),
            TestWord::AtLeast => Ok(Self::AtLeast(items)),
            TestWord::Below => Ok(Self::Below(items)),
            TestWord::AllOf | TestWord::Prefix | TestWord::Contains | TestWord::HasWord => {
                Err(unsuited(report, path))
            }
        }
    }
}

const fn is_of_numbers(word: TestWord) -> bool {
    matches!(word, TestWord::AnyOf | TestWord::AtLeast | TestWord::Below)
}

/// The names a fact with one value may have.
pub(crate) struct OneOf<T>(pub(crate) OneOrMore<T>);

impl<T: Vocabulary> Condition for OneOf<T> {
    type Item = T;

    fn takes(word: TestWord) -> bool {
        word == TestWord::AnyOf
    }

    fn item(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<T> {
        name(report, fact, value, path)
    }

    fn new(report: &mut Report, word: TestWord, items: OneOrMore<T>, path: &str) -> Parsed<Self> {
        if Self::takes(word) {
            Ok(Self(items))
        } else {
            Err(unsuited(report, path))
        }
    }
}

impl<T: Vocabulary> Condition for SetTest<T> {
    type Item = T;
    const HOLDS_SEVERAL: bool = true;

    fn takes(word: TestWord) -> bool {
        matches!(word, TestWord::AnyOf | TestWord::AllOf)
    }

    fn item(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<T> {
        name(report, fact, value, path)
    }

    fn new(report: &mut Report, word: TestWord, items: OneOrMore<T>, path: &str) -> Parsed<Self> {
        match word {
            TestWord::AnyOf => Ok(Self::AnyOf(items)),
            TestWord::AllOf => Ok(Self::AllOf(items)),
            TestWord::Prefix
            | TestWord::Contains
            | TestWord::HasWord
            | TestWord::AtLeast
            | TestWord::Below => Err(unsuited(report, path)),
        }
    }
}

/// A name of a fact's list.
fn name<T: Vocabulary>(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<T> {
    let word = value.as_str().unwrap_or_default();
    T::named(word).ok_or_else(|| {
        let is_hot = fact == Fact::Kind
            && ["caret", "terminal", "console"]
                .iter()
                .any(|hot| word.contains(hot));
        let hint = if is_hot {
            "; caret, terminal and console events are not offered".to_owned()
        } else {
            near(word, &T::names())
        };
        let reason = format!(
            "{} is not one of the names for `{}`{hint}",
            shown(value),
            fact.name()
        );
        report.unknown(Check::UnknownValue, path, &reason)
    })
}

/// The tests a value holds, all of which must be true.
pub(crate) fn tests<C: Condition>(
    report: &mut Report,
    fact: Fact,
    value: &Value,
    path: &str,
) -> Parsed<OneOrMore<C>> {
    if let Some(table) = value.as_table() {
        let mut found = Vec::new();
        for (key, value) in table {
            found.push(test::<C>(
                report,
                fact,
                key,
                value,
                &format!("{path}.{key}"),
            ));
        }
        let found = found.into_iter().collect::<Parsed<Vec<C>>>()?;
        return OneOrMore::new(found)
            .ok_or_else(|| report.refuse(Check::EmptyList, path, "holds no test"));
    }
    let plain = match value.as_array() {
        Some(_) if C::HOLDS_SEVERAL => Err(plain_list(report, path)),
        Some(_) | None => Ok(()),
    };
    let items = listed::<C>(report, fact, value, path);
    plain?;
    let test = C::new(report, TestWord::AnyOf, items?, path)?;
    OneOrMore::new([test]).ok_or_else(|| unsuited(report, path))
}

pub(crate) fn plain_list(report: &mut Report, path: &str) -> Refused {
    report.refuse(
        Check::PlainList,
        path,
        "can hold several at once, so write { any-of = [...] } or { all-of = [...] }",
    )
}

/// One test of a table of them.
fn test<C: Condition>(
    report: &mut Report,
    fact: Fact,
    key: &str,
    value: &Value,
    path: &str,
) -> Parsed<C> {
    let Some(word) = TestWord::named(key) else {
        let reason = "is not a test of a value; there are any-of, all-of, prefix, contains, \
                      has-word, at-least and below";
        return Err(report.unknown(Check::UnknownTest, path, reason));
    };
    if matches!(word, TestWord::AnyOf | TestWord::AllOf) {
        if !value.is_array() {
            return Err(report.refuse(Check::GroupNotList, path, "must be a list"));
        }
        if word == TestWord::AllOf && !C::HOLDS_SEVERAL {
            let reason = format!(
                "can never match: `{}` holds one value at a time",
                fact.name()
            );
            return Err(report.refuse(Check::AllOfSingle, path, reason));
        }
    } else if !C::takes(word) {
        let of = match word {
            TestWord::AtLeast | TestWord::Below => "numbers",
            TestWord::AnyOf
            | TestWord::AllOf
            | TestWord::Prefix
            | TestWord::Contains
            | TestWord::HasWord => "text",
        };
        let reason = format!("is a test for {of}, which `{}` is not", fact.name());
        return Err(report.refuse(Check::TestType, path, reason));
    }
    let items = listed::<C>(report, fact, value, path)?;
    C::new(report, word, items, path)
}

/// A value, or each value of a list.
fn listed<C: Condition>(
    report: &mut Report,
    fact: Fact,
    value: &Value,
    path: &str,
) -> Parsed<OneOrMore<C::Item>> {
    let values: Vec<&Value> = match value.as_array() {
        Some(list) => list.iter().collect(),
        None => vec![value],
    };
    OneOrMore::new(values)
        .ok_or_else(|| {
            report.refuse(
                Check::EmptyList,
                path,
                "is an empty list, which can never match",
            )
        })?
        .parse(|each| C::item(report, fact, each, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_part_by_part_as_numbers() {
        let version = |text| Version::new(text).unwrap();
        assert!(version("16.0.9999") < version("16.0.15000"));
        assert!(version("9.1") < version("10"));
        assert!(version("16") < version("16.0.1"));
        assert_eq!(version("16.0"), version("16"));
        assert_eq!(version("0.0"), version("0"));
        for wrong in [
            "",
            ".",
            "1.",
            ".1",
            "1..2",
            "1.x",
            "+1",
            "-1",
            " 1",
            "1.99999999999999999999",
        ] {
            assert_eq!(Version::new(wrong), None, "{wrong}");
        }
    }
}
