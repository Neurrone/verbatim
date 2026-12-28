//! The tests of one value: texts, numbers, versions and names.

use toml::Value;
use verbatim_model::class::NonEmptyString;

use crate::names::{Fact, Vocabulary, names, near};
use crate::raw::{key_path, shown};
use crate::refusal::{Parsed, Refused, Report};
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
    /// It is no less than this.
    AtLeast(i64),
    /// It is less than this.
    Below(i64),
}

/// A test of a program's version. None asks for one version, which its next
/// repair would no longer pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionTest {
    /// It is no less than this.
    AtLeast(Version),
    /// It is less than this.
    Below(Version),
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

/// Makes a test of its items, or the refusal of ones that do not suit it.
type Make<C> = fn(&mut Report, OneOrMore<<C as Condition>::Item>, &str) -> Parsed<C>;

/// The tests of one type of fact, and how each is read.
pub(crate) trait Condition: Sized {
    type Item;
    fn item(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<Self::Item>;
    /// The test that the fact is, or holds, one of these, or its refusal.
    fn any_of(report: &mut Report, items: OneOrMore<Self::Item>, path: &str) -> Parsed<Self>;
    /// The test of any other word, or `None` for one that does not suit the
    /// fact. Only a fact that holds several values at once has an `all-of`.
    fn other(word: TestWord) -> Option<Make<Self>>;
}

impl Condition for TextTest {
    type Item = String;

    fn item(report: &mut Report, _: Fact, value: &Value, path: &str) -> Parsed<String> {
        value.as_str().map(str::to_owned).ok_or_else(|| {
            let reason = format!("must be a text, not {}", shown(value));
            report.refuse(path, reason)
        })
    }

    fn any_of(_: &mut Report, items: OneOrMore<String>, _: &str) -> Parsed<Self> {
        Ok(Self::Is(items))
    }

    fn other(word: TestWord) -> Option<Make<Self>> {
        match word {
            TestWord::Prefix => Some(|report, items, path| {
                let parts = items.parse(|text| part(report, text, path));
                parts.map(Self::Prefix)
            }),
            TestWord::Contains => Some(|report, items, path| {
                let parts = items.parse(|text| part(report, text, path));
                parts.map(Self::Contains)
            }),
            TestWord::HasWord => Some(|report, items, path| {
                let words = items.parse(|text| {
                    let text = part(report, text, path)?;
                    Word::new(text).ok_or_else(|| report.refuse(path, "must be one word"))
                });
                words.map(Self::HasWord)
            }),
            TestWord::AnyOf | TestWord::AllOf | TestWord::AtLeast | TestWord::Below => None,
        }
    }
}

/// A part of a text.
fn part(report: &mut Report, text: String, path: &str) -> Parsed<NonEmptyString> {
    NonEmptyString::new(text).ok_or_else(|| {
        let reason = "must not be empty, since every text would match";
        report.refuse(path, reason)
    })
}

impl Condition for NumberTest {
    type Item = i64;

    fn item(report: &mut Report, _: Fact, value: &Value, path: &str) -> Parsed<i64> {
        value.as_integer().ok_or_else(|| {
            let reason = format!("must be a whole number, not {}", shown(value));
            report.refuse(path, reason)
        })
    }

    fn any_of(_: &mut Report, items: OneOrMore<i64>, _: &str) -> Parsed<Self> {
        Ok(Self::Is(items))
    }

    fn other(word: TestWord) -> Option<Make<Self>> {
        ordered(
            word,
            |_, items, _| Ok(Self::AtLeast(items.into_first())),
            |_, items, _| Ok(Self::Below(items.into_first())),
        )
    }
}

impl Condition for VersionTest {
    type Item = Version;

    fn item(report: &mut Report, _: Fact, value: &Value, path: &str) -> Parsed<Version> {
        value.as_str().and_then(Version::new).ok_or_else(|| {
            let reason = format!(
                "must be a text of numbers and dots, such as \"16\" or \"16.0.15000\", not {}",
                shown(value)
            );
            report.refuse(path, reason)
        })
    }

    fn any_of(report: &mut Report, _: OneOrMore<Version>, path: &str) -> Parsed<Self> {
        let reason = "would match no other version, so not even the next repair of one; write \
                      `application-version.at-least = ...`, `application-version.below = ...` or \
                      both";
        Err(report.refuse(path, reason))
    }

