//! `missing` and `blank`, the two tests that stand after any fact they suit,
//! beside the tests of its value.

use toml::{Table, Value};
use verbatim_rule_types::{ClassFact, ObjectFact, Vocabulary as _, WindowFact, names};

use crate::event_facts;
use crate::level::Atom;
use crate::names::Fact;
use crate::refusal::{Parsed, Report};

names! {
    /// The word of such a test.
    Absence {
        Missing = "missing",
        Blank = "blank",
    }
}

impl Absence {
    /// Whether a fact can be tested so.
    pub(crate) fn is_of(self, fact: Fact) -> bool {
        let is_text = blank(fact).is_some() || fact == Fact::Attributes;
        is_text || (self == Self::Missing && missing_of_window(fact).is_some())
    }
}

/// The test that this fact is blank, for one that is a text. Those of
/// `attributes` are each tested by their names.
pub(crate) fn blank(fact: Fact) -> Option<Atom> {
    if let Fact::Event(name) = fact {
        return event_facts::blank(name).map(Atom::from);
    }
    let Fact::Text(text) = fact else {
        return None;
    };
    Some(ObjectFact::Blank(text).into())
}

/// The test that this fact is missing, for one that a window can lack.
pub(crate) fn missing_of_window(fact: Fact) -> Option<WindowFact> {
    if fact == Fact::ParentWindowClass {
        return Some(WindowFact::Class(ClassFact::MissingParent));
    }
    let Fact::Further(name) = fact else {
        return None;
    };
    name.missing().map(WindowFact::Further)
}

/// A fact's value, taken apart.
pub(crate) struct Tested {
    /// Each `missing` and `blank`, with the answer it must have.
    pub(crate) absences: Vec<(Absence, bool)>,
    /// The tests of the value itself, if there are any.
    pub(crate) rest: Option<Value>,
}

/// Whether a fact's value asks only whether it is there, which says neither
/// what the fact is nor where to look for it.
pub(crate) fn is_only_absence(value: &Value) -> bool {
    let table = value.as_table().filter(|table| !table.is_empty());
    table.is_some_and(|table| table.keys().all(|key| Absence::named(key).is_some()))
}

/// Takes `missing` and `blank` out of a fact's value. `denial` is what a
/// `not` after the fact is told to be.
pub(crate) fn split(
    report: &mut Report,
    value: &Value,
    path: &str,
    denial: impl FnOnce() -> String,
) -> Parsed<Tested> {
    let Some(table) = value.as_table() else {
        return Ok(Tested {
            absences: Vec::new(),
            rest: Some(value.clone()),
        });
    };
    if table.contains_key("not") {
        let reason = format!("stands before what it denies: write {}", denial());
        return Err(report.refuse(&format!("{path}.not"), reason));
    }
    let mut rest = Table::new();
    let mut absences = Vec::new();
    let mut wrong = Ok(());
    for (key, value) in table {
        match (Absence::named(key), value.as_bool()) {
            (Some(absence), Some(is)) => absences.push((absence, is)),
            (Some(_), None) => {
                let here = format!("{path}.{key}");
                wrong = Err(report.refuse(&here, "must be true or false"));
            }
            (None, _) => {
                rest.insert(key.clone(), value.clone());
            }
        }
    }
    let is_rest = !rest.is_empty() || absences.is_empty();
    wrong.map(|()| Tested {
        absences,
        rest: is_rest.then_some(Value::Table(rest)),
    })
}
