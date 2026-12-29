//! The tests of one value: texts, numbers, versions and names.

use toml::Value;
use verbatim_model::ProgramVersion;
use verbatim_model::class::NonEmptyString;
use verbatim_rule_types::{
    FurtherFact, FurtherName, NumberTest, OneOrMore, OrMissing, SetTest, TextTest, VersionTest,
    Vocabulary, Word, names, window_facts,
};

use crate::absence::Absence;
use crate::advice::written;
use crate::names::{Fact, near};
use crate::raw::{key_path, shown};
use crate::refusal::{NOT_YET, Parsed, Refused, Report};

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
                let parts = items.try_map(|text| part(report, text, path));
                parts.map(Self::Prefix)
            }),
            TestWord::Contains => Some(|report, items, path| {
                let parts = items.try_map(|text| part(report, text, path));
                parts.map(Self::Contains)
            }),
            TestWord::HasWord => Some(|report, items, path| {
                let words = items.try_map(|text| {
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
    type Item = ProgramVersion;

    fn item(report: &mut Report, _: Fact, value: &Value, path: &str) -> Parsed<ProgramVersion> {
        value
            .as_str()
            .and_then(ProgramVersion::written)
            .ok_or_else(|| {
                let reason = format!(
                    "must be a text of numbers and dots, such as \"16\" or \"16.0.15000\", not {}",
                    shown(value)
                );
                report.refuse(path, reason)
            })
    }

    fn any_of(report: &mut Report, _: OneOrMore<ProgramVersion>, path: &str) -> Parsed<Self> {
        let fact = written(path).trim_end_matches(".any-of");
        let reason = format!(
            "would match no other version, so not even the next repair of one; write \
             `{fact}.at-least = ...`, `{fact}.below = ...` or both"
        );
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
    let named = T::named(word).ok_or_else(|| {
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
    })?;
    if named.is_planned() && !report.supported.planned_names {
        return Err(report.refuse(path, format!("`{word}` {NOT_YET}")));
    }
    Ok(named)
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
        Err(plain_list(report, path))
    } else {
        Ok(())
    };
    let items = listed::<C>(report, fact, value, path);
    plain?;
    Ok(OneOrMore::one(C::any_of(report, items?, path)?))
}

fn plain_list(report: &mut Report, path: &str) -> Refused {
    let name = written(path);
    let reason = format!(
        "can hold several at once, so write `{name}.any-of = [...]` or `{name}.all-of = [...]`"
    );
    report.refuse(path, reason)
}

/// The words of the tests a fact has.
fn test_words<C: Condition>(fact: Fact) -> String {
    let has = |word: &&TestWord| **word == TestWord::AnyOf || C::other(**word).is_some();
    let words = TestWord::ALL.iter().filter(has).map(|word| word.name());
    let absences = [Absence::Blank, Absence::Missing].into_iter();
    let absences = absences.filter(|absence| absence.is_of(fact));
    let words: Vec<&str> = words.chain(absences.map(Absence::name)).collect();
    words.join(", ")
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
        let reason = format!(
            "is not a test of `{}`, which has {}; a rule cannot compare two facts",
            fact.name(),
            test_words::<C>(fact)
        );
        return Err(report.unknown(path, &reason));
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
        .try_map(|each| C::item(report, fact, each, path))
}

/// How a fact of a window is tested, read as its type has it. That it is
/// missing is read apart, as of every fact.
trait FurtherTest: Sized {
    fn read(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<Self>;
}

impl<C: Condition> FurtherTest for OneOrMore<C> {
    fn read(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<Self> {
        tests(report, fact, value, path)
    }
}

impl<C: Condition> FurtherTest for OrMissing<C> {
    fn read(report: &mut Report, fact: Fact, value: &Value, path: &str) -> Parsed<Self> {
        tests(report, fact, value, path).map(Self::Is)
    }
}

/// Reads each row of [`window_facts`] by the type of its test.
macro_rules! read_further {
    ($($group:ident { $(
        $(#[$doc:meta])+
        $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
    )+ })+) => {
        /// The value of a fact of a window beside its classes.
        pub(crate) fn further(
            report: &mut Report,
            name: FurtherName,
            value: &Value,
            path: &str,
        ) -> Parsed<FurtherFact> {
            let fact = Fact::Further(name);
            match name {
                $($(FurtherName::$fact => {
                    <$test>::read(report, fact, value, path).map(FurtherFact::$fact)
                })+)+
            }
        }
    };
}

window_facts! { read_further! {} }