    fn other(word: TestWord) -> Option<Make<Self>> {
        ordered(
            word,
            |_, items, _| Ok(Self::AtLeast(items.into_first())),
            |_, items, _| Ok(Self::Below(items.into_first())),
        )
    }
}

/// How a value with an order reads `at-least` and `below`, each given one
/// item.
fn ordered<C: Condition>(word: TestWord, at_least: Make<C>, below: Make<C>) -> Option<Make<C>> {
    match word {
        TestWord::AtLeast => Some(at_least),
        TestWord::Below => Some(below),
        TestWord::AnyOf
        | TestWord::AllOf
        | TestWord::Prefix
        | TestWord::Contains
        | TestWord::HasWord => None,
    }
}

/// The names a fact with one value may have.
pub(crate) struct OneOf<T>(pub(crate) OneOrMore<T>);

impl<T: Vocabulary> Condition for OneOf<T> {
    type Item = T;

    fn item(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<T> {
        name(report, fact, value, path)
    }

    fn any_of(_: &mut Report, items: OneOrMore<T>, _: &str) -> Parsed<Self> {
        Ok(Self(items))
    }

    fn other(_: TestWord) -> Option<Make<Self>> {
        None
    }
}

impl<T: Vocabulary> Condition for SetTest<T> {
    type Item = T;

    fn item(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<T> {
        name(report, fact, value, path)
    }

    fn any_of(_: &mut Report, items: OneOrMore<T>, _: &str) -> Parsed<Self> {
        Ok(Self::AnyOf(items))
    }

    fn other(word: TestWord) -> Option<Make<Self>> {
        (word == TestWord::AllOf).then_some(|_, items, _| Ok(Self::AllOf(items)))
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
        report.unknown(path, &reason)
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
            found.push(test::<C>(report, fact, key, value, &key_path(path, key)));
        }
        let found = found.into_iter().collect::<Parsed<Vec<C>>>()?;
        return OneOrMore::new(found).ok_or_else(|| report.refuse(path, "holds no test"));
    }
    let holds_several = C::other(TestWord::AllOf).is_some();
    let plain = if holds_several && value.is_array() {
        Err(plain_list(report, fact, path))
    } else {
        Ok(())
    };
    let items = listed::<C>(report, fact, value, path);
    plain?;
    Ok(OneOrMore::one(C::any_of(report, items?, path)?))
}

fn plain_list(report: &mut Report, fact: Fact, path: &str) -> Refused {
    let name = fact.name();
    let reason = format!(
        "can hold several at once, so write `{name}.any-of = [...]` or `{name}.all-of = [...]`"
    );
    report.refuse(path, &reason)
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
                      has-word, at-least, below, blank and missing; a rule cannot compare two facts";
        return Err(report.unknown(path, reason));
    };
    if matches!(word, TestWord::AnyOf | TestWord::AllOf) && !value.is_array() {
        return Err(report.refuse(path, "must be a list"));
    }
    if word == TestWord::AnyOf {
        let items = listed::<C>(report, fact, value, path)?;
        return C::any_of(report, items, path);
    }
    let Some(make) = C::other(word) else {
        let name = fact.name();
        let reason = match word {
            TestWord::AllOf => format!("can never match: `{name}` holds one value at a time"),
            TestWord::AtLeast | TestWord::Below => {
                format!("is a test for numbers, which `{name}` is not")
            }
            TestWord::AnyOf | TestWord::Prefix | TestWord::Contains | TestWord::HasWord => {
                format!("is a test for text, which `{name}` is not")
            }
        };
        return Err(report.refuse(path, reason));
    };
    let counted = match word {
        TestWord::AtLeast => Some("lowest"),
        TestWord::Below => Some("highest"),
        TestWord::AnyOf
        | TestWord::AllOf
        | TestWord::Prefix
        | TestWord::Contains
        | TestWord::HasWord => None,
    };
    if let Some(counted) = counted.filter(|_| value.is_array()) {
        let reason = format!("takes one value, since of a list only the {counted} would count");
        return Err(report.refuse(path, reason));
    }
    let items = listed::<C>(report, fact, value, path)?;
    make(report, items, path)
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
        .ok_or_else(|| report.refuse(path, "is an empty list, which can never match"))?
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
